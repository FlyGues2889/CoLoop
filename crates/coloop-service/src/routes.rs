//! 路由注册表：命令名 → 处理器 + 契约元数据。
//!
//! 业务命令统一经 WS JSON-RPC `dispatch` 进入；壳命令（窗口 / 托盘 / 文件选择 / service_info）
//! 不进本表。`ROUTES` 同时是 RPC 契约生成的唯一数据源。

use std::future::Future;
use std::pin::Pin;

use serde_json::Value;

use crate::host::Host;
use crate::protocol::{RpcError, RpcErrorCode};

/// 单条路由参数（契约用）。
#[derive(Debug, Clone)]
pub struct RouteParam {
    pub name: &'static str,
    /// 前端 TS 类型（与旧契约一致）。
    pub ts: &'static str,
}

/// 单条路由契约元数据。
#[derive(Debug, Clone)]
pub struct RouteSpec {
    pub name: &'static str,
    pub module: &'static str,
    pub params: &'static [RouteParam],
    pub result: &'static str,
    pub doc: &'static str,
    /// 仅本地壳可调用（终端 / CLI 覆盖等不允许经远程接入）。
    pub local_only: bool,
}

/// 路由处理器：从 JSON 参数绑定入参并执行命令，返回序列化后的结果。
pub type RouteHandler =
    fn(&Host, Value) -> Pin<Box<dyn Future<Output = Result<Value, RpcError>> + Send + '_>>;

/// 路由条目：契约元数据 + 处理器。
pub struct Route {
    pub spec: RouteSpec,
    pub handler: RouteHandler,
}

// 占位：实际表由下方 define 段填充。
include!("routes_table.rs");

/// 按方法名查找路由。
pub fn find(method: &str) -> Option<&'static Route> {
    ROUTES.iter().find(|r| r.spec.name == method)
}

/// 该方法是否仅限本地调用。
pub fn local_only(method: &str) -> bool {
    find(method).map(|r| r.spec.local_only).unwrap_or(false)
}

/// 统一入口：按方法分发。
pub fn dispatch(host: &Host, method: &str, params: Value) -> Result<Value, RpcError> {
    let route = find(method).ok_or_else(|| RpcError {
        code: RpcErrorCode::NotFound,
        message: format!("未知命令：{method}"),
    })?;
    let fut = (route.handler)(host, params);
    // 生产路径在 Tokio 运行时内（WS 会话），用 block_in_place 让出当前 worker；
    // 单测等无运行时场景则临时建一个运行时驱动 future，避免「there is no reactor」。
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => {
            let rt = tokio::runtime::Runtime::new()
                .map_err(|e| RpcError::internal(format!("初始化运行时失败：{e}")))?;
            rt.block_on(fut)
        }
    }
}

// ---------- 参数绑定辅助 ----------

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.push(ch.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// 取参数值（同时兼容 snake_case 与 camelCase 键）。
pub fn param_value<'a>(params: &'a Value, name: &str) -> Option<&'a Value> {
    params.get(name).or_else(|| params.get(camel(name)))
}

fn missing(name: &str) -> RpcError {
    RpcError {
        code: RpcErrorCode::BadRequest,
        message: format!("缺少参数 `{name}`"),
    }
}

fn type_err(name: &str, detail: &str) -> RpcError {
    RpcError {
        code: RpcErrorCode::BadRequest,
        message: format!("参数 `{name}` 类型不正确：{detail}"),
    }
}

pub fn need_str(params: &Value, name: &str) -> Result<String, RpcError> {
    match param_value(params, name) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(type_err(name, "应为字符串")),
        None => Err(missing(name)),
    }
}

pub fn opt_str(params: &Value, name: &str) -> Result<Option<String>, RpcError> {
    match param_value(params, name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(type_err(name, "应为字符串")),
    }
}

pub fn need_value(params: &Value, name: &str) -> Result<Value, RpcError> {
    match param_value(params, name) {
        Some(v) if !v.is_null() => Ok(v.clone()),
        Some(_) => Err(type_err(name, "缺少值")),
        None => Err(missing(name)),
    }
}

pub fn opt_value(params: &Value, name: &str) -> Result<Option<Value>, RpcError> {
    match param_value(params, name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(v.clone())),
    }
}

pub fn need_deser<T: serde::de::DeserializeOwned>(
    params: &Value,
    name: &str,
) -> Result<T, RpcError> {
    let v = need_value(params, name)?;
    serde_json::from_value(v).map_err(|e| type_err(name, &e.to_string()))
}

pub fn opt_deser<T: serde::de::DeserializeOwned>(
    params: &Value,
    name: &str,
) -> Result<Option<T>, RpcError> {
    match opt_value(params, name)? {
        None => Ok(None),
        Some(v) => Ok(Some(
            serde_json::from_value(v).map_err(|e| type_err(name, &e.to_string()))?,
        )),
    }
}

pub fn need_bool(params: &Value, name: &str) -> Result<bool, RpcError> {
    match param_value(params, name) {
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(type_err(name, "应为布尔值")),
        None => Err(missing(name)),
    }
}

pub fn opt_bool(params: &Value, name: &str) -> Result<Option<bool>, RpcError> {
    match param_value(params, name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(type_err(name, "应为布尔值")),
    }
}

pub fn need_u64(params: &Value, name: &str) -> Result<u64, RpcError> {
    match param_value(params, name) {
        Some(Value::Number(n)) => n.as_u64().ok_or_else(|| type_err(name, "应为非负整数")),
        Some(_) => Err(type_err(name, "应为数字")),
        None => Err(missing(name)),
    }
}

pub fn opt_u64(params: &Value, name: &str) -> Result<Option<u64>, RpcError> {
    match param_value(params, name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| type_err(name, "应为非负整数")),
        Some(_) => Err(type_err(name, "应为数字")),
    }
}

pub fn need_vec_str(params: &Value, name: &str) -> Result<Vec<String>, RpcError> {
    match param_value(params, name) {
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| type_err(name, "数组元素应为字符串"))
            })
            .collect::<Result<Vec<String>, RpcError>>(),
        Some(_) => Err(type_err(name, "应为字符串数组")),
        None => Err(missing(name)),
    }
}

pub fn opt_vec_str(params: &Value, name: &str) -> Result<Option<Vec<String>>, RpcError> {
    match param_value(params, name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| type_err(name, "数组元素应为字符串"))
            })
            .collect::<Result<Vec<String>, RpcError>>()
            .map(Some),
        Some(_) => Err(type_err(name, "应为字符串数组")),
    }
}

/// 业务命令错误统一转成内部错误（保留原中文文案）。
pub(crate) fn internal_err<E: std::fmt::Display>(e: E) -> RpcError {
    RpcError {
        code: RpcErrorCode::Internal,
        message: e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;
    use crate::protocol::HostEvent;
    use serde_json::json;
    use tokio::sync::broadcast;

    fn test_host() -> Host {
        let dir = std::env::temp_dir().join("coloop-routes-test");
        let _ = std::fs::create_dir_all(&dir);
        let (tx, _rx) = broadcast::channel::<HostEvent>(16);
        Host::new(dir, "test-service".to_string(), tx)
    }

    #[test]
    fn unknown_method_is_not_found() {
        let host = test_host();
        let err = dispatch(&host, "definitely_not_a_command", json!({})).unwrap_err();
        assert_eq!(err.code, RpcErrorCode::NotFound);
    }

    #[test]
    fn local_only_routes_are_marked() {
        let terminal = [
            "task_terminal_open",
            "task_terminal_write",
            "task_terminal_resize",
            "task_terminal_close",
            "task_terminal_attach",
        ];
        for m in terminal {
            assert!(local_only(m), "{m} 应标记为本地专用");
        }
        assert!(local_only("cli_override_save"));
        assert!(local_only("cli_reset"));
        assert!(local_only("cli_restart_processes"));
        assert!(local_only("cli_install"));
        assert!(local_only("acp_custom_save"));
        assert!(local_only("acp_custom_delete"));
        // 普通业务命令不限制本地。
        assert!(!local_only("tasks_list"));
        assert!(!local_only("list_agents"));
    }

    #[test]
    fn missing_param_reports_bad_request() {
        let host = test_host();
        let err = dispatch(&host, "tasks_list", json!({})).unwrap_err();
        assert_eq!(err.code, RpcErrorCode::BadRequest);
        assert!(err.message.contains("缺少参数"), "实际：{}", err.message);
    }

    #[test]
    fn binds_both_snake_and_camel_case_keys() {
        let host = test_host();
        let dir = std::env::temp_dir().join("coloop-routes-test");
        // snake_case 键
        let snake = dispatch(
            &host,
            "tasks_list",
            json!({ "root": dir.to_string_lossy() }),
        );
        assert!(snake.is_ok());
        // camelCase 键（root 本身无大小写差异，用 ask_timeout 验证映射表）
        let params = json!({ "askTimeout": 12 });
        assert_eq!(param_value(&params, "ask_timeout"), Some(&json!(12)));
    }
}
