use super::types::{
    ElicitationError, ElicitationField, ElicitationFormSpec, KIND_BOOLEAN, KIND_INTEGER,
    KIND_MULTI_SELECT, KIND_NUMBER, KIND_SINGLE_SELECT, KIND_STRING, MAX_ARRAY_ITEMS,
    MAX_STRING_LEN,
};
use agent_client_protocol::v1::schema::ElicitationContentValue;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
fn check_string_len(field: &ElicitationField, s: &str) -> Result<(), ElicitationError> {
    let label = field.title.as_deref().unwrap_or(&field.name);
    let len = s.chars().count();
    if len > MAX_STRING_LEN {
        return Err(ElicitationError::new(format!(
            "字段「{label}」超过最大长度（最多 {MAX_STRING_LEN} 字）"
        )));
    }
    if let Some(min) = field.min_length
        && len < min
    {
        return Err(ElicitationError::new(format!(
            "字段「{label}」至少需要 {min} 个字"
        )));
    }
    if let Some(max) = field.max_length
        && len > max
    {
        return Err(ElicitationError::new(format!(
            "字段「{label}」最多 {max} 个字"
        )));
    }
    Ok(())
}

/// 按字段类型校验单个值并转换为协议内容值。
pub(super) fn validate_field_value(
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
                return Err(ElicitationError::new(format!("字段「{label}」必须是数字")));
            };
            let f = n
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| ElicitationError::new(format!("字段「{label}」必须是数字")))?;
            if let Some(min) = field.minimum
                && f < min
            {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」不能小于 {min}"
                )));
            }
            if let Some(max) = field.maximum
                && f > max
            {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」不能大于 {max}"
                )));
            }
            Ok(ElicitationContentValue::Number(f))
        }
        KIND_INTEGER => {
            let Value::Number(n) = value else {
                return Err(ElicitationError::new(format!("字段「{label}」必须是整数")));
            };
            let iv = n
                .as_i64()
                .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
                .ok_or_else(|| ElicitationError::new(format!("字段「{label}」必须是整数")))?;
            let fv = iv as f64;
            if let Some(min) = field.minimum
                && fv < min
            {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」不能小于 {min}"
                )));
            }
            if let Some(max) = field.maximum
                && fv > max
            {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」不能大于 {max}"
                )));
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
            if let Some(min) = field.min_items
                && arr.len() < min
            {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」至少选择 {min} 项"
                )));
            }
            if let Some(max) = field.max_items
                && arr.len() > max
            {
                return Err(ElicitationError::new(format!(
                    "字段「{label}」最多选择 {max} 项"
                )));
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
