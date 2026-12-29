use super::parse::validate_url;
use super::response::{response_accept, response_cancel, response_decline};
use super::types::{
    ElicitationRequest, KIND_BOOLEAN, KIND_INTEGER, KIND_MULTI_SELECT, KIND_NUMBER,
    KIND_SINGLE_SELECT, KIND_STRING, KIND_UNKNOWN, MAX_DESCRIPTION_LEN, MAX_FIELD_NAME_LEN,
    MAX_FIELDS, MAX_MESSAGE_LEN, MAX_OPTIONS, MAX_SCHEMA_BYTES, MAX_STRING_LEN, MAX_TITLE_LEN,
    MAX_URL_LEN,
};
use super::validate::validate_content;
use agent_client_protocol::v1::schema::ElicitationContentValue;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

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
    assert_eq!(
        by_name["channels"].options[1].title.as_deref(),
        Some("应用")
    );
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
    assert_eq!(
        mapped.get("title"),
        Some(&ElicitationContentValue::String("本周总结".into()))
    );
    assert_eq!(
        mapped.get("ratio"),
        Some(&ElicitationContentValue::Number(0.75))
    );
    assert_eq!(
        mapped.get("count"),
        Some(&ElicitationContentValue::Integer(4))
    );
    assert_eq!(
        mapped.get("publish"),
        Some(&ElicitationContentValue::Boolean(false))
    );
    assert_eq!(
        mapped.get("level"),
        Some(&ElicitationContentValue::String("high".into()))
    );
    assert_eq!(
        mapped.get("tags"),
        Some(&ElicitationContentValue::StringArray(vec![
            "go".into(),
            "ts".into()
        ]))
    );
}

#[test]
fn optional_fields_can_be_omitted_or_null() {
    let req = ElicitationRequest::parse(&full_form_params()).unwrap();
    let form = req.form.unwrap();
    let mapped = validate_content(
        &form,
        &json!({ "title": "ok", "level": "low", "count": null }),
    )
    .unwrap();
    assert_eq!(mapped.len(), 2);
    assert!(!mapped.contains_key("count"));
}

#[test]
fn rejects_missing_required_and_invalid_values() {
    let req = ElicitationRequest::parse(&full_form_params()).unwrap();
    let form = req.form.unwrap();
    // 必填缺失
    assert!(
        validate_content(&form, &json!({ "level": "low" }))
            .unwrap_err()
            .0
            .contains("必填")
    );
    // 字符串类型错误
    assert!(validate_content(&form, &json!({ "title": 123, "level": "low" })).is_err());
    // 字符串过短 / 过长
    assert!(validate_content(&form, &json!({ "title": "a", "level": "low" })).is_err());
    let too_long: String = "x".repeat(21);
    assert!(validate_content(&form, &json!({ "title": too_long, "level": "low" })).is_err());
    // 数字越界
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "ratio": 1.5 })
        )
        .is_err()
    );
    assert!(
        validate_content(&form, &json!({ "title": "ok", "level": "low", "count": 0 })).is_err()
    );
    // 非整数
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "count": 2.5 })
        )
        .is_err()
    );
    // 布尔类型错误
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "publish": "yes" })
        )
        .is_err()
    );
    // 枚举非法值
    assert!(validate_content(&form, &json!({ "title": "ok", "level": "urgent" })).is_err());
    // 多选非法值 / 数量越界 / 重复 / 非数组
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "tags": ["python"] })
        )
        .is_err()
    );
    assert!(
        validate_content(&form, &json!({ "title": "ok", "level": "low", "tags": [] })).is_err()
    );
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "tags": ["go", "go"] })
        )
        .is_err()
    );
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "tags": "go" })
        )
        .is_err()
    );
    assert!(
        validate_content(
            &form,
            &json!({ "title": "ok", "level": "low", "tags": ["go", "rust", "ts", "go"] })
        )
        .is_err()
    );
    // 未知字段
    assert!(
        validate_content(&form, &json!({ "title": "ok", "level": "low", "extra": 1 })).is_err()
    );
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
    assert_eq!(
        by_name["list"].raw.as_ref().unwrap()["items"]["type"],
        "number"
    );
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
    assert!(
        ElicitationRequest::parse(
            &json!({ "mode": "form", "message": "  ", "requestedSchema": {} })
        )
        .is_err()
    );
    // 缺少 requestedSchema
    assert!(ElicitationRequest::parse(&json!({ "mode": "form", "message": "hi" })).is_err());
    // requestedSchema 不是对象
    assert!(
        ElicitationRequest::parse(
            &json!({ "mode": "form", "message": "hi", "requestedSchema": [] })
        )
        .is_err()
    );
    // type 不是 object
    assert!(
        ElicitationRequest::parse(
            &json!({ "mode": "form", "message": "hi", "requestedSchema": { "type": "array" } })
        )
        .is_err()
    );
    // properties 非法
    assert!(
        ElicitationRequest::parse(
            &json!({ "mode": "form", "message": "hi", "requestedSchema": { "properties": [] } })
        )
        .is_err()
    );
    // required 非法
    assert!(
        ElicitationRequest::parse(
            &json!({ "mode": "form", "message": "hi", "requestedSchema": { "required": "a" } })
        )
        .is_err()
    );
    // enum 非法
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "form", "message": "hi",
            "requestedSchema": { "properties": { "a": { "type": "string", "enum": [1, 2] } } }
        }))
        .is_err()
    );
    // oneOf 缺 const
    assert!(ElicitationRequest::parse(&json!({
        "mode": "form", "message": "hi",
        "requestedSchema": { "properties": { "a": { "type": "string", "oneOf": [{ "title": "x" }] } } }
    })).is_err());
    // 字段 schema 不是对象
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "form", "message": "hi",
            "requestedSchema": { "properties": { "a": "string" } }
        }))
        .is_err()
    );
    // 非字符串 mode
    assert!(ElicitationRequest::parse(&json!({ "mode": 1, "message": "hi" })).is_err());
    // 参数不是对象
    assert!(ElicitationRequest::parse(&json!([])).is_err());
}

#[test]
fn enforces_limits() {
    // message 过长
    let long_msg = "a".repeat(MAX_MESSAGE_LEN + 1);
    assert!(
        ElicitationRequest::parse(
            &json!({ "mode": "form", "message": long_msg, "requestedSchema": {} })
        )
        .is_err()
    );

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
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { long_name: { "type": "string" } } }
        }))
        .is_err()
    );

    // 标题 / 描述过长
    let long_title = "t".repeat(MAX_TITLE_LEN + 1);
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "title": long_title } } }
        }))
        .is_err()
    );
    let long_desc = "d".repeat(MAX_DESCRIPTION_LEN + 1);
    assert!(ElicitationRequest::parse(&json!({
        "mode": "form", "message": "m",
        "requestedSchema": { "properties": { "a": { "type": "string", "description": long_desc } } }
    })).is_err());

    // 选项过多
    let many: Vec<Value> = (0..=MAX_OPTIONS).map(|i| json!(format!("o{i}"))).collect();
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "enum": many } } }
        }))
        .is_err()
    );

    // maxLength 被收敛到绝对上限
    let req = ElicitationRequest::parse(&json!({
        "mode": "form", "message": "m",
        "requestedSchema": { "properties": { "a": { "type": "string", "maxLength": 999999 } } }
    }))
    .unwrap();
    assert_eq!(req.form.unwrap().fields[0].max_length, Some(MAX_STRING_LEN));

    // 原始 schema 过大
    let big = "x".repeat(MAX_SCHEMA_BYTES + 1);
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "form", "message": "m",
            "requestedSchema": { "properties": { "a": { "type": "string", "description": big } } }
        }))
        .is_err()
    );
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
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "url", "message": "m", "elicitationId": "  ", "url": "https://example.com"
        }))
        .is_err()
    );
    assert!(
        ElicitationRequest::parse(&json!({
            "mode": "url", "message": "m", "url": "https://example.com"
        }))
        .is_err()
    );

    // URL 过长
    let long_url = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
    assert!(validate_url(&long_url).is_err());
}

#[test]
fn response_json_shapes_match_protocol() {
    let mut content = BTreeMap::new();
    content.insert(
        "name".to_string(),
        ElicitationContentValue::String("Fly".into()),
    );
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
