//! 协作契约联合验收：按每条契约的可检断言逐条核对同组任务分支的 diff。
//!
//! 结果按契约 id 存在 `.project-os/contract-verify.json`（运行态，不进版本库），
//! 记录验收时各任务分支的 HEAD；合并前若最近一次联合验收未通过或结果已过期，阻断合并。

use coloop_core::task::Task;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static STORE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ClauseVerdict {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub assertion: String,
    pub passed: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct VerifyResult {
    pub contract_id: String,
    pub version: u32,
    pub passed: bool,
    pub ran_at: i64,
    pub task_ids: Vec<String>,
    /// 验收时各任务分支的 HEAD（分支名 -> commit hash）
    pub heads: HashMap<String, String>,
    pub clauses: Vec<ClauseVerdict>,
    pub note: String,
}

pub fn store_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("contract-verify.json")
}

pub fn load_all(root: &Path) -> HashMap<String, VerifyResult> {
    std::fs::read_to_string(store_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, VerifyResult>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_result(root: &Path, res: &VerifyResult) -> Result<(), String> {
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_all(root);
    all.insert(res.contract_id.clone(), res.clone());
    let p = store_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(&all).map_err(|e| format!("序列化联合验收结果失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入联合验收结果失败：{e}"))
}

/// 契约内容变更或升版后清掉旧版本的验收结果，避免继续沿用过期结论
pub fn remove_result(root: &Path, contract_id: &str) {
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_all(root);
    if all.remove(contract_id).is_none() {
        return;
    }
    let p = store_path(root);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(text) = serde_json::to_string_pretty(&all) {
        let _ = std::fs::write(&p, text);
    }
}

/// 合并前检查：任务绑定契约时，若最近一次联合验收未通过、版本不匹配或分支已变更，阻断合并
pub fn block_reason(root: &Path, t: &Task) -> Option<String> {
    let cid = t
        .contract_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let all = load_all(root);
    let res = all.get(cid)?;
    if let Some(c) = coloop_core::contract::get(root, cid)
        && res.version != c.version
    {
        return Some(format!(
            "契约已升级到 v{}，当前联合验收结果基于 v{}，请重新运行契约联合验收",
            c.version, res.version
        ));
    }
    let branch = t.branch.as_deref().unwrap_or("");
    if !branch.is_empty() {
        let expected = res.heads.get(branch).map(|s| s.as_str()).unwrap_or("");
        let actual = coloop_core::gitops::rev_parse(root, branch).unwrap_or_default();
        if expected.is_empty() || expected != actual {
            return Some("任务分支在联合验收后有新提交，请重新运行契约联合验收".to_string());
        }
    }
    if !res.passed {
        let failed: Vec<String> = res
            .clauses
            .iter()
            .filter(|c| !c.passed)
            .map(|c| {
                if c.id.is_empty() {
                    c.title.clone()
                } else {
                    format!("{} {}", c.id, c.title)
                }
            })
            .collect();
        let why = if failed.is_empty() {
            res.note.clone()
        } else {
            failed.join("、")
        };
        let why = if why.is_empty() {
            "存在违约条款".to_string()
        } else {
            why
        };
        return Some(format!("契约联合验收未通过（{why}），请修复后重新验收"));
    }
    None
}

/// 从 AI 回复里提取逐条断言的 JSON 结果
pub fn parse_verdicts(raw: &str, len: usize) -> Option<Vec<(bool, String)>> {
    let s = raw.trim();
    let start = s.find('[')?;
    let end = s.rfind(']')?;
    if end <= start {
        return None;
    }
    let arr: serde_json::Value = serde_json::from_str(&s[start..=end]).ok()?;
    let items = arr.as_array()?;
    if items.len() < len {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    for item in items.iter().take(len) {
        let passed = item.get("passed")?.as_bool()?;
        let reason = item
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        out.push((passed, reason));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_verdicts_and_store_roundtrip() {
        let raw = r#"```json
[{"id":"C1","passed":true,"reason":"后端一处加水印"},{"id":"C2","passed":false,"reason":"前端重复加水印"}]
```"#;
        let v = parse_verdicts(raw, 2).expect("应解析出 2 条断言");
        assert_eq!(v.len(), 2);
        assert!(v[0].0);
        assert!(!v[1].0);
        assert!(v[1].1.contains("重复加水印"));
        assert!(parse_verdicts("不是 JSON", 2).is_none());

        let root = std::env::temp_dir().join(format!("coloop-verify-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let res = VerifyResult {
            contract_id: "c-1".into(),
            version: 1,
            passed: false,
            clauses: vec![ClauseVerdict {
                id: "C1".into(),
                title: "水印只加一次".into(),
                passed: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        save_result(&root, &res).unwrap();
        assert!(!load_all(&root).get("c-1").unwrap().passed);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn version_mismatch_and_remove_result() {
        let root =
            std::env::temp_dir().join(format!("coloop-verify-version-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let contract = coloop_core::contract::Contract {
            title: "版本校验".into(),
            ..Default::default()
        };
        coloop_core::contract::upsert(&root, &contract).unwrap();
        let id = coloop_core::contract::load(&root)[0].id.clone();
        coloop_core::contract::approve(&root, &id, Some(1)).unwrap();
        save_result(
            &root,
            &VerifyResult {
                contract_id: id.clone(),
                version: 1,
                passed: true,
                ..Default::default()
            },
        )
        .unwrap();
        let task = Task {
            contract_id: Some(id.clone()),
            ..Default::default()
        };
        assert!(block_reason(&root, &task).is_none());

        coloop_core::contract::approve(&root, &id, Some(2)).unwrap();
        let reason = block_reason(&root, &task).expect("旧版本验收结果应阻断合并");
        assert!(reason.contains("契约已升级到 v2"));

        remove_result(&root, &id);
        assert!(block_reason(&root, &task).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
