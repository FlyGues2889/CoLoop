//! 协作契约：`.project-os/contracts.json`（随 Git 版本化，所有 Agent 共读的单一事实源）。
//!
//! 流程：主 Agent 先产出方案与契约 → 人工审批锁定 v1 → 按契约拆任务并派发 →
//! 派发时把锁定契约写成工作区文件 `.project-os/contract.md`，任务书只让 Agent 去读它。
//! 契约正文变更必须升版，绑定旧版本的任务不得继续派发或合并。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const STORE_FILE: &str = ".project-os/contracts.json";
pub const PROMPT_FILE: &str = ".project-os/contract.md";

static STORE_LOCK: Mutex<()> = Mutex::new(());

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 契约条款：明确职责归属与可检断言，供联合验收逐条核验
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Clause {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// 职责归属，如「后端」「前端」
    #[serde(default)]
    pub owner: String,
    /// 可检断言，如「后端只在一个位置加水印，前端不重复加水印」
    #[serde(default)]
    pub assertion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Contract {
    pub id: String,
    pub title: String,
    /// 目标描述与背景
    #[serde(default)]
    pub goal: String,
    /// Markdown 全文：接口定义 / 职责归属 / 幂等约束 / 可检断言
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub clauses: Vec<Clause>,
    /// 锁定版本号，从 1 开始；草稿为 0
    #[serde(default)]
    pub version: u32,
    /// draft | locked
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub approved_at: i64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

pub fn is_locked(c: &Contract) -> bool {
    c.status == "locked" && c.version >= 1
}

pub fn store_path(root: &Path) -> PathBuf {
    root.join(STORE_FILE)
}

pub fn prompt_path(workspace: &Path) -> PathBuf {
    workspace.join(PROMPT_FILE)
}

pub fn new_id() -> String {
    format!(
        "c-{:08x}",
        (chrono::Utc::now().timestamp_millis() as u64) & 0xffff_ffff
    )
}

pub fn load(root: &Path) -> Vec<Contract> {
    let mut items: Vec<Contract> = std::fs::read_to_string(store_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Contract>>(&t).ok())
        .unwrap_or_default();
    /* 创建时间就是第一次更新时间：旧数据缺任一项时用另一项补齐 */
    for c in &mut items {
        if c.created_at == 0 {
            c.created_at = c.updated_at;
        }
        if c.updated_at == 0 {
            c.updated_at = c.created_at;
        }
    }
    items
}

pub fn save(root: &Path, items: &[Contract]) -> Result<(), String> {
    let p = store_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(items).map_err(|e| format!("序列化契约失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入契约失败：{e}"))
}

pub fn get(root: &Path, id: &str) -> Option<Contract> {
    load(root).into_iter().find(|c| c.id == id)
}

/// 新建或更新契约；`id` 为空则新建。已锁定契约的内容变更必须升版，不允许原地改写。
pub fn upsert(root: &Path, item: &Contract) -> Result<Vec<Contract>, String> {
    let _guard = lock_store();
    let mut items = load(root);
    let now = chrono::Utc::now().timestamp();
    let mut c = item.clone();
    c.title = c.title.trim().to_string();
    c.goal = c.goal.trim().to_string();
    c.body = c.body.trim().to_string();
    if c.title.is_empty() {
        return Err("契约名称不能为空".to_string());
    }
    for (i, cl) in c.clauses.iter_mut().enumerate() {
        cl.id = if cl.id.trim().is_empty() {
            format!("C{}", i + 1)
        } else {
            cl.id.trim().to_string()
        };
        cl.title = cl.title.trim().to_string();
        cl.owner = cl.owner.trim().to_string();
        cl.assertion = cl.assertion.trim().to_string();
    }
    c.clauses
        .retain(|cl| !cl.title.is_empty() || !cl.assertion.is_empty());
    if c.id.trim().is_empty() {
        c.id = new_id();
        c.status = "draft".to_string();
        c.version = 0;
        c.approved_at = 0;
        c.created_at = now;
        c.updated_at = now;
        items.insert(0, c);
    } else if let Some(slot) = items.iter_mut().find(|x| x.id == c.id) {
        if is_locked(slot) {
            let changed = slot.title != c.title
                || slot.goal != c.goal
                || slot.body != c.body
                || slot.clauses != c.clauses;
            if changed && c.version <= slot.version {
                return Err(
                    "已锁定契约内容有变更，请编辑后升版保存（版本号需大于当前版本）".to_string(),
                );
            }
            c.status = "locked".to_string();
            if changed {
                c.approved_at = now;
            } else {
                c.approved_at = slot.approved_at;
                c.version = slot.version;
            }
        } else {
            c.status = if c.version >= 1 {
                "locked".to_string()
            } else {
                "draft".to_string()
            };
            if c.status == "locked" {
                c.approved_at = now;
            } else {
                c.approved_at = 0;
                c.version = 0;
            }
        }
        c.created_at = if slot.created_at > 0 {
            slot.created_at
        } else if slot.updated_at > 0 {
            slot.updated_at
        } else {
            now
        };
        c.updated_at = now;
        *slot = c;
    } else {
        return Err(format!("契约不存在：{}", c.id));
    }
    save(root, &items)?;
    Ok(items)
}

/// 人工审批并锁定契约：草稿锁定为 v1；已锁定契约内容有变时升至指定版本（默认当前版本 +1）
pub fn approve(root: &Path, id: &str, next_version: Option<u32>) -> Result<Contract, String> {
    let _guard = lock_store();
    let mut items = load(root);
    let slot = items
        .iter_mut()
        .find(|x| x.id == id)
        .ok_or_else(|| format!("契约不存在：{id}"))?;
    let now = chrono::Utc::now().timestamp();
    slot.version = next_version.unwrap_or(slot.version + 1).max(1);
    slot.status = "locked".to_string();
    slot.approved_at = now;
    slot.updated_at = now;
    let out = slot.clone();
    save(root, &items)?;
    Ok(out)
}

pub fn delete(root: &Path, id: &str) -> Result<Vec<Contract>, String> {
    let _guard = lock_store();
    let mut items = load(root);
    items.retain(|c| c.id != id);
    save(root, &items)?;
    Ok(items)
}

/// 任务书里的一句话：契约正文在文件里，Agent 只需读它
pub fn prompt_instruction() -> String {
    format!(
        "协作契约：本任务所属协作组的接口、职责归属与可检断言写在工作区文件 `{PROMPT_FILE}`，开工前先完整读一遍，执行时必须遵守，不得越权改动契约规定由其他角色负责的部分。"
    )
}

/// 派发给 Agent 阅读的契约正文
pub fn render_prompt(c: &Contract) -> String {
    let mut out = format!(
        "# 协作契约：{}（v{}）\n\n本契约由方案审批锁定，是本次多 Agent 协作的共同约束，执行时必须遵守。\n",
        c.title,
        c.version.max(1)
    );
    if !c.goal.trim().is_empty() {
        out.push_str(&format!("\n## 目标\n\n{}\n", c.goal.trim()));
    }
    if !c.clauses.is_empty() {
        out.push_str("\n## 条款与职责归属\n\n");
        for cl in &c.clauses {
            out.push_str(&format!(
                "- **{} {}**：{} —— 断言：{}\n",
                cl.id,
                cl.title,
                if cl.owner.is_empty() {
                    "未指定归属"
                } else {
                    cl.owner.as_str()
                },
                if cl.assertion.is_empty() {
                    "按契约正文核验"
                } else {
                    cl.assertion.as_str()
                }
            ));
        }
    }
    if !c.body.trim().is_empty() {
        out.push_str(&format!("\n## 方案正文\n\n{}\n", c.body.trim()));
    }
    out
}

/// 把锁定契约写进 Agent 的工作区；不存在或未锁定时不写，并清掉旧文件
pub fn write_prompt_file(
    root: &Path,
    workspace: &Path,
    id: &str,
) -> Result<Option<PathBuf>, String> {
    let path = prompt_path(workspace);
    let Some(c) = get(root, id) else {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    };
    if !is_locked(&c) {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    std::fs::write(&path, render_prompt(&c)).map_err(|e| format!("写入契约文件失败：{e}"))?;
    Ok(Some(path))
}

/// 相对路径是否是派发时生成的契约文件
pub fn is_prompt_file(rel: &str) -> bool {
    rel.trim()
        .trim_start_matches("./")
        .replace('\\', "/")
        .eq_ignore_ascii_case(PROMPT_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("coloop-contract-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn draft_approve_and_version_bump() {
        let root = temp_root("version");
        let draft = Contract {
            title: "水印流程".into(),
            goal: "后端加一次水印，前端直接显示".into(),
            body: "接口：GET /img 返回已带水印图片".into(),
            clauses: vec![Clause {
                id: String::new(),
                title: "水印只加一次".into(),
                owner: "后端".into(),
                assertion: "后端仅一处加水印，前端不做水印处理".into(),
            }],
            ..Default::default()
        };
        upsert(&root, &draft).unwrap();
        let list = load(&root);
        assert_eq!(list.len(), 1);
        let id = list[0].id.clone();
        assert_eq!(list[0].clauses[0].id, "C1");
        assert!(!is_locked(&list[0]));

        let locked = approve(&root, &id, None).unwrap();
        assert_eq!(locked.version, 1);
        assert!(is_locked(&locked));

        // 锁定后同版本改写被拒绝；升版后允许
        let mut edited = locked.clone();
        edited.body.push_str("\n前端仅显示");
        assert!(upsert(&root, &edited).is_err());
        edited.version = 2;
        let list = upsert(&root, &edited).unwrap();
        assert_eq!(list[0].version, 2);
        assert!(is_locked(&list[0]));

        // 只改标题 / 目标也必须升版；未改动的保存不会空升版本
        let mut title_only = list[0].clone();
        title_only.title = "水印流程（修订）".into();
        assert!(upsert(&root, &title_only).is_err());
        title_only.version = 3;
        let list = upsert(&root, &title_only).unwrap();
        assert_eq!(list[0].version, 3);
        assert_eq!(list[0].title, "水印流程（修订）");

        let mut unchanged = list[0].clone();
        unchanged.version = 4;
        let list = upsert(&root, &unchanged).unwrap();
        assert_eq!(list[0].version, 3);

        let ws = temp_root("ws");
        let written = write_prompt_file(&root, &ws, &id)
            .unwrap()
            .expect("应写出契约文件");
        let md = std::fs::read_to_string(written).unwrap();
        assert!(md.contains("v3"));
        assert!(md.contains("C1 水印只加一次"));
        assert!(is_prompt_file(".project-os/contract.md"));
        assert!(!is_prompt_file(".project-os/contracts.json"));
        assert!(delete(&root, &id).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&root);
    }
}
