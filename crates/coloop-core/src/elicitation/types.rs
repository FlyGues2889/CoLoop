use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
pub const MAX_MESSAGE_LEN: usize = 4000;
/// 表单字段数量上限
pub const MAX_FIELDS: usize = 50;
/// 字段名最大长度
pub const MAX_FIELD_NAME_LEN: usize = 64;
/// 标题（表单 / 字段 / 选项）最大长度
pub const MAX_TITLE_LEN: usize = 200;
/// 描述最大长度
pub const MAX_DESCRIPTION_LEN: usize = 1000;
/// 单个选择类字段的选项数量上限
pub const MAX_OPTIONS: usize = 100;
/// 字符串值 / 选项值最大长度
pub const MAX_STRING_LEN: usize = 4000;
/// 多选数组元素数量上限
pub const MAX_ARRAY_ITEMS: usize = 100;
/// URL 最大长度
pub const MAX_URL_LEN: usize = 2048;
/// 原始 requestedSchema 序列化后的最大字节数
pub const MAX_SCHEMA_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElicitationError(pub String);

impl fmt::Display for ElicitationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ElicitationError {}

impl ElicitationError {
    pub(super) fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

/// 提问的归属范围：绑定到会话、工具调用或某个请求。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationScopeInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationOption {
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// 表单字段类型标识（前端按 kind 渲染控件）。
pub const KIND_STRING: &str = "string";
pub const KIND_NUMBER: &str = "number";
pub const KIND_INTEGER: &str = "integer";
pub const KIND_BOOLEAN: &str = "boolean";
pub const KIND_SINGLE_SELECT: &str = "single_select";
pub const KIND_MULTI_SELECT: &str = "multi_select";
pub const KIND_UNKNOWN: &str = "unknown";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationField {
    pub name: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ElicitationOption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_items: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
    /// 未知字段类型 / 未知数组 items 时保留的原始字段 schema
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationFormSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub fields: Vec<ElicitationField>,
    /// 原始 requestedSchema（未知字段类型 / 未知 items 时完整保留）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_schema: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationUrlSpec {
    pub elicitation_id: String,
    pub url: String,
}

/// 解析后的 `elicitation/create` 请求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationRequest {
    pub message: String,
    /// `form` / `url`，或未知 mode 的原始取值
    pub mode: String,
    pub scope: ElicitationScopeInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<ElicitationFormSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<ElicitationUrlSpec>,
    /// 未知 mode 时保留的原始请求参数
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}
