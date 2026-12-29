use super::constants::{DEFAULT_TIMEOUT_SECS, MAX_TIMEOUT_SECS, MIN_TIMEOUT_SECS};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
pub fn normalize_timeout_secs(raw: u64) -> u64 {
    let raw = if raw == 0 { DEFAULT_TIMEOUT_SECS } else { raw };
    raw.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS)
}

/// 委派子任务入参（已裁剪、校验通过）
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DelegateInput {
    pub title: String,
    pub goal: String,
    #[serde(default)]
    pub acceptance: Vec<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub clause_id: Option<String>,
}

/// 范围申请请求（旧格式，缺省 `op` 即 scope）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScopeRequest {
    pub token: String,
    pub project_root: String,
    pub task_id: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub timeout_secs: u64,
}

/// 委派子任务请求
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DelegateControlRequest {
    pub token: String,
    pub project_root: String,
    pub task_id: String,
    #[serde(default)]
    pub delegate: DelegateInput,
}

/// MCP 子进程 → 桌面端控制通道的请求行；按 `op` 区分范围申请与委派。
/// 旧版请求没有 `op` 字段，反序列化时按 scope 处理。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ScopeControlRequest {
    Scope(ScopeRequest),
    Delegate(DelegateControlRequest),
}

impl<'de> Deserialize<'de> for ScopeControlRequest {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(d)?;
        let op = v.get("op").and_then(|x| x.as_str()).unwrap_or("scope");
        match op {
            "delegate" => Ok(Self::Delegate(
                serde_json::from_value(v).map_err(<D::Error as serde::de::Error>::custom)?,
            )),
            _ => Ok(Self::Scope(
                serde_json::from_value(v).map_err(<D::Error as serde::de::Error>::custom)?,
            )),
        }
    }
}

impl ScopeControlRequest {
    pub fn token(&self) -> &str {
        match self {
            Self::Scope(r) => &r.token,
            Self::Delegate(r) => &r.token,
        }
    }
    pub fn project_root(&self) -> &str {
        match self {
            Self::Scope(r) => &r.project_root,
            Self::Delegate(r) => &r.project_root,
        }
    }
    pub fn task_id(&self) -> &str {
        match self {
            Self::Scope(r) => &r.task_id,
            Self::Delegate(r) => &r.task_id,
        }
    }
    pub fn scope(&self) -> Option<&ScopeRequest> {
        match self {
            Self::Scope(r) => Some(r),
            Self::Delegate(_) => None,
        }
    }
    pub fn delegate(&self) -> Option<&DelegateControlRequest> {
        match self {
            Self::Scope(_) => None,
            Self::Delegate(r) => Some(r),
        }
    }
}

/// 桌面端 → MCP 服务子进程的应答行
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeControlReply {
    pub approved: bool,
    pub message: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}
