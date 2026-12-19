//! 项目知识库：`.project-os/knowledge.json`，随 Git 版本化。
//! 存放项目共同的规范（norm）与共识（consensus）；派发任务时写成工作区里的
//! `.project-os/knowledge.md`，任务书只让 Agent 去读这个文件。
//! 任务完成时的知识候选保存在任务自身里（由任务页确认或忽略），不在本文件产生候选条目。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 派发时写给 Agent 阅读的知识库文件（相对工作区）
pub const PROMPT_FILE: &str = ".project-os/knowledge.md";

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

/// 任务书里的一句话：知识库正文在文件里，Agent 只需读它
pub fn prompt_instruction() -> String {
    format!(
        "项目知识库：本项目的共同规范和共识写在工作区文件 `{PROMPT_FILE}`，开工前先完整读一遍，执行时必须遵守。"
    )
}

/// 知识库 Markdown 全文（保留条目原有换行）；没有条目时返回 None
pub fn render_markdown(root: &Path) -> Option<String> {
    let items = load_knowledge(root);
    let collect = |kind: &str| -> Vec<String> {
        items
            .iter()
            .filter(|x| normalize_kind(&x.kind) == kind && !x.text.trim().is_empty())
            .map(|x| x.text.trim().to_string())
            .collect()
    };
    let norms = collect("norm");
    let cons = collect("consensus");
    if norms.is_empty() && cons.is_empty() {
        return None;
    }
    let mut out = String::from("# 项目知识库\n\n本项目的共同规范和共识，执行时必须遵守。\n");
    for (title, list) in [("规范", &norms), ("共识", &cons)] {
        if list.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {title}\n\n"));
        for text in list {
            out.push_str(text);
            out.push_str("\n\n");
        }
    }
    Some(out.trim_end().to_string() + "\n")
}

/// 把知识库写进 Agent 的工作区：正文取自 `source`（主仓库），文件落在 `workspace`。
/// 没有条目时不写文件，并清掉工作区里的旧文件；返回写入的路径。
pub fn write_prompt_file(source: &Path, workspace: &Path) -> Result<Option<PathBuf>, String> {
    let path = workspace.join(PROMPT_FILE);
    let Some(md) = render_markdown(source) else {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    };
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    std::fs::write(&path, md).map_err(|e| format!("写入知识库文件失败：{e}"))?;
    Ok(Some(path))
}

/// 相对路径是否是派发时生成的知识库文件
pub fn is_prompt_file(rel: &str) -> bool {
    rel.trim()
        .trim_start_matches("./")
        .replace('\\', "/")
        .eq_ignore_ascii_case(PROMPT_FILE)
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

        // 派发时写进 Agent 工作区，任务书只留一句「去读这个文件」
        let ws = std::env::temp_dir().join(format!("coloop-kb-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        let written = write_prompt_file(&root, &ws).unwrap().expect("应写出知识库文件");
        assert_eq!(written, ws.join(PROMPT_FILE));
        let md = std::fs::read_to_string(&written).unwrap();
        assert!(md.contains("## 规范"));
        assert!(md.contains("## 共识"));
        assert!(md.contains("提交前先跑测试"));
        assert!(prompt_instruction().contains(PROMPT_FILE));
        assert!(is_prompt_file(".project-os/knowledge.md"));
        assert!(!is_prompt_file(".project-os/knowledge.json"));
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&root);
    }
}
