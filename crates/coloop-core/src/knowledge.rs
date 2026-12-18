//! 项目记忆（知识）：`.project-os/knowledge.json`，随 Git 版本化。
//! 条目有两种状态：candidate（候选，任务完成后自动追加）与 confirmed（人工确认后生效）。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeItem {
    pub id: String,
    pub text: String,
    /// candidate | confirmed
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: i64,
    /// 来源，如任务 id 或 "manual"
    #[serde(default)]
    pub source: Option<String>,
}

pub fn knowledge_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("knowledge.json")
}

pub fn load_knowledge(root: &Path) -> Vec<KnowledgeItem> {
    std::fs::read_to_string(knowledge_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<KnowledgeItem>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_knowledge(root: &Path, items: &[KnowledgeItem]) -> Result<(), String> {
    let p = knowledge_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(items).map_err(|e| format!("序列化知识失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入知识失败：{e}"))
}

pub fn new_item_id() -> String {
    format!(
        "k-{:08x}",
        (chrono::Utc::now().timestamp_millis() as u64) & 0xffff_ffff
    )
}

/// 新建或更新条目（id 为空则新建，默认候选）
pub fn upsert_item(root: &Path, item: &KnowledgeItem) -> Result<Vec<KnowledgeItem>, String> {
    let mut items = load_knowledge(root);
    let now = chrono::Utc::now().timestamp();
    let mut it = item.clone();
    it.text = it.text.trim().to_string();
    if it.text.is_empty() {
        return Err("内容不能为空".to_string());
    }
    if it.id.trim().is_empty() {
        it.id = new_item_id();
        it.created_at = now;
        if it.status.trim().is_empty() {
            it.status = "candidate".to_string();
        }
        items.insert(0, it);
    } else if let Some(slot) = items.iter_mut().find(|x| x.id == it.id) {
        *slot = it;
    } else {
        items.insert(0, it);
    }
    save_knowledge(root, &items)?;
    Ok(items)
}

pub fn delete_item(root: &Path, id: &str) -> Result<Vec<KnowledgeItem>, String> {
    let mut items = load_knowledge(root);
    items.retain(|x| x.id != id);
    save_knowledge(root, &items)?;
    Ok(items)
}

/// 任务完成后自动追加一条候选记忆（去重：同一任务只加一次）
pub fn append_candidate(root: &Path, source: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let mut items = load_knowledge(root);
    if items
        .iter()
        .any(|x| x.source.as_deref() == Some(source) && x.status == "candidate")
    {
        return;
    }
    items.insert(
        0,
        KnowledgeItem {
            id: new_item_id(),
            text: text.chars().take(200).collect(),
            status: "candidate".to_string(),
            created_at: chrono::Utc::now().timestamp(),
            source: Some(source.to_string()),
        },
    );
    let _ = save_knowledge(root, &items);
}
