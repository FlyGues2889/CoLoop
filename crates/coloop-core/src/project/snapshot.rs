use chrono::Utc;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::git::owner_of;
use super::model::{MapSnapshot, ProjectInfo, SnapshotSector};

const MAX_SNAPSHOTS: usize = 12;

pub fn snapshots_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("map-snapshots.json")
}

pub fn load_snapshots(root: &Path) -> Vec<MapSnapshot> {
    std::fs::read_to_string(snapshots_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<MapSnapshot>>(&t).ok())
        .unwrap_or_default()
}

fn save_snapshots(root: &Path, list: &[MapSnapshot]) -> Result<(), String> {
    let p = snapshots_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| format!("序列化快照失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入快照失败：{e}"))
}

/// 记录一次快照（板块没有变化时不新增），并回填到 info.snapshots
pub fn record_snapshot(root: &Path, info: &mut ProjectInfo, tasks: &[crate::task::Task]) {
    let mut agents_by_sector: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in tasks {
        if t.agent.trim().is_empty() {
            continue;
        }
        if t.status == "draft"
            && t.branch.is_none()
            && t.session_id.is_none()
            && t.changed_files.is_empty()
        {
            continue;
        }
        let mut ids: Vec<String> = vec![];
        if !t.sectors.is_empty() {
            ids.extend(t.sectors.iter().cloned());
        } else if let Some(s) = &t.sector
            && !s.trim().is_empty()
        {
            ids.push(s.clone());
        }
        for f in &t.changed_files {
            let f = f.replace('\\', "/");
            if let Some(idx) = owner_of(&f, &info.sector_dirs())
                && let Some(s) = info.sectors.get(idx)
                && !ids.contains(&s.id)
            {
                ids.push(s.id.clone());
            }
        }
        if ids.is_empty()
            && matches!(
                t.status.as_str(),
                "running" | "awaiting_approval" | "review" | "failed"
            )
        {
            ids = info.sectors.iter().map(|s| s.id.clone()).collect();
        }
        for sid in ids {
            let e = agents_by_sector.entry(sid).or_default();
            if !e.iter().any(|x| x == &t.agent) {
                e.push(t.agent.clone());
            }
        }
    }
    let snap = MapSnapshot {
        at: Utc::now().timestamp(),
        head: info.head.clone(),
        sectors: info
            .sectors
            .iter()
            .map(|s| SnapshotSector {
                id: s.id.clone(),
                name: s.name.clone(),
                dir: s.dir.clone(),
                files: s.files,
                bytes: s.bytes,
                agents: agents_by_sector.get(&s.id).cloned().unwrap_or_default(),
            })
            .collect(),
    };
    let mut list = load_snapshots(root);
    let same = |a: &MapSnapshot, b: &MapSnapshot| -> bool {
        a.sectors.len() == b.sectors.len()
            && a.sectors.iter().zip(b.sectors.iter()).all(|(x, y)| {
                x.id == y.id
                    && x.name == y.name
                    && x.dir == y.dir
                    && x.files == y.files
                    && x.bytes == y.bytes
                    && x.agents == y.agents
            })
    };
    if list.last().map(|last| same(last, &snap)).unwrap_or(false) {
        info.snapshots = list;
        return;
    }
    list.push(snap);
    if list.len() > MAX_SNAPSHOTS {
        let drop = list.len() - MAX_SNAPSHOTS;
        list.drain(0..drop);
    }
    if save_snapshots(root, &list).is_ok() {
        info.snapshots = list;
    }
}

impl ProjectInfo {
    fn sector_dirs(&self) -> Vec<(String, usize)> {
        let mut dirs: Vec<(String, usize)> = Vec::new();
        for (i, s) in self.sectors.iter().enumerate() {
            for d in s.scope_dirs() {
                dirs.push((d, i));
            }
        }
        dirs.sort_by(|a, b| {
            let ka = if a.0 == "." { 0 } else { a.0.len() + 1 };
            let kb = if b.0 == "." { 0 } else { b.0.len() + 1 };
            kb.cmp(&ka)
        });
        dirs
    }
}
