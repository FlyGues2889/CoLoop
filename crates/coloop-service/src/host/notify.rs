use super::state::{Host, NoticeKind, NoticeOp};
use crate::taskmeta;
use chrono::Utc;
use coloop_core::task::Task;
use std::path::Path;
// ---------- 事件 / 通知辅助 ----------

/// 通知前端任务数据发生变化，用于即时刷新列表（前端做短防抖合并）
pub fn emit_task_changed(host: &Host, root: &Path, reason: &str, task_id: Option<&str>) {
    host.emit(
        "task-changed",
        serde_json::json!({
            "root": root.to_string_lossy(),
            "reason": reason,
            "taskId": task_id,
            "ts": Utc::now().timestamp_millis(),
        }),
    );
}

/// 发系统通知（失败静默，不阻断主流程）
pub fn taskbar_notify(host: &Host, kind: NoticeKind, tag: Option<&str>, title: &str, body: &str) {
    host.notify(NoticeOp::Toast, kind, tag, title, body);
}

/// 状态 → 系统通知文案。
/// 只通知「后台需要用户回来处理」的状态（待审批 / 待审查 / 执行失败）；
/// 草稿、开始执行、已合并、已完成、已终止都由用户当场操作触发，界面已有即时反馈，不再重复发系统通知。
fn status_notice(status: &str, title: &str, last_error: Option<&str>) -> Option<(String, String)> {
    let (label, body) = match status {
        "awaiting_approval" => ("待审批", format!("「{title}」的板块建议已生成，等待你审批")),
        "review" => ("待审查", format!("「{title}」执行结束，等待审查")),
        "failed" => (
            "执行失败",
            match last_error.map(str::trim).filter(|s| !s.is_empty()) {
                Some(err) => format!("「{title}」{err}"),
                None => format!("「{title}」未知原因，请到任务详情查看"),
            },
        ),
        _ => return None,
    };
    Some((format!("CoLoop · {label}"), body))
}

fn settlement_label(state: &str) -> &'static str {
    match state {
        "partial" => "部分完成：有步骤失败",
        "interrupted" => "被中断：有未完成步骤",
        "uncertain" => "结果不明：外部操作可能已生效，需人工确认",
        _ => "已完成收尾",
    }
}

/// 发系统通知（失败静默，不阻断主流程）；正文带结算状态。
pub fn notify_status(host: &Host, root: &Path, t: &Task) {
    let display = taskmeta::display_title_with(t, &taskmeta::get(root, &t.id));
    let settlement = crate::settlement::derive(root, t);
    let settlement_body = settlement.as_ref().and_then(|s| {
        if s.state == "complete" {
            None
        } else {
            Some(settlement_label(&s.state).to_string())
        }
    });
    let base = status_notice(&t.status, &display, t.last_error.as_deref());
    let Some((title, mut body)) = base else {
        return;
    };
    if let Some(st) = settlement_body {
        // 取消只停调度、不撤销已发生动作；结果不明的步骤需人工确认后再决定是否重试
        body = format!("{body}（{st}）");
    }
    let kind = match t.status.as_str() {
        "awaiting_approval" => NoticeKind::Confirm,
        "failed" => NoticeKind::Failed,
        _ => NoticeKind::Done,
    };
    let short: String = body.chars().take(180).collect();
    taskbar_notify(host, kind, Some(&t.id), &title, &short);
}

/// 被引用并随本任务一并完成的任务：发系统通知
pub fn notify_cascaded(host: &Host, root: &Path, tasks: &[Task]) {
    let meta = taskmeta::load_all(root);
    for t in tasks {
        let m = meta.get(&t.id).cloned().unwrap_or_default();
        let body = format!(
            "「{}」已随关联任务完成",
            taskmeta::display_title_with(t, &m)
        );
        let short: String = body.chars().take(180).collect();
        taskbar_notify(
            host,
            NoticeKind::Done,
            Some(&t.id),
            "CoLoop · 关联任务完成",
            &short,
        );
    }
}
