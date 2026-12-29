use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::git::{clean_root, path_string, same_path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectEntry {
    pub root: String,
    pub name: String,
    pub added_at: i64,
}

pub fn registry_path() -> PathBuf {
    crate::check::data_dir().join("projects.json")
}

pub fn load_projects() -> Vec<ProjectEntry> {
    std::fs::read_to_string(registry_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<ProjectEntry>>(&t).ok())
        .unwrap_or_default()
}

fn save_projects(list: &[ProjectEntry]) {
    let p = registry_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(p, t);
    }
}

/// 记入注册表并置顶，返回最新列表
pub fn remember_project(root: &Path) -> Vec<ProjectEntry> {
    let root_c = clean_root(root);
    let root_s = path_string(&root_c);
    let name = root_c
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| root_s.clone());
    let mut list = load_projects();
    let now = Utc::now().timestamp();
    if let Some(e) = list.iter_mut().find(|e| same_path(&e.root, &root_s)) {
        e.added_at = now;
        e.name = name;
    } else {
        list.push(ProjectEntry {
            root: root_s,
            name,
            added_at: now,
        });
    }
    list.sort_by_key(|e| std::cmp::Reverse(e.added_at));
    save_projects(&list);
    list
}

pub fn forget_project(root: &str) -> Vec<ProjectEntry> {
    let mut list = load_projects();
    list.retain(|e| !same_path(&e.root, root));
    save_projects(&list);
    list
}
