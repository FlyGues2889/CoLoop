use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::model::{MachineScan, MaterializeOutcome, McpInfo, ProjectIntegrations, SKILLS_DIR};
use super::scan::{default_home, default_local_app_data, load_project_config, scan_machine};

pub fn render_section(
    scan: &MachineScan,
    config: Option<&ProjectIntegrations>,
    copied: &[String],
) -> Option<String> {
    let mut mcps: BTreeMap<String, McpInfo> = scan
        .mcps
        .iter()
        .map(|m| (m.name.clone(), m.clone()))
        .collect();
    if let Some(cfg) = config {
        for (name, extra) in &cfg.extra_mcp {
            let transport = extra
                .transport
                .clone()
                .unwrap_or_else(|| {
                    if extra.command.is_none() && extra.url.is_some() {
                        "http".to_string()
                    } else {
                        "stdio".to_string()
                    }
                })
                .to_lowercase();
            let transport = match transport.as_str() {
                "local" => "stdio".to_string(),
                "remote" => "http".to_string(),
                other => other.to_string(),
            };
            mcps.entry(name.clone())
                .and_modify(|m| {
                    m.from_extra = true;
                    m.transport = transport.clone();
                })
                .or_insert_with(|| McpInfo {
                    name: name.clone(),
                    transport,
                    agents: Vec::new(),
                    sources: Vec::new(),
                    from_machine: false,
                    from_extra: true,
                });
        }
    }
    if scan.skills.is_empty() && mcps.is_empty() {
        return None;
    }
    let enabled: BTreeSet<String> = config
        .map(|c| c.mcp_enabled.iter().map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    let copied_set: BTreeSet<&str> = copied.iter().map(|s| s.as_str()).collect();

    let mut out = String::from("\n## 本机 MCP 与 Skill\n\n");
    out.push_str("以下是本机各 Agent 已配置的 Skill 与 MCP，同名项已合并。\n\n");
    out.push_str("### Skill\n\n");
    if scan.skills.is_empty() {
        out.push_str("- 未检测到可复用的 Skill。\n\n");
    } else {
        for s in &scan.skills {
            let agents = if s.agents.is_empty() {
                "项目配置".to_string()
            } else {
                s.agents.join("、")
            };
            let status = if copied_set.contains(s.name.as_str()) {
                "已复制"
            } else {
                "未复制"
            };
            out.push_str(&format!(
                "- `{}`：可用 Agent：{}；路径 `{}/{}/`（{}）\n",
                s.name, agents, SKILLS_DIR, s.name, status
            ));
        }
        out.push('\n');
    }
    out.push_str("### MCP\n\n");
    if mcps.is_empty() {
        out.push_str("- 未检测到 MCP 配置。\n");
    } else {
        for m in mcps.values() {
            let agents = if m.agents.is_empty() {
                "项目配置".to_string()
            } else {
                m.agents.join("、")
            };
            let source = match (m.from_machine, m.from_extra) {
                (true, true) => "本机配置、项目 extra_mcp",
                (true, false) => "本机配置",
                (false, true) => "项目 extra_mcp",
                (false, false) => "未知",
            };
            let mark = if enabled.contains(&m.name) {
                "（已启用）"
            } else {
                ""
            };
            out.push_str(&format!(
                "- `{}`：{}；可用 Agent：{}；来源：{}{}\n",
                m.name, m.transport, agents, source, mark
            ));
        }
    }
    out.push('\n');
    match config {
        None => {
            out.push_str("> 未配置 `.project-os/integrations.json`：仅列出指向，不复制 Skill、不注入 MCP。\n");
        }
        Some(cfg) => {
            let names: Vec<&str> = cfg
                .mcp_enabled
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if names.is_empty() {
                out.push_str("> 已配置 `.project-os/integrations.json`：Skill 已复制到工作区，未启用任何 MCP。\n");
            } else {
                out.push_str(&format!(
                    "> 已配置 `.project-os/integrations.json`：Skill 已复制到工作区，启用 MCP：{}。\n",
                    names.join("、")
                ));
            }
        }
    }
    Some(out)
}

pub fn render_section_for(source: &Path, workspace: &Path) -> Option<String> {
    let (scan, _raw) = scan_machine(&default_home(), &default_local_app_data());
    for w in &scan.warnings {
        eprintln!("[integrations] 警告：{w}");
    }
    let config = match load_project_config(source) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[integrations] 警告：{e}");
            None
        }
    };
    let copied = if config.is_some() {
        let materialized = materialize_skills(&scan, config.as_ref(), source, workspace);
        for w in &materialized.warnings {
            eprintln!("[integrations] 警告：{w}");
        }
        materialized.copied
    } else {
        Vec::new()
    };
    render_section(&scan, config.as_ref(), &copied)
}

// ---------------- Skill 复制 ----------------

pub(crate) fn valid_skill_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.starts_with('.') {
        return false;
    }
    !name.contains(['/', '\\', ':', '\0'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
}

fn copy_file_if_changed(src: &Path, dst: &Path) -> Result<bool, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if let Ok(existing) = std::fs::read(dst)
        && existing == bytes
    {
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建 {} 失败：{e}", parent.display()))?;
    }
    std::fs::write(dst, &bytes).map_err(|e| format!("写入 {} 失败：{e}", dst.display()))?;
    Ok(true)
}

fn copy_dir_checked(canon_src: &Path, cur_src: &Path, cur_dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(cur_dst)
        .map_err(|e| format!("创建 {} 失败：{e}", cur_dst.display()))?;
    let entries = std::fs::read_dir(cur_src)
        .map_err(|e| format!("读取目录 {} 失败：{e}", cur_src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let name = entry.file_name();
        let to = cur_dst.join(&name);
        let meta = std::fs::symlink_metadata(&from)
            .map_err(|e| format!("读取 {} 元信息失败：{e}", from.display()))?;
        if meta.file_type().is_symlink() {
            let canon = std::fs::canonicalize(&from)
                .map_err(|e| format!("解析符号链接 {} 失败：{e}", from.display()))?;
            if !canon.starts_with(canon_src) {
                return Err(format!("符号链接逃逸：{}", from.display()));
            }
            let target_meta = std::fs::metadata(&canon)
                .map_err(|e| format!("读取 {} 元信息失败：{e}", canon.display()))?;
            if target_meta.is_dir() {
                return Err(format!("不支持符号链接目录：{}", from.display()));
            }
            if target_meta.is_file() {
                copy_file_if_changed(&canon, &to)?;
            }
        } else if meta.is_dir() {
            copy_dir_checked(canon_src, &from, &to)?;
        } else if meta.is_file() {
            copy_file_if_changed(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_skill(src: &Path, dst: &Path) -> Result<(), String> {
    let canon_src = std::fs::canonicalize(src)
        .map_err(|e| format!("源目录不可访问（{}）：{e}", src.display()))?;
    let meta = std::fs::metadata(&canon_src).map_err(|e| format!("读取源目录失败：{e}"))?;
    if !meta.is_dir() {
        return Err(format!("源路径不是目录：{}", src.display()));
    }
    if dst.exists() {
        let canon_dst = std::fs::canonicalize(dst)
            .map_err(|e| format!("目标目录不可访问（{}）：{e}", dst.display()))?;
        if canon_dst.starts_with(&canon_src) || canon_src.starts_with(&canon_dst) {
            return Err(format!("源目录与目标目录重叠：{}", dst.display()));
        }
    }
    copy_dir_checked(&canon_src, &canon_src, dst)
}

pub fn materialize_skills(
    scan: &MachineScan,
    config: Option<&ProjectIntegrations>,
    source_root: &Path,
    workspace: &Path,
) -> MaterializeOutcome {
    let mut outcome = MaterializeOutcome::default();
    let Some(cfg) = config else {
        return outcome;
    };
    let mut candidates: BTreeMap<String, PathBuf> = BTreeMap::new();
    for s in &scan.skills {
        candidates.insert(s.name.clone(), s.dir.clone());
    }
    for rel in &cfg.extra_skill_paths {
        let p = if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            source_root.join(rel)
        };
        let Some(name) = p.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            outcome.warnings.push(format!("额外 Skill 路径无效：{rel}"));
            continue;
        };
        if !valid_skill_name(&name) {
            outcome
                .warnings
                .push(format!("额外 Skill 名称不合法：{name}"));
            continue;
        }
        if !p.is_dir() {
            outcome
                .warnings
                .push(format!("额外 Skill 目录不存在：{}", p.display()));
            continue;
        }
        candidates.entry(name).or_insert(p);
    }
    for (name, src) in candidates {
        if !valid_skill_name(&name) {
            outcome
                .warnings
                .push(format!("Skill 名称不合法，已跳过：{name}"));
            continue;
        }
        let dst = workspace.join(SKILLS_DIR).join(&name);
        match copy_skill(&src, &dst) {
            Ok(()) => outcome.copied.push(name),
            Err(e) => outcome
                .warnings
                .push(format!("复制 Skill {name} 失败：{e}")),
        }
    }
    outcome
}

// ---------------- MCP 注入 ----------------
