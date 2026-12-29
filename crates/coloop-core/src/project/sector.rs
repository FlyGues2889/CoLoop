use std::path::{Path, PathBuf};

use super::model::{Sector, SectorConfig, default_cfg_version};
use super::scan::{Acc, build_subdirs, slug, walk_acc};

pub fn sector_config_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("sectors.json")
}

pub fn load_sector_config(root: &Path) -> SectorConfig {
    let mut cfg: SectorConfig = std::fs::read_to_string(sector_config_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    cfg.version = default_cfg_version();
    for c in &mut cfg.custom {
        c.id = c.id.trim().to_lowercase();
        c.dirs = c
            .dirs
            .iter()
            .map(|d| d.trim().trim_matches('/').replace('\\', "/"))
            .filter(|d| !d.is_empty())
            .collect();
    }
    cfg.custom
        .retain(|c| !c.id.is_empty() && !c.dirs.is_empty());
    cfg
}

pub fn save_sector_config(root: &Path, cfg: &SectorConfig) -> Result<(), String> {
    let p = sector_config_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化板块配置失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入板块配置失败：{e}"))
}

pub(crate) fn apply_sector_config(
    root: &Path,
    sectors: &mut Vec<Sector>,
    cfg: &SectorConfig,
    budget: &mut u32,
) {
    // 忽略：按 id 或目录匹配
    let ignored = |s: &Sector| -> bool {
        cfg.ignore.iter().any(|g| {
            let g = g.trim().trim_matches('/');
            !g.is_empty()
                && (g.eq_ignore_ascii_case(&s.id)
                    || g.eq_ignore_ascii_case(s.dir.trim_matches('/')))
        })
    };
    sectors.retain(|s| !ignored(s));

    // 覆盖：重命名 / 图标 / 颜色 / 置顶 / 职责卡
    for s in sectors.iter_mut() {
        if let Some(ov) = cfg.overrides.get(&s.id) {
            if let Some(n) = ov.name.as_ref().map(|x| x.trim()).filter(|x| !x.is_empty()) {
                s.name = n.to_string();
            }
            if let Some(v) = &ov.icon {
                s.icon = v.trim().to_string();
            }
            if let Some(v) = &ov.color {
                s.color = v.trim().to_string();
            }
            if let Some(v) = ov.pinned {
                s.pinned = v;
            }
            if let Some(v) = &ov.desc {
                s.desc = v.trim().to_string();
            }
            if let Some(v) = &ov.boundary {
                s.boundary = v.trim().to_string();
            }
            if let Some(v) = &ov.forbidden {
                s.forbidden = v.trim().to_string();
            }
            if s.icon.is_empty() && s.color.is_empty() && !s.pinned && s.name == s.dir {
                // 没有实际覆盖时保持 inferred
            } else if ov.name.is_some()
                || ov.icon.is_some()
                || ov.color.is_some()
                || ov.pinned.is_some()
                || ov.desc.is_some()
                || ov.boundary.is_some()
                || ov.forbidden.is_some()
            {
                s.inferred = false;
            }
        }
    }

    // 跨目录虚拟板块 / 合并：占用列出的目录，移除被覆盖的推断板块
    for c in &cfg.custom {
        let mut covered: Vec<String> = vec![];
        let mut inferred_paths: Vec<String> = vec![];
        let mut acc = Acc::default();
        for d in &c.dirs {
            let abs = root.join(d);
            if !abs.is_dir() {
                continue;
            }
            walk_acc(&abs, &mut acc, budget);
            covered.push(d.clone());
            inferred_paths.push(format!("{d}/**"));
        }
        if covered.is_empty() {
            continue;
        }
        // 已经被其他虚拟板块占用的目录不重复纳入（先声明的优先）
        let already = sectors
            .iter()
            .any(|s| s.custom && s.dirs.iter().any(|d| covered.contains(d)));
        if already {
            continue;
        }
        let inside_any = |s: &Sector| -> bool {
            if s.dir == "." {
                return covered.iter().any(|d| d == ".");
            }
            covered
                .iter()
                .any(|d| s.dir == *d || s.dir.starts_with(&format!("{d}/")))
        };
        sectors.retain(|s| !inside_any(s));
        let main_dir = covered
            .iter()
            .find(|d| root.join(d).is_dir())
            .cloned()
            .unwrap_or_else(|| covered[0].clone());
        let mut children = vec![];
        if covered.len() == 1 {
            let abs = root.join(&main_dir);
            children = build_subdirs(&abs, &main_dir, 3, budget);
        }
        sectors.push(Sector {
            id: if c.id.is_empty() {
                slug(&main_dir)
            } else {
                c.id.clone()
            },
            name: if c.name.trim().is_empty() {
                main_dir.clone()
            } else {
                c.name.trim().to_string()
            },
            dir: main_dir,
            paths: inferred_paths,
            files: acc.files,
            bytes: acc.bytes,
            langs: acc.langs(),
            dirty: Vec::new(),
            tasks: Vec::new(),
            inferred: false,
            dirs: covered,
            desc: c.desc.trim().to_string(),
            boundary: c.boundary.trim().to_string(),
            forbidden: c.forbidden.trim().to_string(),
            icon: c.icon.trim().to_string(),
            color: c.color.trim().to_string(),
            pinned: c.pinned,
            custom: true,
            children,
            ..Default::default()
        });
    }
}
