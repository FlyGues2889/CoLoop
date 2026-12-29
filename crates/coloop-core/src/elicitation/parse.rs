use super::types::{
    ElicitationError, ElicitationField, ElicitationFormSpec, ElicitationOption, ElicitationRequest,
    ElicitationScopeInfo, ElicitationUrlSpec, KIND_BOOLEAN, KIND_INTEGER, KIND_MULTI_SELECT,
    KIND_NUMBER, KIND_SINGLE_SELECT, KIND_STRING, KIND_UNKNOWN, MAX_ARRAY_ITEMS,
    MAX_DESCRIPTION_LEN, MAX_FIELD_NAME_LEN, MAX_FIELDS, MAX_MESSAGE_LEN, MAX_OPTIONS,
    MAX_SCHEMA_BYTES, MAX_STRING_LEN, MAX_TITLE_LEN, MAX_URL_LEN,
};
use super::validate::validate_field_value;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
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
                ElicitationError::new(format!("字段「{field_name}」的选项缺少字符串 const"))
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
        let title = opt_string(
            obj,
            "title",
            &format!("字段「{field_name}」的选项标题"),
            MAX_TITLE_LEN,
        )?;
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
    let obj = prop
        .as_object()
        .ok_or_else(|| ElicitationError::new(format!("字段「{name}」的 schema 必须是对象")))?;
    let title = opt_string(
        obj,
        "title",
        &format!("字段「{name}」的标题"),
        MAX_TITLE_LEN,
    )?;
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
                if let (Some(a), Some(b)) = (min, max)
                    && a > b
                {
                    return Err(ElicitationError::new(format!(
                        "字段「{name}」的 minLength 大于 maxLength"
                    )));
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
            if let (Some(a), Some(b)) = (min, max)
                && a > b
            {
                return Err(ElicitationError::new(format!(
                    "字段「{name}」的 minimum 大于 maximum"
                )));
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
            if let Some(items) = obj.get("items")
                && let Some(iobj) = items.as_object()
            {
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
            if parsed_items {
                let min = opt_u64(obj, "minItems")?.map(|v| v as usize);
                let max = opt_u64(obj, "maxItems")?.map(|v| (v as usize).min(MAX_ARRAY_ITEMS));
                if min.is_some_and(|m| m > MAX_ARRAY_ITEMS) {
                    return Err(ElicitationError::new(format!(
                        "字段「{name}」的 minItems 超过上限（最多 {MAX_ARRAY_ITEMS}）"
                    )));
                }
                if let (Some(a), Some(b)) = (min, max)
                    && a > b
                {
                    return Err(ElicitationError::new(format!(
                        "字段「{name}」的 minItems 大于 maxItems"
                    )));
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
    if let Some(d) = field.default.clone()
        && validate_field_value(&field, &d).is_err()
    {
        field.default = None;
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
    if let Some(ty) = obj.get("type")
        && ty != &Value::String("object".to_string())
    {
        return Err(ElicitationError::new("requestedSchema.type 只支持 object"));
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
                let s = it
                    .as_str()
                    .ok_or_else(|| ElicitationError::new("required 必须是字符串数组"))?;
                if s.chars().count() > MAX_FIELD_NAME_LEN {
                    return Err(ElicitationError::new("required 中的字段名过长"));
                }
                required_set.insert(s.to_string());
            }
        }
        Some(_) => return Err(ElicitationError::new("required 必须是字符串数组")),
    }

    let props = match obj.get("properties") {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => Some(m),
        Some(_) => {
            return Err(ElicitationError::new(
                "requestedSchema.properties 必须是对象",
            ));
        }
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
