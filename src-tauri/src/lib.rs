//! CoLoop Tauri 外壳：纯壳。
//!
//! 5A 起业务内核（会话编排 / 权限门 / 任务元数据 / 命令路由 / 事件）全部在 `coloop-service`；
//! 本壳只保留：窗口显隐居中、关闭拦截、任务栏 / 系统通知、文件选择、本地服务生命周期。
//! 前端经 WebSocket 接入服务（`service_info` 取地址与令牌 → `ws://127.0.0.1:{port}/v1/rpc`）。

mod download;
mod sysnotify;
mod taskbar;
mod updater;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{Manager, State, WebviewWindow, WindowEvent};

use coloop_service::session::CancelToken;
use coloop_service::{
    start_server, bind_from_pref, Host, HostEvent, NoticeKind, RemotePref, ServerConfig,
    ServerHandle,
};

/// 壳侧托管状态：业务 Host、服务句柄、任务栏中心。
struct ShellState {
    host: Host,
    handle: Mutex<Option<ServerHandle>>,
    taskbar: Arc<taskbar::TaskbarCenter>,
}

fn taskbar_center(app: &tauri::AppHandle) -> Option<Arc<taskbar::TaskbarCenter>> {
    app.try_state::<ShellState>().map(|s| s.taskbar.clone())
}

/// 显示主窗口前的统一窗口定位：取消置顶并居中到当前屏幕。
fn reveal_main_window(window: &WebviewWindow) {
    let _ = window.set_always_on_top(false);
    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
}

/// 前端首帧加载器就绪后显示主窗口（窗口在配置里以隐藏状态创建，避免先露出白屏）。
#[tauri::command]
fn app_ready(window: WebviewWindow) {
    reveal_main_window(&window);
    let app = window.app_handle();
    if let Some(tb) = taskbar_center(app) {
        tb.set_foreground(app, true);
    }
}

/// 本地服务连接信息：前端服务桥据此连 WS。
#[derive(Serialize)]
struct ServiceInfo {
    port: u16,
    token: String,
    /// 协议版本（与 `welcome.protocol` 对齐）。
    protocol: u32,
    #[serde(rename = "serviceId")]
    service_id: String,
}

/// 返回本地服务地址与令牌；服务尚未就绪时给出明确错误。
#[tauri::command]
fn service_info(state: State<ShellState>) -> Result<ServiceInfo, String> {
    let handle = state
        .handle
        .lock()
        .unwrap()
        .as_ref()
        .cloned()
        .ok_or_else(|| "本地服务尚未就绪，请稍后重试".to_string())?;
    Ok(ServiceInfo {
        port: handle.port(),
        token: handle.token().to_string(),
        protocol: 1,
        service_id: handle.service_id().to_string(),
    })
}

/// 选择本机 CLI 可执行文件（壳能力，不进服务路由）。
#[tauri::command]
async fn pick_cli_file(window: WebviewWindow) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("选择 CLI 可执行文件")
            .set_parent(&window)
            .add_filter("CLI 可执行文件", &["exe", "cmd", "bat", "com", "ps1"])
            .add_filter("所有文件", &["*"])
            .pick_file()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

/// 选择项目文件夹（壳能力，不进服务路由）。
#[tauri::command]
async fn pick_project_folder(window: WebviewWindow) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("选择项目文件夹")
            .set_parent(&window)
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

/// 把服务侧 `notice` 事件映射回原任务栏中心方法（前景 / 去重 / 闪烁逻辑不动）。
fn handle_notice(
    app: &tauri::AppHandle,
    tb: &taskbar::TaskbarCenter,
    event: &HostEvent,
) {
    let p = &event.payload;
    let op = p.get("op").and_then(|v| v.as_str()).unwrap_or("");
    let tag = p.get("tag").and_then(|v| v.as_str());
    let title = p.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let body = p.get("body").and_then(|v| v.as_str()).unwrap_or("");
    match op {
        "confirm_add" => {
            if let Some(t) = tag {
                tb.confirm_add(app, t);
            }
        }
        "confirm_remove" => {
            if let Some(t) = tag {
                tb.confirm_remove(app, t);
            }
        }
        "running_add" => {
            if let Some(t) = tag {
                tb.running_add(app, t);
            }
        }
        "running_remove" => {
            if let Some(t) = tag {
                tb.running_remove(app, t);
            }
        }
        "toast" => {
            let kind_str = p.get("kind").and_then(|v| v.as_str()).unwrap_or("info");
            let kind = match NoticeKind::parse(kind_str) {
                NoticeKind::Confirm => taskbar::NoticeKind::Confirm,
                NoticeKind::Failed => taskbar::NoticeKind::Failed,
                NoticeKind::Done => taskbar::NoticeKind::Done,
                NoticeKind::Info => taskbar::NoticeKind::Info,
            };
            tb.notify(app, kind, tag, title, body);
        }
        _ => {}
    }
}

/// 更新替换前的清理：取消运行任务、停本地服务（与关闭拦截一致，但不等窗口关闭）。
/// 自更新走 `std::process::exit`，不会触发 CloseRequested，由更新器显式调用。
pub(crate) fn cleanup_for_update(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<ShellState>() else {
        return;
    };
    let running: Vec<(String, CancelToken)> = state
        .host
        .running()
        .lock()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (id, token) in &running {
        state
            .host
            .deny_key(&format!("task:{id}"), "应用正在更新");
        token.cancel();
    }
    if let Some(handle) = state.handle.lock().unwrap().as_ref() {
        handle.shutdown();
    }
}

/// 应用关闭中标记：避免重复拦截窗口关闭事件。
static CLOSING: AtomicBool = AtomicBool::new(false);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 尽早初始化滚动日志与 panic hook（幂等）；服务启动路径也会再调一次。
    coloop_core::log::init_logging();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let data_dir = coloop_core::check::data_dir();
            let (events_tx, _events_rx) = tokio::sync::broadcast::channel::<HostEvent>(256);
            let host = Host::new(data_dir.clone(), String::new(), events_tx);

            // 启动内置 MCP 控制通道：AI 申请额外修改范围时经由本机回环通道弹出确认框。
            if let Err(e) = coloop_service::host::start_scope_control(&host) {
                coloop_core::log_warn!("[scope] {e}");
            }

            // 启动后立即在后台探测本机所有 Agent 平台的 MCP / Skill，结果经事件广播给前端。
            let probe_host = host.clone();
            std::thread::spawn(move || {
                let result = coloop_core::integrations::detect_shared();
                let _ = probe_host.emit(
                    "integrations-updated",
                    serde_json::to_value(&result).unwrap_or(serde_json::Value::Null),
                );
            });

            // 启动本地服务：按 remote.json 偏好应用初始监听（默认回环，优先偏好端口，占用则系统分配）。
            // 阻塞到监听就绪，再放行窗口加载。
            let pref = RemotePref::load(&data_dir);
            let version = app.package_info().version.to_string();
            let mut config = ServerConfig::new(data_dir, version, bind_from_pref(&pref));
            config.prefer_port = pref.port;
            let handle = match tauri::async_runtime::block_on(start_server(
                Arc::new(host.clone()),
                config,
            )) {
                Ok(h) => h,
                Err(e) => {
                    coloop_core::log_error!("[service] 本地服务启动失败：{e}");
                    return Ok(());
                }
            };
            host.set_server_handle(handle.clone());

            let taskbar = Arc::new(taskbar::TaskbarCenter::new());
            app.manage(ShellState {
                host: host.clone(),
                handle: Mutex::new(Some(handle.clone())),
                taskbar: taskbar.clone(),
            });

            // 订阅业务事件：通知类事件映射回任务栏中心；其余业务事件由 WS 桥推给前端。
            let app_handle = app.handle().clone();
            let tb = taskbar.clone();
            let mut event_rx = handle.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = event_rx.recv().await {
                    if event.name == "notice" {
                        handle_notice(&app_handle, &tb, &event);
                    }
                }
            });

            // 兜底：前端异常没机会调用 app_ready 时，超时后也要把窗口亮出来，避免应用隐身。
            let fallback_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                if let Some(win) = fallback_handle.get_webview_window("main") {
                    if !win.is_visible().unwrap_or(true) {
                        reveal_main_window(&win);
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                let app = window.app_handle();
                if let Some(tb) = taskbar_center(app) {
                    tb.set_foreground(app, *focused);
                }
                return;
            }
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let state = window.state::<ShellState>();
            let running: Vec<(String, CancelToken)> = state
                .host
                .running()
                .lock()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if running.is_empty() {
                return;
            }
            // 已经在关闭等待中（或等待超时后的再次关闭）：直接放行，避免窗口关不掉。
            if CLOSING.swap(true, Ordering::SeqCst) {
                return;
            }
            // 关闭应用时先取消执行中的任务并等它们落盘最终状态（含 session_id），
            // 下次打开可以继续原会话，不会留下卡在执行中的任务。
            api.prevent_close();
            for (id, token) in &running {
                state
                    .host
                    .deny_key(&format!("task:{id}"), "应用正在关闭");
                token.cancel();
            }
            // 退出时结束全部内嵌终端会话，避免残留子进程。
            if let Some(handle) = state.handle.lock().unwrap().as_ref() {
                handle.shutdown();
            }
            let running_map = state.host.running();
            let win = window.clone();
            tauri::async_runtime::spawn(async move {
                let deadline = tokio::time::Instant::now()
                    + Duration::from_secs(coloop_service::session::CANCEL_GRACE_SECS + 5);
                loop {
                    if running_map.lock().unwrap().is_empty()
                        || tokio::time::Instant::now() >= deadline
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                let _ = win.close();
            });
        })
        .invoke_handler(tauri::generate_handler![
            app_ready,
            service_info,
            pick_cli_file,
            pick_project_folder,
            updater::check_update,
            updater::download_update,
            updater::cancel_update_download,
            updater::replace_and_restart
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    /// 契约产物与路由表保持同步（逻辑在 coloop-service，壳侧薄测试复用）。
    #[test]
    fn rpc_contract_is_up_to_date() {
        coloop_service::rpc_contract::check_up_to_date()
            .expect("rpc contract should be up to date");
    }
}
