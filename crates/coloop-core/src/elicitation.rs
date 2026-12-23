//! ACP 结构化提问（elicitation）的解析、校验与响应。
//!
//! 负责：
//! - 解析 `elicitation/create` 请求参数（`message`、`mode`、`scope`、表单 schema / URL）；
//! - 对 message、字段数、字段名 / 标题 / 描述长度、选项数、字符串长度、URL 等设置上限；
//! - 未知字段类型、未知数组 items、未知 mode 不崩溃，保留原始 JSON schema 供回放 / 透传；
//! - 校验用户提交的 content 是否符合表单 schema（必填、类型、范围、长度、枚举合法值）；
//! - 用协议类型构造 `accept` / `decline` / `cancel` 三种响应，保证 JSON 形状与协议一致。

use agent_client_protocol::v1::schema::{
    CreateElicitationResponse, ElicitationAcceptAction, ElicitationAction, ElicitationContentValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

/// message 最大长度（字符数）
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
    fn new(msg: impl Into<String>) -> Self {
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

impl ElicitationRequest {
    /// 解析 `elicitation/create` 的 params。
    pub fn parse(params: &Value) -> Result<Self, ElicitationError> {
        let obj = params
            .as_object()
            .ok_or_else(|| ElicitationError::new("提问参数必须是对象"))?;

        let message = match obj.get("message") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => return Err(ElicitationError::new("缺少 message")),
            Some(_) => return Err(ElicitationError::new("message 必须是字符串")),
        };
        if message.trim().is_empty() {
            return Err(ElicitationError::new("message 不能为空"));
        }
        if message.chars().count() > MAX_MESSAGE_LEN {
            return Err(ElicitationError::new(format!(
                "message 超过长度上限（最多 {MAX_MESSAGE_LEN} 字）"
            )));
        }

        let scope = ElicitationScopeInfo {
            session_id: opt_scope_id(obj, "sessionId")?,
            tool_call_id: opt_scope_id(obj, "toolCallId")?,
            request_id: opt_scope_id(obj, "requestId")?,
        };

        let mode = match obj.get("mode") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => {
                // 兼容早期只带 requestedSchema 的表单请求（MCP 风格）
                if obj.contains_key("requestedSchema") {
                    "form".to_string()
                } else {
                    return Err(ElicitationError::new("缺少 mode"));
                }
            }
            Some(_) => return Err(ElicitationError::new("mode 必须是字符串")),
        };

        match mode.as_str() {
            "form" => {
                let schema = obj
                    .get("requestedSchema")
                    .ok_or_else(|| ElicitationError::new("form 模式缺少 requestedSchema"))?;
                let form = parse_form_schema(schema)?;
                Ok(Self {
                    message,
                    mode,
                    scope,
                    form: Some(form),
                    url: None,
                    raw: None,
                })
            }
            "url" => {
                let elicitation_id = match obj.get("elicitationId") {
                    Some(Value::String(s)) => s.trim().to_string(),
                    Some(Value::Null) | None => {
                        return Err(ElicitationError::new("url 模式缺少 elicitationId"));
                    }
                    Some(_) => {
                        return Err(ElicitationError::new("elicitationId 必须是字符串"));
                    }
                };
                if elicitation_id.is_empty() {
                    return Err(ElicitationError::new("url 模式缺少 elicitationId"));
                }
                if elicitation_id.chars().count() > 200 {
                    return Err(ElicitationError::new("elicitationId 过长"));
                }
                let raw_url = match obj.get("url") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => {
                        return Err(ElicitationError::new("url 模式缺少 url"));
                    }
                    Some(_) => return Err(ElicitationError::new("url 必须是字符串")),
                };
                let url = validate_url(&raw_url)?;
                Ok(Self {
                    message,
                    mode,
                    scope,
                    form: None,
                    url: Some(ElicitationUrlSpec {
                        elicitation_id,
                        url,
                    }),
                    raw: None,
                })
            }
            other => {
                if other.chars().count() > 128 {
                    return Err(ElicitationError::new("mode 过长"));
                }
                // 未知 mode 不崩溃，保留原始 JSON schema / 参数
                Ok(Self {
                    message,
                    mode,
                    scope,
                    form: None,
                    url: None,
                    raw: Some(params.clone()),
                })
            }
        }
    }

    /// 模式是否受支持（form / url）
    pub fn is_supported(&self) -> bool {
        self.form.is_some() || self.url.is_some()
    }
}

fn opt_scope_id(obj: &Map<String, Value>, key: &str) -> Result<Option<String>, ElicitationError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                Ok(None)
            } else if t.chars().count() > 256 {
                Err(ElicitationError::new(format!("{key} 过长")))
            } else {
                Ok(Some(t.to_string()))
            }
        }
        Some(_) => Err(ElicitationError::new(format!("{key} 必须是字符串"))),
    }
}

fn opt_string(
    obj: &Map<String, Value>,
    key: &str,
    what: &str,
    max: usize,
) -> Result<Option<String>, ElicitationError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            if s.chars().count() > max {
                Err(ElicitationError::new(format!(
                    "{what}超过长度上限（最多 {max} 字）"
                )))
            } else {
                Ok(Some(s.clone()))
            }
        }
        Some(_) => Err(ElicitationError::new(format!("{what}必须是字符串"))),
    }
}

fn opt_u64(obj: &Map<String, Value>, key: &str) -> Result<Option<u64>, ElicitationError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| ElicitationError::new(format!("{key} 必须是非负整数"))),
        Some(_) => Err(ElicitationError::new(format!("{key} 必须是非负整数"))),
    }
}

fn opt_f64(obj: &Map<String, Value>, key: &str) -> Result<Option<f64>, ElicitationError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(Some)
            .ok_or_else(|| ElicitationError::new(format!("{key} 必须是数字"))),
        Some(_) => Err(ElicitationError::new(format!("{key} 必须是数字"))),
    }
}

fn parse_string_enum(
    value: &Value,
    field_name: &str,
) -> Result<Vec<ElicitationOption>, ElicitationError> {
    let arr = value.as_array().ok_or_else(|| {
        ElicitationError::new(format!("字段「{field_name}」的 enum 必须是字符串数组"))
    })?;
    if arr.is_empty() {
        return Err(ElicitationError::new(format!(
            "字段「{field_name}」的 enum 不能为空"
        )));
    }
    if arr.len() > MAX_OPTIONS {
        return Err(ElicitationError::new(format!(
            "字段「{field_name}」的选项过多（最多 {MAX_OPTIONS} 个）"
        )));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = BTreeSet::new();
    for item in arr {
        let s = item.as_str().ok_or_else(|| {
            ElicitationError::new(format!("字段「{field_name}」的 enum 选项必须是字符串"))
        })?;
        if s.chars().count() > MAX_STRING_LEN {
            return Err(ElicitationError::new(format!(
                "字段「{field_name}」的选项值超过长度上限（最多 {MAX_STRING_LEN} 字）"
            )));
        }
        if !seen.insert(s.to_string()) {
            return Err(ElicitationError::new(format!(
                "字段「{field_name}」的 enum 存在重复选项"
            )));
        }
        out.push(ElicitationOption {
            value: s.to_string(),
            title: None,
            description: None,
        });
    }
    Ok(out)
}

fn parse_titled_options(
    value: &Value,
    field_name: &str,
) -> Result<Vec<ElicitationOption>, ElicitationError> {
    let arr = value.as_array().ok_or_else(|| {
        ElicitationError::new(format!("字段「{field_name}」的选项列表必须是数组"))
    })?;
    if arr.is_empty() {
        return Err(ElicitationError::new(format!(
            "字段「{field_name}」的选项列表不能为空"
        )));
    }
    if arr.len() > MAX_OPTIONS {
        return Err(ElicitationError::new(format!(
            "字段「{field_name}」的选项过多（最多 {MAX_OPTIONS} 个）"
        )));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = BTreeSet::new();
    for item in arr {
        let obj = item.as_object().ok_or_else(|| {
            ElicitationError::new(format!("字段「{field_name}」的选项必须是对象"))
        })?;
        let value = obj
            .get("const")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                ElicitationError::new(format!(
                    "字段「{field_name}」的选项缺少字符串 const"
                ))
            })?
            .to_string();
        if value.chars().count() > MAX_STRING_LEN {
            return Err(ElicitationError::new(format!(
                "字段「{field_name}」的选项值超过长度上限（最多 {MAX_STRING_LEN} 字）"
            )));
        }
        if !seen.insert(value.clone()) {
            return Err(ElicitationError::new(format!(
                "字段「{field_name}」存在重复选项"
            )));
        }
        let title = opt_string(obj, "title", &format!("字段「{field_name}」的选项标题"), MAX_TITLE_LEN)?;
        let description = opt_string(
            obj,
            "description",
            &format!("字段「{field_name}」的选项描述"),
            MAX_DESCRIPTION_LEN,
        )?;
        out.push(ElicitationOption {
            value,
            title,
            description,
        });
    }
    Ok(out)
}

fn parse_field(
    name: &str,
    prop: &Value,
    required: bool,
) -> Result<ElicitationField, ElicitationError> {
    let obj = prop.as_object().ok_or_else(|| {
        ElicitationError::new(format!("字段「{name}」的 schema 必须是对象"))
    })?;
    let title = opt_string(obj, "title", &format!("字段「{name}」的标题"), MAX_TITLE_LEN)?;
    let description = opt_string(
        obj,
        "description",
        &format!("字段「{name}」的描述"),
        MAX_DESCRIPTION_LEN,
    )?;

    let mut field = ElicitationField {
        name: name.to_string(),
        kind: KIND_UNKNOWN.to_string(),
        title,
        description,
        required,
        default: None,
        min_length: None,
        max_length: None,
        format: None,
        minimum: None,
        maximum: None,
        options: Vec::new(),
        min_items: None,
        max_items: None,
        raw: Some(prop.clone()),
    };

    let ty = match obj.get("type") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => {
            return Err(ElicitationError::new(format!(
                "字段「{name}」的 type 必须是字符串"
            )));
        }
    };
    let enum_val = obj.get("enum");
    let one_of = obj.get("oneOf");

    match ty {
        Some("string") => {
            if let Some(ev) = enum_val {
                field.kind = KIND_SINGLE_SELECT.to_string();
                field.options = parse_string_enum(ev, name)?;
                field.raw = None;
            } else if let Some(oo) = one_of {
                field.kind = KIND_SINGLE_SELECT.to_string();
                field.options = parse_titled_options(oo, name)?;
                field.raw = None;
            } else {
                field.kind = KIND_STRING.to_string();
                let min = opt_u64(obj, "minLength")?.map(|v| v as usize);
                let max = opt_u64(obj, "maxLength")?.map(|v| (v as usize).min(MAX_STRING_LEN));
                if min.is_some_and(|m| m > MAX_STRING_LEN) {
                    return Err(ElicitationError::new(format!(
                        "字段「{name}」的 minLength 超过上限（最多 {MAX_STRING_LEN}）"
                    )));
                }
                if let (Some(a), Some(b)) = (min, max) {
                    if a > b {
                        return Err(ElicitationError::new(format!(
                            "字段「{name}」的 minLength 大于 maxLength"
                        )));
                    }
                }
                field.min_length = min;
                field.max_length = max;
                field.format = obj
                    .get("format")
                    .and_then(|v| v.as_str())
                    .map(|s| s.chars().take(64).collect());
                field.raw = None;
            }
            field.default = obj.get("default").filter(|v| !v.is_null()).cloned();
        }
        Some("number") | Some("integer") => {
            let is_int = ty == Some("integer");
            field.kind = if is_int { KIND_INTEGER } else { KIND_NUMBER }.to_string();
            let min = opt_f64(obj, "minimum")?;
            let max = opt_f64(obj, "maximum")?;
            if let (Some(a), Some(b)) = (min, max) {
                if a > b {
                    return Err(ElicitationError::new(format!(
                        "字段「{name}」的 minimum 大于 maximum"
                    )));
                }
            }
            field.minimum = min;
            field.maximum = max;
            field.default = obj.get("default").filter(|v| !v.is_null()).cloned();
            field.raw = None;
        }
        Some("boolean") => {
            field.kind = KIND_BOOLEAN.to_string();
            field.default = obj.get("default").filter(|v| !v.is_null()).cloned();
            field.raw = None;
        }
        Some("array") => {
            let mut parsed_items = false;
            if let Some(items) = obj.get("items") {
                if let Some(iobj) = items.as_object() {
                    if let Some(ev) = iobj.get("enum") {
                        field.kind = KIND_MULTI_SELECT.to_string();
                        field.options = parse_string_enum(ev, name)?;
                        parsed_items = true;
                    } else if let Some(any_of) = iobj.get("anyOf") {
                        field.kind = KIND_MULTI_SELECT.to_string();
                        field.options = parse_titled_options(any_of, name)?;
                        parsed_items = true;
                    }
                }
            }
            if parsed_items {
                let min = opt_u64(obj, "minItems")?.map(|v| v as usize);
                let max = opt_u64(obj, "maxItems")?.map(|v| (v as usize).min(MAX_ARRAY_ITEMS));
                if min.is_some_and(|m| m > MAX_ARRAY_ITEMS) {
                    return Err(ElicitationError::new(format!(
                        "字段「{name}」的 minItems 超过上限（最多 {MAX_ARRAY_ITEMS}）"
                    )));
                }
                if let (Some(a), Some(b)) = (min, max) {
                    if a > b {
                        return Err(ElicitationError::new(format!(
                            "字段「{name}」的 minItems 大于 maxItems"
                        )));
                    }
                }
                field.min_items = min;
                field.max_items = max;
                field.default = obj.get("default").filter(|v| !v.is_null()).cloned();
                field.raw = None;
            } else {
                // 未知数组 items：保留原始字段 schema，不崩溃也不渲染成已知控件
                field.kind = KIND_UNKNOWN.to_string();
                field.raw = Some(prop.clone());
            }
        }
        Some(_) => {
            // 未知字段类型：保留原始字段 schema
            field.kind = KIND_UNKNOWN.to_string();
            field.raw = Some(prop.clone());
        }
        None => {
            if let Some(ev) = enum_val {
                field.kind = KIND_SINGLE_SELECT.to_string();
                field.options = parse_string_enum(ev, name)?;
                field.raw = None;
                field.default = obj.get("default").filter(|v| !v.is_null()).cloned();
            } else if let Some(oo) = one_of {
                field.kind = KIND_SINGLE_SELECT.to_string();
                field.options = parse_titled_options(oo, name)?;
                field.raw = None;
                field.default = obj.get("default").filter(|v| !v.is_null()).cloned();
            } else {
                field.kind = KIND_UNKNOWN.to_string();
                field.raw = Some(prop.clone());
            }
        }
    }

    // 默认值不合法时忽略默认值，但不拒绝整个表单
    if let Some(d) = field.default.clone() {
        if validate_field_value(&field, &d).is_err() {
            field.default = None;
        }
    }
    Ok(field)
}

fn parse_form_schema(schema: &Value) -> Result<ElicitationFormSpec, ElicitationError> {
    let obj = schema
        .as_object()
        .ok_or_else(|| ElicitationError::new("requestedSchema 必须是对象"))?;
    let raw_len = serde_json::to_string(schema).map(|s| s.len()).unwrap_or(0);
    if raw_len > MAX_SCHEMA_BYTES {
        return Err(ElicitationError::new(format!(
            "requestedSchema 过大（最多 {MAX_SCHEMA_BYTES} 字节）"
        )));
    }
    if let Some(ty) = obj.get("type") {
        if ty != &Value::String("object".to_string()) {
            return Err(ElicitationError::new(
                "requestedSchema.type 只支持 object",
            ));
        }
    }
    let title = opt_string(obj, "title", "表单标题", MAX_TITLE_LEN)?;
    let description = opt_string(obj, "description", "表单描述", MAX_DESCRIPTION_LEN)?;

    let mut required_set = BTreeSet::new();
    match obj.get("required") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_FIELDS {
                return Err(ElicitationError::new(format!(
                    "required 字段过多（最多 {MAX_FIELDS} 个）"
                )));
            }
            for it in items {
                let s = it.as_str().ok_or_else(|| {
                    ElicitationError::new("required 必须是字符串数组")
                })?;
                if s.chars().count() > MAX_FIELD_NAME_LEN {
                    return Err(ElicitationError::new(
                        "required 中的字段名过长",
                    ));
                }
                required_set.insert(s.to_string());
            }
        }
        Some(_) => return Err(ElicitationError::new("required 必须是字符串数组")),
    }

    let props = match obj.get("properties") {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => Some(m),
        Some(_) => return Err(ElicitationError::new("requestedSchema.properties 必须是对象")),
    };

    let mut fields = Vec::new();
    if let Some(m) = props {
        if m.len() > MAX_FIELDS {
            return Err(ElicitationError::new(format!(
                "表单字段过多（最多 {MAX_FIELDS} 个）"
            )));
        }
        for (name, prop) in m {
            if name.trim().is_empty() {
                return Err(ElicitationError::new("字段名不能为空"));
            }
            if name.chars().count() > MAX_FIELD_NAME_LEN {
                return Err(ElicitationError::new(format!(
                    "字段名过长（最多 {MAX_FIELD_NAME_LEN} 字）：{name}"
                )));
            }
            fields.push(parse_field(name, prop, required_set.contains(name))?);
        }
    }

    Ok(ElicitationFormSpec {
        title,
        description,
        fields,
        raw_schema: Some(schema.clone()),
    })
}

/// 校验 URL：仅接受 http/https，且要求非空主机名。
pub fn validate_url(raw: &str) -> Result<String, ElicitationError> {
    let url = raw.trim();
    if url.is_empty() {
        return Err(ElicitationError::new("url 不能为空"));
    }
    if url.chars().count() > MAX_URL_LEN {
        return Err(ElicitationError::new(format!(
            "url 超过长度上限（最多 {MAX_URL_LEN} 字）"
        )));
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ElicitationError::new("url 不能包含空白或控制字符"));
    }
    let lower = url.to_ascii_lowercase();
    let scheme_len = if lower.starts_with("https://") {
        8
    } else if lower.starts_with("http://") {
        7
    } else {
        return Err(ElicitationError::new("url 仅支持 http/https 协议"));
    };
    let rest = &url[scheme_len..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        // IPv6 字面量：[::1]:8080
        host_port
            .split(']')
            .next()
            .map(|s| s.trim_start_matches('['))
            .unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(ElicitationError::new("url 缺少主机名"));
    }
    Ok(url.to_string())
}

fn check_string_len(field: &ElicitationField, s: &str) -> Result<(), ElicitationError> {
    let label = field.title.as_deref().unwrap_or(&field.name);
    let len = s.chars().count();
    if len > MAX_STRING_LEN {
        return Err(ElicitationError::new(format!(
            "字段「{label}」超过最大长度（最多 {MAX_STRING_LEN} 字）"
        )));
    }
    if let Some(min) = field.min_length {
        if len < min {
            return Err(ElicitationError::new(format!(
                "字段「{label}」至少需要 {min} 个字"
            )));
        }
    }
    if let Some(max) = field.max_length {
        if len > max {
            return Err(ElicitationError::new(format!(
                "字段「{label}」最多 {max} 个字"
            )));
        }
    }
    Ok(())
}

/// 按字段类型校验单个值并转换为协议内容值。
fn validate_field_value(
    field: &ElicitationField,
    value: &Value,
) -> Result<ElicitationContentValue, ElicitationError> {
    let label = field.title.as_deref().unwrap_or(&field.name);
    match field.kind.as_str() {
        KIND_STRING => {
            let Value::String(s) = value else {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」必须是字符串"
                )));
            };
            check_string_len(field, s)?;
            Ok(ElicitationContentValue::String(s.clone()))
        }
        KIND_NUMBER => {
            let Value::Number(n) = value else {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」必须是数字"
                )));
            };
            let f = n
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| ElicitationError::new(format!("字段「{label}」必须是数字")))?;
            if let Some(min) = field.minimum {
                if f < min {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」不能小于 {min}"
                    )));
                }
            }
            if let Some(max) = field.maximum {
                if f > max {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」不能大于 {max}"
                    )));
                }
            }
            Ok(ElicitationContentValue::Number(f))
        }
        KIND_INTEGER => {
            let Value::Number(n) = value else {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」必须是整数"
                )));
            };
            let iv = n
                .as_i64()
                .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
                .ok_or_else(|| ElicitationError::new(format!("字段「{label}」必须是整数")))?;
            let fv = iv as f64;
            if let Some(min) = field.minimum {
                if fv < min {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」不能小于 {min}"
                    )));
                }
            }
            if let Some(max) = field.maximum {
                if fv > max {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」不能大于 {max}"
                    )));
                }
            }
            Ok(ElicitationContentValue::Integer(iv))
        }
        KIND_BOOLEAN => {
            let Value::Bool(b) = value else {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」必须是布尔值"
                )));
            };
            Ok(ElicitationContentValue::Boolean(*b))
        }
        KIND_SINGLE_SELECT => {
            let Value::String(s) = value else {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」必须是字符串选项"
                )));
            };
            if !field.options.iter().any(|o| &o.value == s) {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」的值不在可选范围内"
                )));
            }
            Ok(ElicitationContentValue::String(s.clone()))
        }
        KIND_MULTI_SELECT => {
            let Value::Array(arr) = value else {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」必须是字符串数组"
                )));
            };
            if arr.len() > MAX_ARRAY_ITEMS {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」选项过多（最多 {MAX_ARRAY_ITEMS} 个）"
                )));
            }
            if let Some(min) = field.min_items {
                if arr.len() < min {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」至少选择 {min} 项"
                    )));
                }
            }
            if let Some(max) = field.max_items {
                if arr.len() > max {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」最多选择 {max} 项"
                    )));
                }
            }
            let mut seen = BTreeSet::new();
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let Value::String(s) = item else {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」的选项必须是字符串"
                    )));
                };
                if !field.options.iter().any(|o| &o.value == s) {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」包含不在可选范围内的值"
                    )));
                }
                if !seen.insert(s.clone()) {
                    return Err(ElicitationError::new(format!(
                        "字段「{label}」包含重复选项"
                    )));
                }
                out.push(s.clone());
            }
            Ok(ElicitationContentValue::StringArray(out))
        }
        _ => Err(ElicitationError::new(format!(
            "字段「{label}」的类型暂不支持填写"
        ))),
    }
}

/// 校验用户提交的 content 并转换为协议内容值。
///
/// - 必填字段缺失 / 为 null 时报错；
/// - 非必填字段缺失或为 null 时忽略；
/// - 未知字段名直接拒绝；
/// - 字段类型、范围、长度、枚举合法值都在这里校验。
pub fn validate_content(
    form: &ElicitationFormSpec,
    content: &Value,
) -> Result<BTreeMap<String, ElicitationContentValue>, ElicitationError> {
    let obj = match content {
        Value::Null => None,
        Value::Object(m) => Some(m),
        _ => return Err(ElicitationError::new("回答内容必须是对象")),
    };
    if let Some(m) = obj {
        for key in m.keys() {
            if !form.fields.iter().any(|f| &f.name == key) {
                return Err(ElicitationError::new(format!("未知字段：{key}")));
            }
        }
    }

    let mut out = BTreeMap::new();
    for field in &form.fields {
        let value = obj
            .and_then(|m| m.get(&field.name))
            .filter(|v| !v.is_null());
        match value {
            None => {
                if field.required {
                    let label = field.title.as_deref().unwrap_or(&field.name);
                    return Err(ElicitationError::new(format!("字段「{label}」为必填")));
                }
            }
            Some(v) => {
                let cv = validate_field_value(field, v)?;
                out.insert(field.name.clone(), cv);
            }
        }
    }
    Ok(out)
}

fn serialize_response(resp: &CreateElicitationResponse) -> Value {
    serde_json::to_value(resp).unwrap_or_else(|_| serde_json::json!({ "action": "cancel" }))
}

/// 构造 `accept` 响应（带 content；url 模式可为 None）。
pub fn response_accept(content: Option<BTreeMap<String, ElicitationContentValue>>) -> Value {
    let accept = ElicitationAcceptAction::new().content(content);
    serialize_response(&CreateElicitationResponse::new(ElicitationAction::Accept(accept)))
}

/// 构造 `decline` 响应。
pub fn response_decline() -> Value {
    serialize_response(&CreateElicitationResponse::new(ElicitationAction::Decline))
}

/// 构造 `cancel` 响应。
pub fn response_cancel() -> Value {
    serialize_response(&CreateElicitationResponse::new(ElicitationAction::Cancel))
}

static NEXT_ELICITATION_ID: AtomicU64 = AtomicU64::new(1);

/// 生成本地提问请求 id（用于前端回传 answer_elicitation）。
pub fn next_elicitation_id() -> String {
    let n = NEXT_ELICITATION_ID.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("elicit-{ts:x}-{n:x}")
}

/// 把 message 压成单行摘要用于审计 / 通知（不落用户回答值）。
pub fn summarize_message(msg: &str, max_chars: usize) -> String {
    let single = msg.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max_chars {
        single
    } else {
        let head: String = single.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full_form_params() -> Value {
        json!({
            "sessionId": "sess-1",
            "toolCallId": "tc-1",
            "requestId": "req-1",
            "mode": "form",
            "message": "请填写发布信息",
            "requestedSchema": {
                "type": "object",
                "title": "发布表单",
                "description": "用于收集发布参数",
                "properties": {
                    "title": {
                        "type": "string",
                        "title": "标题",
                        "description": "不超过 20 字",
                        "minLength": 2,
                        "maxLength": 20,
                        "default": "周报"
                    },
                    "ratio": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.5 },
                    "count": { "type": "integer", "minimum": 1, "maximum": 10, "default": 3 },
                    "publish": { "type": "boolean", "title": "立即发布", "default": true },
                    "level": {
                        "type": "string",
                        "title": "级别",
                        "enum": ["low", "mid", "high"],
                        "default": "mid"
                    },
                    "tone": {
                        "type": "string",
                        "title": "语气",
                        "oneOf": [
                            { "const": "formal", "title": "正式", "description": "书面语" },
                            { "const": "casual", "title": "口语" }
                        ]
                    },
                    "tags": {
                        "type": "array",
                        "title": "标签",
                        "minItems": 1,
                        "maxItems": 3,
                        "items": { "type": "string", "enum": ["go", "rust", "ts"] },
                        "default": ["go"]
                    },
                    "channels": {
                        "type": "array",
                        "title": "渠道",
                        "items": {
                            "anyOf": [
                                { "const": "web", "title": "网页" },
                                { "const": "app", "title": "应用" }
                            ]
                        }
                    }
                },
                "required": ["title", "level"]
            }
        })
    }

    #[test]
    fn parses_form_schema_with_all_supported_types() {
        let req = ElicitationRequest::parse(&full_form_params()).unwrap();
        assert_eq!(req.mode, "form");
        assert_eq!(req.message, "请填写发布信息");
        assert_eq!(req.scope.session_id.as_deref(), Some("sess-1"));
        assert_eq!(req.scope.tool_call_id.as_deref(), Some("tc-1"));
        assert_eq!(req.scope.request_id.as_deref(), Some("req-1"));
        let form = req.form.unwrap();
        assert_eq!(form.title.as_deref(), Some("发布表单"));
        assert!(form.raw_schema.is_some());
        let by_name: BTreeMap<_, _> = form.fields.iter().map(|f| (f.name.as_str(), f)).collect();
        assert_eq!(by_name["title"].kind, KIND_STRING);
        assert!(by_name["title"].required);
        assert_eq!(by_name["title"].min_length, Some(2));
        assert_eq!(by_name["title"].max_length, Some(20));
        assert_eq!(by_name["title"].default, Some(json!("周报")));
        assert_eq!(by_name["ratio"].kind, KIND_NUMBER);
        assert_eq!(by_name["ratio"].minimum, Some(0.0));
        assert_eq!(by_name["ratio"].maximum, Some(1.0));
        assert_eq!(by_name["count"].kind, KIND_INTEGER);
        assert_eq!(by_name["publish"].kind, KIND_BOOLEAN);
        assert_eq!(by_name["publish"].default, Some(json!(true)));
        assert_eq!(by_name["level"].kind, KIND_SINGLE_SELECT);
        assert_eq!(by_name["level"].options.len(), 3);
        assert_eq!(by_name["tone"].kind, KIND_SINGLE_SELECT);
        assert_eq!(by_name["tone"].options[0].title.as_deref(), Some("正式"));
        assert_eq!(by_name["tags"].kind, KIND_MULTI_SELECT);
        assert_eq!(by_name["tags"].min_items, Some(1));
        assert_eq!(by_name["tags"].max_items, Some(3));
        assert_eq!(by_name["tags"].options.len(), 3);
        assert_eq!(by_name["channels"].kind, KIND_MULTI_SELECT);
        assert_eq!(by_name["channels"].options[1].title.as_deref(), Some("应用"));
    }

    #[test]
    fn validates_valid_content_for_all_types() {
        let req = ElicitationRequest::parse(&full_form_params()).unwrap();
        let form = req.form.unwrap();
        let content = json!({
            "title": "本周总结",
            "ratio": 0.75,
            "count": 4,
            "publish": false,
            "level": "high",
            "tone": "formal",
            "tags": ["go", "ts"],
            "channels": ["web"]
        });
        let mapped = validate_content(&form, &content).unwrap();
        assert_eq!(mapped.get("title"), Some(&ElicitationContentValue::String("本周总结".into())));
        assert_eq!(mapped.get("ratio"), Some(&ElicitationContentValue::Number(0.75)));
        assert_eq!(mapped.get("count"), Some(&ElicitationContentValue::Integer(4)));
        assert_eq!(mapped.get("publish"), Some(&ElicitationContentValue::Boolean(false)));
        assert_eq!(mapped.get("level"), Some(&ElicitationContentValue::String("high".into())));
        assert_eq!(
            mapped.get("tags"),
            Some(&ElicitationContentValue::StringArray(vec!["go".into(), "ts".into()]))
        );
    }

    #[test]
    fn optional_fields_can_be_omitted_or_null() {
        let req = ElicitationRequest::parse(&full_form_params()).unwrap();
        let form = req.form.unwrap();
        let mapped = validate_content(&form, &json!({ "title": "ok", "level": "low", "count": null })).unwrap();
        assert_eq!(mapped.len(), 2);
        assert!(!mapped.contains_key("count"));
    }

    #[test]
    fn rejects_missing_required_and_invalid_values() {
        let req = ElicitationRequest::parse(&full_form_params()).unwrap();
        let form = req.form.unwrap();
        // 必填缺失
        assert!(validate_content(&form, &json!({ "level": "low" })).unwrap_err().0.contains("必填"));
        // 字符串类型错误
        assert!(validate_content(&form, &json!({ "title": 123, "level": "low" })).is_err());
        // 字符串过短 / 过长
        assert!(validate_content(&form, &json!({ "title": "a", "level": "low" })).is_err());
        let too_long: String = "x".repeat(21);
        assert!(validate_content(&form, &json!({ "title": too_long, "level": "low" })).is_err());
        // 数字越界
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "ratio": 1.5 })).is_err());
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "count": 0 })).is_err());
        // 非整数
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "count": 2.5 })).is_err());
        // 布尔类型错误
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "publish": "yes" })).is_err());
        // 枚举非法值
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "urgent" })).is_err());
        // 多选非法值 / 数量越界 / 重复 / 非数组
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "tags": ["python"] })).is_err());
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "tags": [] })).is_err());
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "tags": ["go", "go"] })).is_err());
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "tags": "go" })).is_err());
        assert!(
            validate_content(&form, &json!({ "title": "ok", "level": "low", "tags": ["go", "rust", "ts", "go"] })).is_err()
        );
        // 未知字段
        assert!(validate_content(&form, &json!({ "title": "ok", "level": "low", "extra": 1 })).is_err());
        // content 不是对象
        assert!(validate_content(&form, &json!("nope")).is_err());
    }

    #[test]
    fn rejects_overlong_string_content() {
        let params = json!({
            "mode": "form",
            "message": "m",
            "requestedSchema": {
                "type": "object",
                "properties": { "note": { "type": "string" } }
            }
        });
        let form = ElicitationRequest::parse(&params).unwrap().form.unwrap();
        let huge = "a".repeat(MAX_STRING_LEN + 1);
        assert!(validate_content(&form, &json!({ "note": huge })).is_err());
    }

    #[test]
    fn unknown_field_type_and_unknown_array_items_keep_raw_schema() {
        let params = json!({
            "mode": "form",
            "message": "自定义类型",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "weird": { "type": "date-range", "x-custom": true },
                    "list": { "type": "array", "items": { "type": "number" } },
                    "missingType": { "description": "无类型" }
                },
                "required": ["weird"]
            }
        });
        let req = ElicitationRequest::parse(&params).unwrap();
        let form = req.form.clone().unwrap();
        assert!(form.raw_schema.is_some());
        let by_name: BTreeMap<_, _> = form.fields.iter().map(|f| (f.name.as_str(), f)).collect();
        assert_eq!(by_name["weird"].kind, KIND_UNKNOWN);
        assert_eq!(by_name["weird"].raw.as_ref().unwrap()["type"], "date-range");
        assert!(by_name["weird"].required);
        assert_eq!(by_name["list"].kind, KIND_UNKNOWN);
        assert_eq!(by_name["list"].raw.as_ref().unwrap()["items"]["type"], "number");
        assert_eq!(by_name["missingType"].kind, KIND_UNKNOWN);
        // 未知字段类型不能提交值
        assert!(validate_content(&form, &json!({ "weird": "2024-01-01" })).is_err());
    }

    #[test]
    fn unknown_mode_is_preserved_without_panic() {
        let params = json!({
            "mode": "custom_future_mode",
            "message": "未来模式",
            "sessionId": "s1",
            "payload": { "x": 1 }
        });
        let req = ElicitationRequest::parse(&params).unwrap();
        assert_eq!(req.mode, "custom_future_mode");
        assert!(!req.is_supported());
        assert!(req.form.is_none());
        assert!(req.url.is_none());
        assert_eq!(req.raw.unwrap()["payload"]["x"], 1);
    }

    #[test]
    fn rejects_invalid_schema_shapes_without_panic() {
        // 缺少 message
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "requestedSchema": {} })).is_err());
        // 空 message
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "  ", "requestedSchema": {} })).is_err());
        // 缺少 requestedSchema
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "hi" })).is_err());
        // requestedSchema 不是对象
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "hi", "requestedSchema": [] })).is_err());
        // type 不是 object
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "hi", "requestedSchema": { "type": "array" } })).is_err());
        // properties 非法
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "hi", "requestedSchema": { "properties": [] } })).is_err());
        // required 非法
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "hi", "requestedSchema": { "required": "a" } })).is_err());
        // enum 非法
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "hi",
            "requestedSchema": { "properties": { "a": { "type": "string", "enum": [1, 2] } } }
        })).is_err());
        // oneOf 缺 const
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "hi",
            "requestedSchema": { "properties": { "a": { "type": "string", "oneOf": [{ "title": "x" }] } } }
        })).is_err());
        // 字段 schema 不是对象
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "hi",
            "requestedSchema": { "properties": { "a": "string" } }
        })).is_err());
        // 非字符串 mode
        assert!(ElicitationRequest::parse(&json!({ "mode": 1, "message": "hi" })).is_err());
        // 参数不是对象
        assert!(ElicitationRequest::parse(&json!([])).is_err());
    }

    #[test]
    fn enforces_limits() {
        // message 过长
        let long_msg = "a".repeat(MAX_MESSAGE_LEN + 1);
        assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": long_msg, "requestedSchema": {} })).is_err());

        // 字段过多
        let mut props = Map::new();
        for i in 0..=MAX_FIELDS {
            props.insert(format!("f{i}"), json!({ "type": "string" }));
        }
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m", "requestedSchema": { "type": "object", "properties": props }
        })).is_err());

        // 字段名过长
        let long_name = "n".repeat(MAX_FIELD_NAME_LEN + 1);
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { long_name: { "type": "string" } } }
        })).is_err());

        // 标题 / 描述过长
        let long_title = "t".repeat(MAX_TITLE_LEN + 1);
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "title": long_title } } }
        })).is_err());
        let long_desc = "d".repeat(MAX_DESCRIPTION_LEN + 1);
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "description": long_desc } } }
        })).is_err());

        // 选项过多
        let many: Vec<Value> = (0..=MAX_OPTIONS).map(|i| json!(format!("o{i}"))).collect();
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "enum": many } } }
        })).is_err());

        // maxLength 被收敛到绝对上限
        let req = ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "maxLength": 999999 } } }
        }))
        .unwrap();
        assert_eq!(req.form.unwrap().fields[0].max_length, Some(MAX_STRING_LEN));

        // 原始 schema 过大
        let big = "x".repeat(MAX_SCHEMA_BYTES + 1);
        assert!(ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "description": big } } }
        }))
        .is_err());
    }

    #[test]
    fn url_mode_requires_http_or_https_and_elicitation_id() {
        let ok = ElicitationRequest::parse(&json!({
            "mode": "url",
            "message": "请在浏览器完成登录",
            "elicitationId": "el-1",
            "url": "https://example.com/auth?x=1"
        }))
        .unwrap();
        let spec = ok.url.unwrap();
        assert_eq!(spec.elicitation_id, "el-1");
        assert_eq!(spec.url, "https://example.com/auth?x=1");

        let ok_http = ElicitationRequest::parse(&json!({
            "mode": "url", "message": "m", "elicitationId": "e", "url": "http://localhost:3000/cb"
        }))
        .unwrap();
        assert!(ok_http.is_supported());

        for bad in [
            "javascript:alert(1)",
            "file:///C:/secret.txt",
            "ftp://example.com/a",
            "data:text/html,<h1>x</h1>",
            "mailto:a@b.com",
            "https://",
            "http:///path",
            "",
        ] {
            assert!(
                ElicitationRequest::parse(&json!({
                    "mode": "url", "message": "m", "elicitationId": "e", "url": bad
                }))
                .is_err(),
                "应拒绝 URL: {bad}"
            );
        }

        // 空 / 缺失 elicitationId
        assert!(ElicitationRequest::parse(&json!({
            "mode": "url", "message": "m", "elicitationId": "  ", "url": "https://example.com"
        })).is_err());
        assert!(ElicitationRequest::parse(&json!({
            "mode": "url", "message": "m", "url": "https://example.com"
        })).is_err());

        // URL 过长
        let long_url = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        assert!(validate_url(&long_url).is_err());
    }

    #[test]
    fn response_json_shapes_match_protocol() {
        let mut content = BTreeMap::new();
        content.insert("name".to_string(), ElicitationContentValue::String("Fly".into()));
        content.insert("age".to_string(), ElicitationContentValue::Integer(20));
        content.insert("score".to_string(), ElicitationContentValue::Number(1.5));
        content.insert("ok".to_string(), ElicitationContentValue::Boolean(true));
        content.insert(
            "tags".to_string(),
            ElicitationContentValue::StringArray(vec!["a".into(), "b".into()]),
        );
        let accept = response_accept(Some(content));
        assert_eq!(accept["action"], "accept");
        assert_eq!(accept["content"]["name"], "Fly");
        assert_eq!(accept["content"]["age"], 20);
        assert_eq!(accept["content"]["score"], 1.5);
        assert_eq!(accept["content"]["ok"], true);
        assert_eq!(accept["content"]["tags"], json!(["a", "b"]));

        let accept_empty = response_accept(None);
        assert_eq!(accept_empty["action"], "accept");
        assert!(accept_empty.get("content").is_none());

        assert_eq!(response_decline(), json!({ "action": "decline" }));
        assert_eq!(response_cancel(), json!({ "action": "cancel" }));
        // 不应出现旧的权限形状
        assert!(response_decline().get("outcome").is_none());
    }

    #[test]
    fn legacy_form_without_mode_is_accepted() {
        let req = ElicitationRequest::parse(&json!({
            "message": "旧格式",
            "requestedSchema": { "properties": { "name": { "type": "string" } }, "required": ["name"] }
        }))
        .unwrap();
        assert_eq!(req.mode, "form");
        assert!(req.form.is_some());
    }

    #[test]
    fn invalid_default_is_dropped_not_fatal() {
        let req = ElicitationRequest::parse(&json!({
            "mode": "form",
            "message": "m",
            "requestedSchema": {
                "properties": {
                    "level": { "type": "string", "enum": ["a", "b"], "default": "zzz" }
                }
            }
        }))
        .unwrap();
        assert!(req.form.unwrap().fields[0].default.is_none());
    }
}