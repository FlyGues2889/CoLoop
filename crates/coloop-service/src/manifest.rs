//! 任务上下文清单（dispatch manifest）：与派发 prompt 同函数产出，记录每段注入内容的
//! 类型 / 标签 / 来源 / 字符数 / 摘要，落 journal `dispatch_context` 事件供详情页回溯。

use coloop_core::journal;
use serde::Serialize;
use std::path::Path;

/// 条目类型：任务书 / 契约条款 / 知识命中 / 记忆命中 / 引用任务回复 / 上轮回复 / MCP / Skill。
pub const TYPE_TASK_BRIEF: &str = "task_brief";
pub const TYPE_CONTRACT_CLAUSE: &str = "contract_clause";
pub const TYPE_KNOWLEDGE_HIT: &str = "knowledge_hit";
pub const TYPE_MEMORY_HIT: &str = "memory_hit";
pub const TYPE_REF_REPLY: &str = "ref_reply";
pub const TYPE_PREV_REPLY: &str = "prev_reply";
pub const TYPE_MCP: &str = "mcp";
pub const TYPE_SKILL: &str = "skill";

fn summary_of(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max {
        flat
    } else {
        format!("{}…", chars[..max].iter().collect::<String>())
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestItem {
    pub r#type: String,
    pub label: String,
    pub source: String,
    pub chars: usize,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub task_id: String,
    pub ts: i64,
    pub mode: String,
    pub items: Vec<ManifestItem>,
    pub total_chars: usize,
}

#[derive(Debug, Clone)]
pub struct ManifestBuilder {
    mode: String,
    items: Vec<ManifestItem>,
}

impl ManifestBuilder {
    pub fn new(mode: &str) -> Self {
        Self {
            mode: mode.to_string(),
            items: Vec::new(),
        }
    }

    pub fn set_mode(&mut self, mode: &str) {
        self.mode = mode.to_string();
    }

    pub fn add(&mut self, r#type: &str, label: &str, source: &str, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let chars = text.chars().count();
        self.items.push(ManifestItem {
            r#type: r#type.to_string(),
            label: label.to_string(),
            source: source.to_string(),
            chars,
            summary: summary_of(text, 80),
        });
    }

    pub fn build(self, task_id: &str) -> Manifest {
        let total_chars = self.items.iter().map(|i| i.chars).sum();
        Manifest {
            task_id: task_id.to_string(),
            ts: chrono::Utc::now().timestamp(),
            mode: self.mode,
            items: self.items,
            total_chars,
        }
    }
}

/// 读取任务最近一条 `dispatch_context` 清单；没有则返回 `None`。
pub fn last_manifest(root: &Path, task_id: &str) -> Option<serde_json::Value> {
    let events = journal::list_events(root, Some(task_id), None).unwrap_or_default();
    events
        .into_iter()
        .rev()
        .find(|e| e.kind == journal::EV_DISPATCH_CONTEXT)
        .map(|e| e.payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coloop_core::journal::NewEvent;

    #[test]
    fn builder_counts_chars_and_summary() {
        let mut b = ManifestBuilder::new("dispatch");
        b.add(TYPE_TASK_BRIEF, "任务书", "goal", "把登录页修好");
        b.add(TYPE_MCP, "修改范围工具", "scopes", "src/login");
        let m = b.build("t-1");
        assert_eq!(m.items.len(), 2);
        assert_eq!(
            m.total_chars,
            m.items.iter().map(|i| i.chars).sum::<usize>()
        );
        assert!(m.items[0].summary.contains("登录页"));
    }

    #[test]
    fn last_manifest_reads_latest_event() {
        let root = std::env::temp_dir().join(format!("coloop-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        journal::append(
            &root,
            &NewEvent {
                task_id: "t-1".into(),
                kind: journal::EV_DISPATCH_CONTEXT.into(),
                payload: serde_json::json!({"taskId": "t-1", "items": [{"type": "task_brief"}]}),
                outbox: vec![],
            },
        )
        .unwrap();
        let m = last_manifest(&root, "t-1").unwrap();
        assert_eq!(m["items"][0]["type"], "task_brief");
        assert!(last_manifest(&root, "t-nope").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
