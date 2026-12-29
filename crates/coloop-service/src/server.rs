//! 服务启动、接受循环、运行时重绑与 [`ServerHandle`] 句柄。

use std::net::IpAddr;
use std::sync::{Arc, Mutex, RwLock};

use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::config::{BindConfig, BoundInfo, DeviceInfo, Identity, PairStart, ServerConfig};
use crate::crypto::random_hex;
use crate::devices::DeviceStore;
use crate::http;
use crate::pairing::{PairLimiter, PairManager};
use crate::protocol::{HostEvent, RpcHost};
use crate::registry::ConnRegistry;
use crate::service_file::ServiceFile;
use crate::state::ServerState;

/// 启动本地服务。
///
/// - `host`：业务 Host 抽象（5A 阶段接入）；
/// - `config`：数据目录、版本、绑定方式与优先端口。
pub async fn start_server(
    host: Arc<dyn RpcHost>,
    config: ServerConfig,
) -> Result<ServerHandle, String> {
    // 幂等：壳侧已在 run() 初始化，这里兜底服务直接启动（CLI / 测试）路径。
    coloop_core::log::init_logging();
    let service_id = random_hex(8);
    let master_token = crate::crypto::random_token();

    let initial_bind = config.bind;
    let addr = initial_bind.addr();
    let listener = bind_listener(addr, config.prefer_port).await?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("获取监听地址失败：{e}"))?
        .port();

    let events_tx = broadcast::channel::<HostEvent>(256).0;
    let service_file = ServiceFile::new(&config.data_dir);
    service_file
        .write(port, &master_token)
        .map_err(|e| e.to_string())?;

    let state = Arc::new(ServerState {
        host,
        service_id: service_id.clone(),
        master_token: master_token.clone(),
        devices: RwLock::new(DeviceStore::load(config.data_dir.clone())),
        pair: RwLock::new(PairManager::new()),
        limiter: RwLock::new(PairLimiter::default()),
        registry: Arc::new(ConnRegistry::default()),
        bind: RwLock::new(initial_bind),
        port: RwLock::new(port),
        events_tx,
        service_file,
        config,
    });

    // Host 事件转发到对外事件总线。
    let mut host_rx = state.host.subscribe();
    let relay_tx = state.events_tx.clone();
    let relay = tokio::spawn(async move {
        while let Ok(event) = host_rx.recv().await {
            let _ = relay_tx.send(event);
        }
    });

    let listener = Arc::new(listener);
    let accept_task = {
        let state_clone = state.clone();
        let listener = listener.clone();
        tokio::spawn(async move {
            accept_loop(state_clone, listener).await;
        })
    };

    coloop_core::log_info!(
        "[service] CoLoop 本地服务已启动：{}:{}（远程访问：{}）",
        state.bind_addr(),
        port,
        if state.remote_enabled() {
            "开启"
        } else {
            "关闭"
        }
    );

    Ok(ServerHandle {
        inner: Arc::new(Inner {
            state,
            accept_task: Mutex::new(Some(accept_task)),
            listener: Mutex::new(Some(listener)),
            relay: Some(relay),
        }),
    })
}

/// 绑定监听器：优先 `prefer_port`；占用且端口非 0 时改用随机端口。
async fn bind_listener(addr: IpAddr, prefer_port: u16) -> Result<TcpListener, String> {
    match TcpListener::bind((addr, prefer_port)).await {
        Ok(listener) => Ok(listener),
        Err(e) => {
            if prefer_port != 0 {
                TcpListener::bind((addr, 0))
                    .await
                    .map_err(|e2| format!("绑定监听失败：{e}；随机端口也失败：{e2}"))
            } else {
                Err(format!("绑定监听失败：{e}"))
            }
        }
    }
}

/// 接受连接循环。
async fn accept_loop(state: Arc<ServerState>, listener: Arc<TcpListener>) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                let state = state.clone();
                tokio::spawn(async move {
                    if let Err(e) = http::handle_connection(state, stream, peer).await {
                        coloop_core::log_warn!("[service] 连接结束：{e}");
                    }
                });
            }
            Err(e) => coloop_core::log_warn!("[service] 接受连接失败：{e}"),
        }
    }
}

/// 服务句柄：可克隆，内部 Arc 共享。
#[derive(Clone)]
pub struct ServerHandle {
    inner: Arc<Inner>,
}

struct Inner {
    state: Arc<ServerState>,
    accept_task: Mutex<Option<JoinHandle<()>>>,
    listener: Mutex<Option<Arc<TcpListener>>>,
    relay: Option<JoinHandle<()>>,
}

impl ServerHandle {
    /// 当前监听端口。
    pub fn port(&self) -> u16 {
        *self.inner.state.port.read().unwrap()
    }

    /// 当前绑定方式。
    pub fn current_bind(&self) -> BindConfig {
        *self.inner.state.bind.read().unwrap()
    }

    /// 当前 `IP:端口` 字符串。
    pub fn bind_addr_string(&self) -> String {
        self.inner.state.socket_addr()
    }

    /// 本机主令牌（32 hex）。
    pub fn token(&self) -> &str {
        &self.inner.state.master_token
    }

    /// 服务 id（16 hex）。
    pub fn service_id(&self) -> &str {
        &self.inner.state.service_id
    }

    /// 身份信息 JSON 字符串（等价 `GET /v1/identity` 响应体）。
    pub fn identity_json(&self) -> String {
        serde_json::to_string(&self.identity()).unwrap_or_else(|_| "{}".to_string())
    }

    /// 身份信息。
    pub fn identity(&self) -> Identity {
        self.inner.state.identity()
    }

    /// 订阅业务事件（转发 Host 事件）。
    pub fn subscribe(&self) -> broadcast::Receiver<HostEvent> {
        self.inner.state.events_tx.subscribe()
    }

    /// 生成配对码：6 位数字、5 分钟过期、一次性、连续 5 次输错作废。
    pub fn pair_start(&self) -> Result<PairStart, String> {
        let state = &self.inner.state;
        let (code, expires_at) = state.pair.write().unwrap().start();
        let port = *state.port.read().unwrap();
        let mut urls = vec![format!("http://localhost:{port}")];
        if state.remote_enabled() {
            urls.push(format!("http://{}:{port}", state.bind_addr()));
        }
        Ok(PairStart {
            code,
            expires_at,
            urls,
        })
    }

    /// 列出全部已配对设备。
    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.inner.state.devices.read().unwrap().list()
    }

    /// 撤销设备：删除令牌记录并踢掉该设备的全部活动 WebSocket。
    ///
    /// 返回是否真的删除了记录。
    pub fn revoke_device(&self, id: &str) -> Result<bool, String> {
        let removed = self.inner.state.devices.write().unwrap().remove(id)?;
        if removed {
            let handles = self.inner.state.registry.kick_device(id);
            for handle in handles {
                handle.notify_one();
            }
            coloop_core::log_info!("[service] 设备已撤销：{id}");
        }
        Ok(removed)
    }

    /// 运行时切换监听地址；保持端口、主令牌与设备表不变。
    ///
    /// 新监听器绑定失败时旧监听继续运行，返回明确错误，不会把服务搞停。
    pub async fn reconfigure(&self, bind: BindConfig) -> Result<BoundInfo, String> {
        let state = &self.inner.state;
        let port = *state.port.read().unwrap();
        let addr = bind.addr();

        // 先停掉旧接受任务并释放旧监听句柄。Windows 上特定地址监听与通配监听共存时，
        // 旧套接字会抢占 127.0.0.1 流量，必须先彻底关闭旧监听再绑新的，避免新套接字收不到连接。
        if let Some(task) = self.inner.accept_task.lock().unwrap().take() {
            task.abort();
        }
        // 让被取消任务的 future 被调度 drop，释放旧 TcpListener 句柄。
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        drop(self.inner.listener.lock().unwrap().take());

        let new_listener = TcpListener::bind((addr, port))
            .await
            .map_err(|e| format!("重绑到 {addr}:{port} 失败：{e}（旧监听已关闭）"))?;
        let new_listener = Arc::new(new_listener);

        *state.bind.write().unwrap() = bind;
        state.service_file.update_port(port, &state.master_token)?;

        let state_clone = state.clone();
        let listener_clone = new_listener.clone();
        let task = tokio::spawn(async move {
            accept_loop(state_clone, listener_clone).await;
        });
        *self.inner.accept_task.lock().unwrap() = Some(task);
        *self.inner.listener.lock().unwrap() = Some(new_listener);

        coloop_core::log_info!("[service] 监听地址已重绑：{}", state.socket_addr());
        Ok(BoundInfo {
            addr: state.socket_addr(),
            bind: bind.label().to_string(),
            remote_enabled: state.remote_enabled(),
        })
    }

    /// 当前是否开启远程访问（非回环绑定）。
    pub fn remote_enabled(&self) -> bool {
        self.inner.state.remote_enabled()
    }

    /// 停止服务：终止接受循环与事件转发，并清理全部内嵌终端会话。
    pub fn shutdown(&self) {
        if let Some(task) = self.inner.accept_task.lock().unwrap().take() {
            task.abort();
        }
        drop(self.inner.listener.lock().unwrap().take());
        if let Some(relay) = self.inner.relay.as_ref() {
            relay.abort();
        }
        crate::commands::review::kill_all();
        coloop_core::log_info!("[service] 本地服务已停止");
    }
}
