//! 项目知识库：`.project-os/knowledge.json`，随 Git 版本化。
//! 存放项目共同的规范（norm）与共识（consensus）；派发任务时作为上下文提供给 Agent。
//! 任务完成时的知识候选保存在任务自身里（由任务页确认或忽略），不在本文件产生候选条目。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeItem {
    pub id: String,
    pub text: String,
    /// norm（规范）| consensus（共识）
    #[serde(default)]
    pub kind: String,
    /// 兼容旧数据：知识库条目均为已生效（confirmed）
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: i64,
    /// 来源，如任务 id 或 "manual"
    #[serde(default)]
    pub source: Option<String>,
}

pub fn normalize_kind(kind: &str) -> String {
    if kind.trim() == "consensus" {
        "consensus".to_string()
    } else {
        "norm".to_string()
    }
}

pub fn knowledge_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("knowledge.json")
}

pub fn load_knowledge(root: &Path) -> Vec<KnowledgeItem> {
    let mut items: Vec<KnowledgeItem> = std::fs::read_to_string(knowledge_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<KnowledgeItem>>(&t).ok())
        .unwrap_or_default();
    for it in &mut items {
        it.kind = normalize_kind(&it.kind);
        it.status = "confirmed".to_string();
    }
    items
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

/// 新建或更新条目（id 为空则新建；知识库条目直接生效）
pub fn upsert_item(root: &Path, item: &KnowledgeItem) -> Result<Vec<KnowledgeItem>, String> {
    let mut items = load_knowledge(root);
    let now = chrono::Utc::now().timestamp();
    let mut it = item.clone();
    it.text = it.text.trim().to_string();
    if it.text.is_empty() {
        return Err("内容不能为空".to_string());
    }
    it.kind = normalize_kind(&it.kind);
    it.status = "confirmed".to_string();
    if it.id.trim().is_empty() {
        it.id = new_item_id();
        it.created_at = now;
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

/// 任务完成时的知识候选：由任务页确认或忽略，确认后写入知识库（规范 / 共识）
pub fn confirm_from_task(root: &Path, source: &str, text: &str, kind: &str) -> Result<Vec<KnowledgeItem>, String> {
    let item = KnowledgeItem {
        id: String::new(),
        text: text.chars().take(200).collect(),
        kind: normalize_kind(kind),
        status: "confirmed".to_string(),
        created_at: 0,
        source: Some(source.to_string()),
    };
    upsert_item(root, &item)
}

/// 生成写入任务书的「项目知识库」段落：共同规范与共识。没有条目时返回 None。
pub fn prompt_section(root: &Path) -> Option<String> {
    let items = load_knowledge(root);
    let collect = |kind: &str| -> Vec<String> {
        items
            .iter()
            .filter(|x| normalize_kind(&x.kind) == kind && !x.text.trim().is_empty())
            .map(|x| format!("- {}", x.text.trim().replace('\n', " ")))
            .collect()
    };
    let norms = collect("norm");
    let cons = collect("consensus");
    if norms.is_empty() && cons.is_empty() {
        return None;
    }
    let mut out = String::from("项目知识库（本项目的共同规范和共识，执行时必须遵守）：\n");
    if !norms.is_empty() {
        out.push_str("【规范】\n");
        out.push_str(&norms.join("\n"));
        out.push('\n');
    }
    if !cons.is_empty() {
        out.push_str("【共识】\n");
        out.push_str(&cons.join("\n"));
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knowledge_kind_defaults_and_confirms() {
        let root = std::env::temp_dir().join(format!("coloop-kb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".project-os")).unwrap();
        // 旧数据没有 kind：默认归为规范并视为已生效
        std::fs::write(
            knowledge_path(&root),
            r#"[{"id":"k-1","text":"旧条目","status":"candidate","created_at":1,"source":"t-1"}]"#,
        )
        .unwrap();
        let list = load_knowledge(&root);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, "norm");
        assert_eq!(list[0].status, "confirmed");

        let list = confirm_from_task(&root, "t-2", "提交前先跑测试", "consensus").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].kind, "consensus");
        assert_eq!(list[0].status, "confirmed");
        let prompt = prompt_section(&root).unwrap();
        assert!(prompt.contains("【规范】"));
        assert!(prompt.contains("【共识】"));
        assert!(prompt.contains("提交前先跑测试"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
