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
    /// 最近更新时间；创建时与 created_at 相同
    #[serde(default)]
    pub updated_at: i64,
    /// 来源，如任务 id 或 "manual"
    #[serde(default)]
    pub source: Option<String>,
    /// 绑定的板块 id；空 = 全项目通用
    #[serde(default)]
    pub sector_id: Option<String>,
    /// 所属板块大改后标为待复核
    #[serde(default)]
    pub needs_review: bool,
    /// 待复核原因
    #[serde(default)]
    pub review_note: Option<String>,
}

fn clean_id(v: &Option<String>) -> Option<String> {
    v.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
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
        /* 创建时间就是第一次更新时间：旧数据缺任一项时用另一项补齐 */
        if it.created_at == 0 {
            it.created_at = it.updated_at;
        }
        if it.updated_at == 0 {
            it.updated_at = it.created_at;
        }
    }
    items
}

pub fn save_knowledge(root: &Path, items: &[KnowledgeItem]) -> Result<(), String> {
    let p = knowledge_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(items).map_err(|e| format!("序列化知识失败：{e}"))?;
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
    it.sector_id = clean_id(&it.sector_id);
    if !it.needs_review {
        it.review_note = None;
    }
    if it.id.trim().is_empty() {
        it.id = new_item_id();
        it.created_at = now;
        it.updated_at = now;
        items.insert(0, it);
    } else if let Some(slot) = items.iter_mut().find(|x| x.id == it.id) {
        // 内容改过就视为已人工复核
        if slot.text != it.text {
            it.needs_review = false;
            it.review_note = None;
        }
        /* 创建时间只认第一次落库的时间；更新时间每次保存都刷新 */
        it.created_at = if slot.created_at > 0 {
            slot.created_at
        } else if slot.updated_at > 0 {
            slot.updated_at
        } else {
            now
        };
        it.updated_at = now;
        *slot = it;
    } else {
        if it.created_at == 0 {
            it.created_at = now;
        }
        if it.updated_at == 0 {
            it.updated_at = now;
        }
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
pub fn confirm_from_task(
    root: &Path,
    source: &str,
    text: &str,
    kind: &str,
) -> Result<Vec<KnowledgeItem>, String> {
    confirm_from_task_sector(root, source, text, kind, None)
}

/// 同上，并把条目绑定到任务经手的板块
pub fn confirm_from_task_sector(
    root: &Path,
    source: &str,
    text: &str,
    kind: &str,
    sector_id: Option<String>,
) -> Result<Vec<KnowledgeItem>, String> {
    let item = KnowledgeItem {
        id: String::new(),
        text: text.chars().take(200).collect(),
        kind: normalize_kind(kind),
        status: "confirmed".to_string(),
        created_at: 0,
        updated_at: 0,
        source: Some(source.to_string()),
        sector_id,
        needs_review: false,
        review_note: None,
    };
    upsert_item(root, &item)
}

/// 板块大改后，把绑定在这些板块上的旧知识标为待复核
pub fn mark_sector_for_review(
    root: &Path,
    sector_ids: &[String],
    note: &str,
) -> Result<Vec<KnowledgeItem>, String> {
    let mut items = load_knowledge(root);
    let mut changed = false;
    let now = chrono::Utc::now().timestamp();
    for it in &mut items {
        let Some(sid) = it.sector_id.as_deref() else {
            continue;
        };
        if sector_ids.iter().any(|x| x == sid) && !it.needs_review {
            it.needs_review = true;
            it.review_note = Some(note.chars().take(160).collect());
            it.updated_at = now;
            changed = true;
        }
    }
    if changed {
        save_knowledge(root, &items)?;
    }
    Ok(items)
}

/// 任务书里的一句话：知识库正文在文件里，Agent 只需读它
pub fn prompt_instruction() -> String {
    format!(
        "项目知识库：本项目的共同规范和共识写在工作区文件 `{PROMPT_FILE}`，开工前先完整读一遍，执行时必须遵守。"
    )
}

/// 知识库 Markdown 全文（保留条目原有换行）；没有条目也没有工具指向时返回 None。
/// `scope = Some(ids)` 时只注入全项目通用条目 + 这些板块的约定；`names` 为板块 id → 显示名。
pub fn render_markdown_scoped(
    root: &Path,
    scope: Option<&[String]>,
    names: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    let tools = crate::integrations::render_section_for(root, root);
    render_markdown_with_tools(root, scope, names, tools)
}

fn render_markdown_with_tools(
    root: &Path,
    scope: Option<&[String]>,
    names: &std::collections::BTreeMap<String, String>,
    tools: Option<String>,
) -> Option<String> {
    let items = load_knowledge(root);
    let in_scope = |it: &KnowledgeItem| -> bool {
        match (it.sector_id.as_deref(), scope) {
            (Some(_), None) => true,
            (None, _) => true,
            (Some(sid), Some(ids)) => ids.iter().any(|x| x == sid),
        }
    };
    let line = |it: &KnowledgeItem| -> String {
        let mut t = it.text.trim().to_string();
        if it.needs_review {
            t.push_str("\n（待复核）");
        }
        t
    };
    let mut out = String::from("# 项目知识库\n\n本项目的共同规范和共识，执行时必须遵守。\n");
    let mut any = false;
    let mut scoped_ids: Vec<String> = vec![];
    if let Some(ids) = scope {
        for it in &items {
            if let Some(sid) = &it.sector_id
                && ids.iter().any(|x| x == sid)
                && !scoped_ids.contains(sid)
            {
                scoped_ids.push(sid.clone());
            }
        }
    } else {
        for it in &items {
            if let Some(sid) = &it.sector_id
                && !scoped_ids.contains(sid)
            {
                scoped_ids.push(sid.clone());
            }
        }
    }
    let mut body = String::new();
    for (title, kind) in [("规范", "norm"), ("共识", "consensus")] {
        let global: Vec<&KnowledgeItem> = items
            .iter()
            .filter(|x| {
                normalize_kind(&x.kind) == kind
                    && x.sector_id.is_none()
                    && !x.text.trim().is_empty()
            })
            .collect();
        if !global.is_empty() {
            any = true;
            body.push_str(&format!("\n## {title}\n\n"));
            for it in global {
                body.push_str(&line(it));
                body.push_str("\n\n");
            }
        }
        for sid in &scoped_ids {
            let list: Vec<&KnowledgeItem> = items
                .iter()
                .filter(|x| {
                    normalize_kind(&x.kind) == kind
                        && x.sector_id.as_deref() == Some(sid.as_str())
                        && in_scope(x)
                        && !x.text.trim().is_empty()
                })
                .collect();
            if list.is_empty() {
                continue;
            }
            any = true;
            let nm = names.get(sid).cloned().unwrap_or_else(|| sid.clone());
            body.push_str(&format!("\n## {title} · 板块「{nm}」\n\n"));
            for it in list {
                body.push_str(&line(it));
                body.push_str("\n\n");
            }
        }
    }
    if let Some(sec) = tools {
        any = true;
        body.push_str(&sec);
    }
    if !any {
        return None;
    }
    out.push_str(&body);
    Some(out.trim_end().to_string() + "\n")
}

pub fn render_markdown(root: &Path) -> Option<String> {
    render_markdown_scoped(root, None, &std::collections::BTreeMap::new())
}

/// 把知识库写进 Agent 的工作区：正文取自 `source`（主仓库），文件落在 `workspace`。
/// 没有条目也没有工具指向时不写文件，并清掉工作区里的旧文件；返回写入的路径。
pub fn write_prompt_file(source: &Path, workspace: &Path) -> Result<Option<PathBuf>, String> {
    write_prompt_file_for(source, workspace, None, &std::collections::BTreeMap::new())
}

/// 按板块过滤注入：scope = None 注入全部；Some(ids) 只注入通用 + 相关板块的约定
pub fn write_prompt_file_for(
    source: &Path,
    workspace: &Path,
    scope: Option<&[String]>,
    names: &std::collections::BTreeMap<String, String>,
) -> Result<Option<PathBuf>, String> {
    let path = workspace.join(PROMPT_FILE);
    let tools = crate::integrations::render_section_for(source, workspace);
    let Some(md) = render_markdown_with_tools(source, scope, names, tools) else {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    };
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    std::fs::write(&path, md).map_err(|e| format!("写入知识库文件失败：{e}"))?;
    Ok(Some(path))
}

/// 相对路径是否是派发时生成的只读注入文件（知识库 / 协作契约）
pub fn is_prompt_file(rel: &str) -> bool {
    let n = rel.trim().trim_start_matches("./").replace('\\', "/");
    n.eq_ignore_ascii_case(PROMPT_FILE) || crate::contract::is_prompt_file(&n)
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
        let written = write_prompt_file(&root, &ws)
            .unwrap()
            .expect("应写出知识库文件");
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

    #[test]
    fn sector_scoped_injection_and_review_flag() {
        let root = std::env::temp_dir().join(format!("coloop-kb-scope-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        upsert_item(
            &root,
            &KnowledgeItem {
                id: "".into(),
                text: "所有提交前跑测试".into(),
                kind: "norm".into(),
                source: Some("manual".into()),
                ..Default::default()
            },
        )
        .unwrap();
        upsert_item(
            &root,
            &KnowledgeItem {
                id: "".into(),
                text: "组件用 Composition API".into(),
                kind: "norm".into(),
                source: Some("manual".into()),
                sector_id: Some("src-components".into()),
                ..Default::default()
            },
        )
        .unwrap();
        upsert_item(
            &root,
            &KnowledgeItem {
                id: "".into(),
                text: "Rust 侧用 Result 报错".into(),
                kind: "norm".into(),
                source: Some("manual".into()),
                sector_id: Some("src-tauri".into()),
                ..Default::default()
            },
        )
        .unwrap();

        let mut names = std::collections::BTreeMap::new();
        names.insert("src-components".to_string(), "components".to_string());
        let md =
            render_markdown_scoped(&root, Some(&["src-components".to_string()]), &names).unwrap();
        assert!(md.contains("所有提交前跑测试"));
        assert!(md.contains("组件用 Composition API"));
        assert!(
            !md.contains("Rust 侧用 Result 报错"),
            "无关板块约定不应注入：{md}"
        );
        assert!(md.contains("板块「components」"));
        // scope = None 时全部注入
        assert!(
            render_markdown(&root)
                .unwrap()
                .contains("Rust 侧用 Result 报错")
        );

        // 板块大改：只标记绑定该板块的条目待复核；编辑后自动清除
        let list = mark_sector_for_review(&root, &["src-components".to_string()], "大改").unwrap();
        let comp = list
            .iter()
            .find(|x| x.sector_id.as_deref() == Some("src-components"))
            .unwrap();
        assert!(comp.needs_review);
        assert!(
            render_markdown_scoped(&root, Some(&["src-components".to_string()]), &names)
                .unwrap()
                .contains("（待复核）")
        );
        let global = list.iter().find(|x| x.sector_id.is_none()).unwrap();
        assert!(!global.needs_review);
        let mut edited = comp.clone();
        edited.text = "组件统一用 Composition API 与 <script setup>".into();
        let after = upsert_item(&root, &edited).unwrap();
        assert!(!after.iter().find(|x| x.id == comp.id).unwrap().needs_review);

        // 任务确认自动关联板块
        let list2 = confirm_from_task_sector(
            &root,
            "t-9",
            "新约定",
            "consensus",
            Some("src-tauri".into()),
        )
        .unwrap();
        assert_eq!(list2[0].sector_id.as_deref(), Some("src-tauri"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_section_writes_file_without_knowledge_items() {
        let root = std::env::temp_dir().join(format!("coloop-kb-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let tools = Some("\n## 本机 MCP 与 Skill\n\n- `demo`：stdio\n".to_string());
        let md = render_markdown_with_tools(&root, None, &std::collections::BTreeMap::new(), tools)
            .expect("只有工具指向时也应生成正文");
        assert!(md.contains("## 本机 MCP 与 Skill"));
        assert!(md.contains("`demo`"));
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let written = write_prompt_file(&root, &ws);
        // 真实机器上未配置 integrations.json 且可能没有检测到任何工具：两种情况都不应报错
        assert!(written.is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
