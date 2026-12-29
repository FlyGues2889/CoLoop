use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::model::{
    ID_CLAUDE, ID_CODEX, ID_DOUBAO, ID_DSH, ID_GEMINI, ID_OPENCODE, ID_WORKBUDDY, MachineScan,
    McpInfo, PLATFORM_DEFS, PlatformInfo, PlatformSource, ProjectIntegrations, SharedIntegrations,
    SharedMcp, SharedSkill, SkillInfo, platform_name,
};
use super::parse::{
    parse_claude, parse_codex, parse_dsh, parse_gemini, parse_opencode, parse_workbuddy,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct RawMcp {
    pub(crate) transport: String,
    pub(crate) command: Option<String>,
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) url: Option<String>,
    pub(crate) headers: Vec<(String, String)>,
}

impl RawMcp {
    pub(crate) fn normalized_transport(&self) -> String {
        let t = self.transport.trim().to_lowercase();
        match t.as_str() {
            "" => {
                if self.command.is_some() || self.url.is_none() {
                    "stdio".to_string()
                } else {
                    "http".to_string()
                }
            }
            "local" | "stdio" => "stdio".to_string(),
            "remote" | "http" => "http".to_string(),
            "sse" => "sse".to_string(),
            _ => t,
        }
    }
}

pub(crate) fn default_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub(crate) fn default_local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_home().join("AppData").join("Local"))
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("integrations.json")
}

pub fn load_project_config(root: &Path) -> Result<Option<ProjectIntegrations>, String> {
    let path = config_path(root);
    if !path.exists() {
        return Ok(None);
    }
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let cfg = serde_json::from_str::<ProjectIntegrations>(&text)
        .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    Ok(Some(cfg))
}

/// 扫描本机所有已知 Agent 平台的 MCP / Skill 配置（只取元信息，不保留 env / header）。
pub fn detect_machine() -> MachineScan {
    let (scan, _raw) = scan_machine(&default_home(), &default_local_app_data());
    for w in &scan.warnings {
        eprintln!("[integrations] 警告：{w}");
    }
    scan
}

pub fn detect_machine_in(home: &Path, local_app_data: &Path) -> MachineScan {
    scan_machine(home, local_app_data).0
}

/// 汇总所有 Agent 平台的共享 MCP / Skill 列表（用于知识库页面展示）。
pub fn detect_shared() -> SharedIntegrations {
    let (scan, _raw) = scan_machine(&default_home(), &default_local_app_data());
    for w in &scan.warnings {
        eprintln!("[integrations] 警告：{w}");
    }
    shared_from_scan(&scan, chrono::Utc::now().timestamp())
}

pub fn detect_shared_in(home: &Path, local_app_data: &Path) -> SharedIntegrations {
    let (scan, _raw) = scan_machine(home, local_app_data);
    shared_from_scan(&scan, chrono::Utc::now().timestamp())
}

pub fn shared_from_scan(scan: &MachineScan, scanned_at: i64) -> SharedIntegrations {
    SharedIntegrations {
        platforms: scan.platforms.clone(),
        mcps: scan
            .mcps
            .iter()
            .map(|m| SharedMcp {
                name: m.name.clone(),
                transport: m.transport.clone(),
                platforms: m.sources.iter().map(|s| s.platform_name.clone()).collect(),
                sources: m.sources.clone(),
            })
            .collect(),
        skills: scan
            .skills
            .iter()
            .map(|s| SharedSkill {
                name: s.name.clone(),
                platforms: s.sources.iter().map(|s| s.platform_name.clone()).collect(),
                sources: s.sources.clone(),
            })
            .collect(),
        warnings: scan.warnings.clone(),
        scanned_at,
    }
}

fn push_agent(agents: &mut Vec<String>, agent: &str) {
    if !agents.iter().any(|a| a == agent) {
        agents.push(agent.to_string());
    }
}

fn push_source(sources: &mut Vec<PlatformSource>, source: &PlatformSource) {
    if !sources.iter().any(|s| s.platform_id == source.platform_id) {
        sources.push(source.clone());
    }
}

struct Accumulator {
    platforms: BTreeMap<String, PlatformInfo>,
    skills: BTreeMap<String, SkillInfo>,
    mcps: BTreeMap<String, McpInfo>,
    raw: BTreeMap<String, RawMcp>,
    warnings: Vec<String>,
}

fn register_platform(acc: &mut Accumulator, platform_id: &str, evidence: &[PathBuf]) {
    let existing: Vec<String> = evidence
        .iter()
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let available = !existing.is_empty();
    acc.platforms
        .entry(platform_id.to_string())
        .and_modify(|info| {
            info.available = info.available || available;
            for path in &existing {
                if !info.paths.contains(path) {
                    info.paths.push(path.clone());
                }
            }
        })
        .or_insert_with(|| PlatformInfo {
            id: platform_id.to_string(),
            name: platform_name(platform_id).to_string(),
            available,
            paths: existing,
            ..Default::default()
        });
}

pub(crate) fn scan_machine(
    home: &Path,
    local_app_data: &Path,
) -> (MachineScan, BTreeMap<String, RawMcp>) {
    let mut acc = Accumulator {
        platforms: BTreeMap::new(),
        skills: BTreeMap::new(),
        mcps: BTreeMap::new(),
        raw: BTreeMap::new(),
        warnings: Vec::new(),
    };

    // OpenCode
    let opencode_dir = home.join(".config").join("opencode");
    let opencode_cfg = opencode_dir.join("opencode.json");
    let opencode_skills = opencode_dir.join("skills");
    register_platform(
        &mut acc,
        ID_OPENCODE,
        &[
            opencode_dir.clone(),
            opencode_cfg.clone(),
            opencode_skills.clone(),
        ],
    );
    merge_mcp_source(
        &mut acc,
        ID_OPENCODE,
        parse_opencode(&opencode_cfg),
        &opencode_cfg,
    );
    scan_skill_dir(&mut acc, ID_OPENCODE, &opencode_skills);

    // WorkBuddy
    let workbuddy_dir = home.join(".workbuddy");
    let workbuddy_cfg = workbuddy_dir.join("mcp.json");
    let workbuddy_skills = workbuddy_dir.join("skills");
    register_platform(
        &mut acc,
        ID_WORKBUDDY,
        &[
            workbuddy_dir.clone(),
            workbuddy_cfg.clone(),
            workbuddy_skills.clone(),
        ],
    );
    merge_mcp_source(
        &mut acc,
        ID_WORKBUDDY,
        parse_workbuddy(&workbuddy_cfg),
        &workbuddy_cfg,
    );
    scan_skill_dir(&mut acc, ID_WORKBUDDY, &workbuddy_skills);

    // DSH
    let dsh_dir = home.join(".dsh");
    let dsh_cfg = dsh_dir
        .join("profiles")
        .join("desktop")
        .join("cordis.patch.yml");
    let dsh_skills = dsh_dir.join("skills");
    register_platform(
        &mut acc,
        ID_DSH,
        &[dsh_dir.clone(), dsh_cfg.clone(), dsh_skills.clone()],
    );
    merge_mcp_source(&mut acc, ID_DSH, parse_dsh(&dsh_cfg), &dsh_cfg);
    scan_skill_dir(&mut acc, ID_DSH, &dsh_skills);

    // 豆包：只扫描用户级 Skill，不列平台内置 Skill
    let agent_mode = local_app_data.join("doubao_cli").join("agent_mode");
    register_platform(&mut acc, ID_DOUBAO, std::slice::from_ref(&agent_mode));
    if let Ok(entries) = std::fs::read_dir(&agent_mode) {
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            scan_skill_dir(
                &mut acc,
                ID_DOUBAO,
                &dir.join("workspace").join(".user_skills"),
            );
        }
    }

    // Claude Code
    let claude_dir = home.join(".claude");
    let claude_json = home.join(".claude.json");
    let claude_skills = claude_dir.join("skills");
    register_platform(
        &mut acc,
        ID_CLAUDE,
        &[
            claude_dir.clone(),
            claude_json.clone(),
            claude_skills.clone(),
        ],
    );
    merge_mcp_source(
        &mut acc,
        ID_CLAUDE,
        parse_claude(&claude_json),
        &claude_json,
    );
    scan_skill_dir(&mut acc, ID_CLAUDE, &claude_skills);

    // Codex
    let codex_dir = home.join(".codex");
    let codex_cfg = codex_dir.join("config.toml");
    let codex_skills = codex_dir.join("skills");
    register_platform(
        &mut acc,
        ID_CODEX,
        &[codex_dir.clone(), codex_cfg.clone(), codex_skills.clone()],
    );
    merge_mcp_source(&mut acc, ID_CODEX, parse_codex(&codex_cfg), &codex_cfg);
    scan_skill_dir(&mut acc, ID_CODEX, &codex_skills);

    // Gemini
    let gemini_dir = home.join(".gemini");
    let gemini_cfg = gemini_dir.join("config").join("mcp_config.json");
    let gemini_settings = gemini_dir.join("settings.json");
    let gemini_skills = gemini_dir.join("skills");
    register_platform(
        &mut acc,
        ID_GEMINI,
        &[
            gemini_dir.clone(),
            gemini_cfg.clone(),
            gemini_settings.clone(),
            gemini_skills.clone(),
        ],
    );
    merge_mcp_source(&mut acc, ID_GEMINI, parse_gemini(&gemini_cfg), &gemini_cfg);
    merge_mcp_source(
        &mut acc,
        ID_GEMINI,
        parse_gemini(&gemini_settings),
        &gemini_settings,
    );
    scan_skill_dir(&mut acc, ID_GEMINI, &gemini_skills);

    let platforms: Vec<PlatformInfo> = PLATFORM_DEFS
        .iter()
        .map(|def| {
            acc.platforms
                .remove(def.id)
                .unwrap_or_else(|| PlatformInfo {
                    id: def.id.to_string(),
                    name: def.name.to_string(),
                    available: false,
                    ..Default::default()
                })
        })
        .collect();

    let scan = MachineScan {
        platforms,
        skills: acc.skills.into_values().collect(),
        mcps: acc.mcps.into_values().collect(),
        warnings: acc.warnings,
    };
    (scan, acc.raw)
}

fn merge_mcp_source(
    acc: &mut Accumulator,
    platform_id: &str,
    parsed: Result<BTreeMap<String, RawMcp>, String>,
    path: &Path,
) {
    let platform = platform_name(platform_id);
    match parsed {
        Ok(map) => {
            let count = map.len();
            if let Some(info) = acc.platforms.get_mut(platform_id) {
                info.mcp_count += count;
            }
            let source = PlatformSource {
                platform_id: platform_id.to_string(),
                platform_name: platform.to_string(),
                path: path.to_string_lossy().to_string(),
            };
            for (name, raw) in map {
                let transport = raw.normalized_transport();
                acc.mcps
                    .entry(name.clone())
                    .and_modify(|m| {
                        push_agent(&mut m.agents, platform);
                        push_source(&mut m.sources, &source);
                        m.from_machine = true;
                    })
                    .or_insert_with(|| McpInfo {
                        name: name.clone(),
                        transport: transport.clone(),
                        agents: vec![platform.to_string()],
                        sources: vec![source.clone()],
                        from_machine: true,
                        from_extra: false,
                    });
                acc.raw.entry(name).or_insert(raw);
            }
        }
        Err(e) => {
            if let Some(info) = acc.platforms.get_mut(platform_id) {
                info.warning_count += 1;
            }
            acc.warnings.push(format!("{}：{e}", path.display()));
        }
    }
}

fn scan_skill_dir(acc: &mut Accumulator, platform_id: &str, dir: &Path) {
    let platform = platform_name(platform_id);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            Some((name, p))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, p) in names {
        if let Some(info) = acc.platforms.get_mut(platform_id) {
            info.skill_count += 1;
        }
        let source = PlatformSource {
            platform_id: platform_id.to_string(),
            platform_name: platform.to_string(),
            path: p.to_string_lossy().to_string(),
        };
        acc.skills
            .entry(name.clone())
            .and_modify(|s| {
                push_agent(&mut s.agents, platform);
                push_source(&mut s.sources, &source);
            })
            .or_insert_with(|| SkillInfo {
                name,
                agents: vec![platform.to_string()],
                sources: vec![source.clone()],
                dir: p,
            });
    }
}
