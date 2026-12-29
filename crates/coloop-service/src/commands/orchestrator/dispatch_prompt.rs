use super::*;
use crate::*;
use coloop_core::knowledge;
use coloop_core::task::{self, Task};
use std::path::Path;

/// 组装派发 / 续聊 / 重新派发的任务书，同时把每段注入来源登记进 manifest。
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_dispatch_prompt(
    t: &Task,
    id: &str,
    inquiry: bool,
    kb_ready: bool,
    contract_ready: bool,
    root_p: &Path,
    resume_mode: bool,
    resume_note: &Option<Option<String>>,
    origin_status: &str,
    prev_error: Option<&str>,
    note: Option<&str>,
    reuse_fresh: bool,
    redispatch: bool,
    scope_dirs: &[String],
    manifest: &mut crate::manifest::ManifestBuilder,
) -> String {
    let brief_text = t.goal.trim().to_string();
    manifest.add(
        crate::manifest::TYPE_TASK_BRIEF,
        "任务书",
        "goal",
        &brief_text,
    );
    let mut prompt = brief_text.clone();
    if inquiry {
        prompt = format!(
            "这是一次只读的询问任务：只回答问题或给出建议，不要修改任何文件，也不要执行会改动文件的命令。\n\n{prompt}"
        );
    }
    if kb_ready || (inquiry && root_p.join(knowledge::PROMPT_FILE).exists()) {
        let instr = knowledge::prompt_instruction();
        prompt.push_str("\n\n");
        prompt.push_str(&instr);
        manifest.add(
            crate::manifest::TYPE_KNOWLEDGE_HIT,
            "知识库",
            knowledge::PROMPT_FILE,
            &instr,
        );
    }
    if contract_ready || (inquiry && root_p.join(crate::contract::PROMPT_FILE).exists()) {
        let instr = crate::contract::prompt_instruction();
        prompt.push_str("\n\n");
        prompt.push_str(&instr);
        manifest.add(
            crate::manifest::TYPE_CONTRACT_CLAUSE,
            "协作契约",
            crate::contract::PROMPT_FILE,
            &instr,
        );
    }
    if let Some(clause) = t
        .contract_clause
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let line = format!(
            "本任务负责的契约条款：{clause}；其他条款由协作组内的其他任务负责，不要越权实现。"
        );
        prompt.push_str(&format!("\n{line}"));
        manifest.add(
            crate::manifest::TYPE_CONTRACT_CLAUSE,
            "契约条款",
            clause,
            &line,
        );
    }
    if !t.acceptance.is_empty() {
        prompt.push_str("\n\n验收标准：\n");
        for a in &t.acceptance {
            prompt.push_str(&format!("- [ ] {}\n", a.text));
        }
    }
    // 引用的旧任务：把标题/状态/目标/分支/备注/错误喂给 Agent，方便一并解决状态异常
    if !t.refs.is_empty() {
        let all = task::load_tasks(root_p);
        let mut ctx = String::new();
        for rid in &t.refs {
            if let Some(r) = all.iter().find(|x| x.id == *rid) {
                ctx.push_str(&format!(
                    "- [{}] 「{}」 状态：{}\n",
                    r.id,
                    r.title,
                    task::status_label(&r.status)
                ));
                if !r.goal.trim().is_empty() {
                    ctx.push_str(&format!(
                        "  原任务说明：{}\n",
                        r.goal.trim().replace('\n', " ")
                    ));
                }
                if let Some(b) = &r.branch
                    && !b.trim().is_empty()
                {
                    ctx.push_str(&format!("  分支：{}\n", b));
                }
                if let Some(n) = &r.note
                    && !n.trim().is_empty()
                {
                    ctx.push_str(&format!("  备注：{}\n", n.replace('\n', " ")));
                }
                if let Some(e) = &r.last_error
                    && !e.trim().is_empty()
                {
                    ctx.push_str(&format!("  上次错误：{}\n", e.replace('\n', " ")));
                }
                if !r.acceptance.is_empty() {
                    let acc: Vec<String> = r
                        .acceptance
                        .iter()
                        .map(|a| format!("[{}] {}", if a.done { "x" } else { " " }, a.text))
                        .collect();
                    ctx.push_str(&format!("  验收标准：{}\n", acc.join("；")));
                }
            }
        }
        if !ctx.is_empty() {
            let source = t.refs.join(",");
            manifest.add(crate::manifest::TYPE_REF_REPLY, "引用任务", &source, &ctx);
            if inquiry {
                prompt.push_str(&format!("\n关联任务背景（仅供参考）：\n{ctx}"));
            } else {
                prompt.push_str(&format!(
                    "\n关联任务背景（这些旧任务由本任务一并处理，本任务完成后它们会被一并标记为已完成；若存在分支冲突或状态异常请一并修复）：\n{}",
                    ctx
                ));
            }
        }
    }

    let mut prompt = if resume_mode {
        let extra = resume_note
            .clone()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        if !extra.is_empty() {
            extra
        } else if matches!(origin_status, "completed" | "merged") {
            format!(
                "该任务此前已标记为「{}」，请沿用原会话的上下文继续处理。",
                task::status_label(origin_status)
            )
        } else {
            let why = prev_error
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .unwrap_or("上一次执行被中断");
            format!(
                "上一次执行没有正常完成（{why}）。请沿用原会话的上下文继续完成剩余工作，不要重复已经完成的修改。"
            )
        }
    } else {
        prompt
    };
    if !resume_mode && !reuse_fresh {
        let note_txt = note
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_default()
            .to_string();
        if redispatch || !note_txt.is_empty() {
            let prev_reply = t.last_reply.as_deref().unwrap_or("").trim().to_string();
            let block = prev_reply_block(&prev_reply, reuse_fresh);
            if !block.is_empty() {
                manifest.add(
                    crate::manifest::TYPE_PREV_REPLY,
                    "上轮回复",
                    id,
                    &prev_reply,
                );
                prompt.push_str(&block);
            }
            if !note_txt.is_empty() {
                prompt.push_str("\n用户补充说明：\n");
                prompt.push_str(&note_txt);
                prompt.push('\n');
            } else if redispatch {
                prompt.push_str(
                    "\n请根据原任务说明与上一次回复，继续处理未完成、需要修正或需要补充的内容。\n",
                );
            }
        }
    }
    if !inquiry && !scope_dirs.is_empty() {
        // 首次派发与继续会话都带上当前允许范围与申请入口，AI 可随时调用工具申请额外修改范围
        let scope_note = scope_mcp::prompt_note(scope_dirs);
        prompt.push_str("\n\n");
        prompt.push_str(&scope_note);
        manifest.add(
            crate::manifest::TYPE_MCP,
            "修改范围工具",
            &scope_dirs.join(","),
            &scope_note,
        );
    }
    prompt
}
