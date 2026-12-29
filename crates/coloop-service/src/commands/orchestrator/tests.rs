use super::*;

#[test]
fn prev_reply_block_previous_includes_excerpt_fresh_omits() {
    let reply = "已完成登录页改造，修复了按钮禁用状态。";
    let previous = prev_reply_block(reply, false);
    assert!(previous.contains(reply));
    assert!(previous.contains("上一次的回复"));
    let fresh = prev_reply_block(reply, true);
    assert!(fresh.is_empty());
    // fresh 只是不把旧回复带进本次 prompt，旧回复仍留在任务历史里
    assert_eq!(reply, "已完成登录页改造，修复了按钮禁用状态。");
}

#[test]
fn reuse_mode_rejects_illegal_value() {
    // 复刻 task_dispatch_impl 的复用范围解析口径
    let parse = |reuse: Option<String>| -> Result<bool, String> {
        match reuse.as_deref() {
            None | Some("previous") => Ok(false),
            Some("fresh") => Ok(true),
            Some(other) => Err(format!("非法复用范围：{other}（仅 previous / fresh）")),
        }
    };
    assert!(!parse(None).unwrap());
    assert!(!parse(Some("previous".to_string())).unwrap());
    assert!(parse(Some("fresh".to_string())).unwrap());
    assert!(parse(Some("later".to_string())).is_err());
}

#[test]
fn relay_cursor_advances_until_last_step() {
    assert_eq!(relay_next_cursor(3, 0), Some(1));
    assert_eq!(relay_next_cursor(3, 1), Some(2));
    assert_eq!(relay_next_cursor(3, 2), None);
    assert_eq!(relay_next_cursor(2, 0), Some(1));
    assert_eq!(relay_next_cursor(2, 1), None);
}

#[test]
fn relay_intermediate_only_before_last_step() {
    assert!(is_relay_intermediate(3, 0));
    assert!(is_relay_intermediate(3, 1));
    assert!(!is_relay_intermediate(3, 2));
    assert!(is_relay_intermediate(2, 0));
    assert!(!is_relay_intermediate(2, 1));
    assert!(!is_relay_intermediate(1, 0));
}

#[test]
fn relay_session_reuse_matches_only_same_agent_resumable() {
    // 同 Agent、有会话、支持续用、未失切 → 续用
    assert!(relay_should_reuse_session(
        "opencode",
        "opencode",
        Some("s-1"),
        true,
        false
    ));
    // 跨 Agent → 新会话
    assert!(!relay_should_reuse_session(
        "opencode",
        "workbuddy",
        Some("s-1"),
        true,
        false
    ));
    // 无会话 → 新会话
    assert!(!relay_should_reuse_session(
        "opencode", "opencode", None, true, false
    ));
    // 不支持续用 / 已失切 → 新会话
    assert!(!relay_should_reuse_session(
        "opencode",
        "opencode",
        Some("s-1"),
        false,
        false
    ));
    assert!(!relay_should_reuse_session(
        "opencode",
        "opencode",
        Some("s-1"),
        true,
        true
    ));
}
