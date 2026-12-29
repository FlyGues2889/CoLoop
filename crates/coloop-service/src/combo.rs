//! Agent 组合预设：`.project-os/agent-combos.json`（随 Git 版本化，不进运行态忽略清单）。
//!
//! 组合是一组执行配置（Agent / 模型 / 思考强度），不携带任何权限预设字段；
//! 成员集合无序，按规范化成员集合去重。成员可用性由后端真实探测：CLI 是否存在、
//! 模型是否在该 Agent 可用列表、思考强度是否有效。

use coloop_core::agent::AgentId;
use coloop_core::models;
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE_NAME: &str = "agent-combos.json";
const NAME_MIN: usize = 2;
const NAME_MAX: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ComboMember {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub thought_level: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Combo {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub members: Vec<ComboMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct ComboFile {
    #[serde(default)]
    version: u32,
    combos: Vec<Combo>,
}

fn file_path(root: &Path) -> std::path::PathBuf {
    root.join(".project-os").join(FILE_NAME)
}

fn load_file(root: &Path) -> ComboFile {
    std::fs::read_to_string(file_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<ComboFile>(&t).ok())
        .unwrap_or(ComboFile {
            version: 1,
            combos: Vec::new(),
        })
}

fn save_file(root: &Path, file: &ComboFile) -> Result<(), String> {
    let p = file_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(file).map_err(|e| format!("序列化组合失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入组合文件失败：{e}"))
}

fn member_key(m: &ComboMember) -> String {
    let model = m.model.as_deref().unwrap_or("").trim();
    let thought = m.thought_level.as_deref().unwrap_or("").trim();
    format!("{}|{model}|{thought}", m.agent.trim())
}

/// 规范化成员集合：按成员键排序后拼接，与顺序无关。
fn combo_members_key(members: &[ComboMember]) -> String {
    let mut keys: Vec<String> = members.iter().map(member_key).collect();
    keys.sort();
    keys.join(";")
}

fn generate_id() -> String {
    format!("combo-{:08x}", rand::random::<u32>())
}

fn validate(combo: &Combo, existing: &[Combo], self_id: &str) -> Result<(), String> {
    let name = combo.name.trim().chars().collect::<Vec<_>>();
    if name.len() < NAME_MIN || name.len() > NAME_MAX {
        return Err(format!(
            "组合名称需 {NAME_MIN}–{NAME_MAX} 字（当前 {} 字）",
            name.len()
        ));
    }
    if combo.members.is_empty() {
        return Err("组合至少包含一个成员".into());
    }
    for m in &combo.members {
        if m.agent.trim().is_empty() {
            return Err("成员缺少 Agent 配置".into());
        }
        if AgentId::parse(m.agent.trim()).is_none() {
            return Err(format!("未知 Agent：{}", m.agent.trim()));
        }
    }
    let key = combo_members_key(&combo.members);
    for other in existing {
        if other.id == self_id {
            continue;
        }
        if combo_members_key(&other.members) == key {
            return Err(format!("已存在相同成员的组合：{}", other.name.trim()));
        }
    }
    Ok(())
}

/// 探测单个成员的可用性：返回 `(available, reason)`，可用时 reason 为空。
pub fn probe_member(m: &ComboMember) -> (bool, String) {
    let Some(agent) = AgentId::parse(m.agent.trim()) else {
        return (false, format!("当前不可用：未知 Agent {}", m.agent.trim()));
    };
    if !agent.exists() {
        return (false, format!("当前不可用：{} CLI 未安装", agent.display()));
    }
    let model = m.model.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let thought = m
        .thought_level
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let info = models::load_cached_model(agent.clone());

    if let Some(model) = model {
        let Some(info) = info.as_ref() else {
            return (false, "当前不可用：模型尚未探测，请先运行模型探测".into());
        };
        if !info.ok {
            return (false, format!("当前不可用：模型探测失败（{}）", info.note));
        }
        let known = info.options.iter().any(|o| o.value == model);
        if !known {
            return (
                false,
                format!("当前不可用：模型 {model} 不在该 Agent 可用列表"),
            );
        }
    }
    if let Some(thought) = thought {
        let Some(info) = info.as_ref() else {
            return (
                false,
                "当前不可用：思考强度尚未探测，请先运行模型探测".into(),
            );
        };
        let Some(t) = info.thought.as_ref() else {
            return (false, "当前不可用：该 Agent 不支持思考强度".into());
        };
        let known = t.options.iter().any(|o| o.value == thought);
        if !known {
            return (false, format!("当前不可用：思考强度 {thought} 无效"));
        }
    }
    (true, String::new())
}

#[derive(Debug, Clone, Serialize)]
pub struct ComboMemberView {
    pub agent: String,
    pub model: Option<String>,
    pub thought_level: Option<String>,
    pub available: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComboView {
    pub id: String,
    pub name: String,
    pub members: Vec<ComboMemberView>,
}

impl Combo {
    fn view(&self) -> ComboView {
        let members = self
            .members
            .iter()
            .map(|m| {
                let (available, reason) = probe_member(m);
                ComboMemberView {
                    agent: m.agent.clone(),
                    model: m.model.clone(),
                    thought_level: m.thought_level.clone(),
                    available,
                    reason,
                }
            })
            .collect();
        ComboView {
            id: self.id.clone(),
            name: self.name.trim().to_string(),
            members,
        }
    }
}

/// 列出全部组合（成员带可用性探测结果）。
pub fn list(root: &Path) -> Vec<ComboView> {
    load_file(root).combos.iter().map(|c| c.view()).collect()
}

/// 保存（同 id 更新；id 为空时生成）。返回保存后的组合视图。
pub fn save(root: &Path, mut combo: Combo) -> Result<ComboView, String> {
    combo.name = combo.name.trim().to_string();
    for m in &mut combo.members {
        m.agent = m.agent.trim().to_string();
        m.model = m
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        m.thought_level = m
            .thought_level
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    let mut file = load_file(root);
    let self_id = combo.id.trim().to_string();
    validate(&combo, &file.combos, &self_id)?;
    if self_id.is_empty() {
        combo.id = generate_id();
    }
    match file.combos.iter_mut().find(|c| c.id == combo.id) {
        Some(existing) => *existing = combo.clone(),
        None => file.combos.push(combo.clone()),
    }
    save_file(root, &file)?;
    Ok(combo.view())
}

/// 删除组合；返回是否原来存在。
pub fn delete(root: &Path, id: &str) -> Result<bool, String> {
    let mut file = load_file(root);
    let before = file.combos.len();
    file.combos.retain(|c| c.id != id);
    let existed = file.combos.len() != before;
    if existed {
        save_file(root, &file)?;
    }
    Ok(existed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("coloop-combo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn member(agent: &str) -> ComboMember {
        ComboMember {
            agent: agent.into(),
            model: None,
            thought_level: None,
        }
    }

    #[test]
    fn name_length_is_validated() {
        let root = temp_root("name");
        let bad = Combo {
            id: String::new(),
            name: "x".into(),
            members: vec![member("opencode")],
        };
        assert!(save(&root, bad).is_err());
        let good = Combo {
            id: String::new(),
            name: "双模型评审".into(),
            members: vec![member("opencode")],
        };
        let saved = save(&root, good).unwrap();
        assert!(saved.id.starts_with("combo-"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn members_must_be_non_empty() {
        let root = temp_root("empty");
        let bad = Combo {
            id: String::new(),
            name: "空组合".into(),
            members: vec![],
        };
        assert!(save(&root, bad).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_member_set_is_rejected_regardless_of_order() {
        let root = temp_root("dedupe");
        let first = Combo {
            id: String::new(),
            name: "组合甲".into(),
            members: vec![member("opencode"), member("workbuddy")],
        };
        save(&root, first).unwrap();
        // 成员顺序互换：规范化后集合相同，应拒绝
        let dup = Combo {
            id: String::new(),
            name: "组合乙".into(),
            members: vec![member("workbuddy"), member("opencode")],
        };
        let err = save(&root, dup).unwrap_err();
        assert!(err.contains("已存在相同成员的组合"), "{err}");
        // 同 id 更新允许通过
        let existing = load_file(&root).combos[0].clone();
        let upd = Combo {
            name: "组合甲改".into(),
            members: vec![member("opencode"), member("workbuddy")],
            ..existing
        };
        assert!(save(&root, upd).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn same_members_different_model_is_not_duplicate() {
        let root = temp_root("model-diff");
        let first = Combo {
            id: String::new(),
            name: "组合甲".into(),
            members: vec![ComboMember {
                agent: "opencode".into(),
                model: Some("model-a".into()),
                thought_level: None,
            }],
        };
        save(&root, first).unwrap();
        let second = Combo {
            id: String::new(),
            name: "组合乙".into(),
            members: vec![ComboMember {
                agent: "opencode".into(),
                model: Some("model-b".into()),
                thought_level: None,
            }],
        };
        assert!(save(&root, second).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_returns_existed_flag() {
        let root = temp_root("delete");
        let saved = save(
            &root,
            Combo {
                id: String::new(),
                name: "可删组合".into(),
                members: vec![member("opencode")],
            },
        )
        .unwrap();
        assert!(delete(&root, &saved.id).unwrap());
        assert!(!delete(&root, &saved.id).unwrap());
        assert!(list(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_agent_member_is_unavailable() {
        let (available, reason) = probe_member(&member("no-such-agent"));
        assert!(!available);
        assert!(reason.contains("未知 Agent"), "{reason}");
    }
}
