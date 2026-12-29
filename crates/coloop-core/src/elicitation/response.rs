use agent_client_protocol::v1::schema::{
    CreateElicitationResponse, ElicitationAcceptAction, ElicitationAction, ElicitationContentValue,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
fn serialize_response(resp: &CreateElicitationResponse) -> Value {
    serde_json::to_value(resp).unwrap_or_else(|_| serde_json::json!({ "action": "cancel" }))
}

/// 构造 `accept` 响应（带 content；url 模式可为 None）。
pub fn response_accept(content: Option<BTreeMap<String, ElicitationContentValue>>) -> Value {
    let accept = ElicitationAcceptAction::new().content(content);
    serialize_response(&CreateElicitationResponse::new(ElicitationAction::Accept(
        accept,
    )))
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
