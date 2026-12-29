use super::types::{
    DEFAULT_ASK_TIMEOUT_SECS, ElicitationAnswer, ElicitationAnswerKind, ElicitationHandler,
    ElicitationPrompt, EventHandler, PermissionMode,
};
use crate::audit::AuditStore;
use crate::elicitation::{
    ElicitationRequest, next_elicitation_id, response_accept, response_cancel, response_decline,
    summarize_message, validate_content,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
/// 处理 `elicitation/create` 请求：解析校验 → 自检/无通道直接 decline → 挂起等待人工回答
/// （超时自动 cancel，绝不自动 accept）→ 校验 content → 记录审计与事件。
///
/// `mark_wait(true/false)` 用于等待期间计入 `pending_asks` 并刷新 `last_activity`。
#[allow(clippy::too_many_arguments)]
pub async fn handle_elicitation_request<F: Fn(bool)>(
    params: &Value,
    session_id: &str,
    agent_id: &str,
    mode: PermissionMode,
    handler: Option<&ElicitationHandler>,
    audit: Option<&Arc<AuditStore>>,
    on_event: Option<&EventHandler>,
    mark_wait: F,
) -> Result<Value, String> {
    let req = ElicitationRequest::parse(params).map_err(|e| format!("提问参数无效：{e}"))?;
    let id = next_elicitation_id();
    let summary = summarize_message(&req.message, 120);

    let early_decline: Option<String> = if !req.is_supported() {
        Some(format!("不支持的提问模式：{}", req.mode))
    } else if mode == PermissionMode::RejectAll {
        Some("自检模式：一律拒绝提问".to_string())
    } else if handler.is_none() {
        Some("当前没有可用的提问交互通道".to_string())
    } else {
        None
    };

    let mut action = "decline";
    let mut reason = early_decline.clone();
    let response: Value;

    if let Some(why) = early_decline {
        response = response_decline();
        reason = Some(why);
    } else {
        let timeout_secs = match mode {
            PermissionMode::Interactive { timeout_secs } => timeout_secs.max(1),
            PermissionMode::RejectAll => DEFAULT_ASK_TIMEOUT_SECS.max(1),
        };
        // pending 事件用于实时面板显示「等待你的回答」，先不写审计，避免与最终记录重复
        if let Some(h) = on_event {
            let pending = json!({
                "id": id,
                "phase": "pending",
                "mode": req.mode,
                "message": summary,
            });
            h(session_id, "elicitation_request", &pending.to_string());
        }
        let prompt = ElicitationPrompt {
            id: id.clone(),
            mode: req.mode.clone(),
            message: req.message.clone(),
            scope: req.scope.clone(),
            form: req.form.clone(),
            url: req.url.clone(),
            timeout_secs,
            raw: req.raw.clone(),
        };
        mark_wait(true);
        let answer = if let Some(handler) = handler {
            match tokio::time::timeout(Duration::from_secs(timeout_secs), handler(prompt)).await {
                Ok(a) => a,
                Err(_) => {
                    ElicitationAnswer::cancel(format!("{timeout_secs} 秒内未回答，已自动取消"))
                }
            }
        } else {
            ElicitationAnswer::decline("当前没有可用的提问交互通道")
        };
        mark_wait(false);

        match answer.action {
            ElicitationAnswerKind::Accept => {
                if let Some(form) = &req.form {
                    let content_val = answer.content.unwrap_or_else(|| json!({}));
                    match validate_content(form, &content_val) {
                        Ok(map) => {
                            response = response_accept(Some(map));
                            action = "accept";
                        }
                        Err(e) => {
                            response = response_decline();
                            action = "decline";
                            reason = Some(format!("回答内容校验失败：{e}"));
                        }
                    }
                } else if req.url.is_some() {
                    // url 模式：打开链接即视为接受；完成与否由 elicitation/complete 通知决定
                    response = response_accept(None);
                    action = "accept";
                } else {
                    response = response_decline();
                    reason = Some("不支持的提问模式".to_string());
                }
            }
            ElicitationAnswerKind::Decline => {
                response = response_decline();
                reason = answer.reason;
            }
            ElicitationAnswerKind::Cancel => {
                response = response_cancel();
                action = "cancel";
                reason = answer.reason;
            }
        }
    }

    // 审计与事件只记录请求摘要与最终 action，绝不记录用户填写的原文值
    let mut payload = json!({
        "id": id,
        "mode": req.mode,
        "message": summary,
        "action": action,
    });
    if let Some(r) = reason.filter(|s| !s.trim().is_empty()) {
        payload["reason"] = json!(r.chars().take(200).collect::<String>());
    }
    let text = payload.to_string();
    if let Some(a) = audit {
        a.record_event(session_id, agent_id, "elicitation_request", &text);
    }
    if let Some(h) = on_event {
        h(session_id, "elicitation_request", &text);
    }
    Ok(response)
}
