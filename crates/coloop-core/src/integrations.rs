//! 本机 MCP 与 Skill 的检测与复用：写入知识库指向、复制 Skill、按白名单注入会话。

use agent_client_protocol::v1::schema::{
    EnvVariable, HttpHeader, McpServer, McpServerHttp, McpServerSse, McpServerStdio,
    NewSessionRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = ".project-os/integrations.json";
pub const SKILLS_DIR: &str = ".project-os/skills";

const AGENT_OPENCODE: &str = "OpenCode";
const AGENT_WORKBUDDY: &str = "WorkBuddy";
const AGENT_DSH: &str = "DSH";
const AGENT_DOUBAO: &str = "豆包";
const AGENT_CLAUDE: &str = "Claude Code";
const AGENT_CODEX: &str = "Codex";
const AGENT_GEMINI: &str = "Gemini";

const ID_OPENCODE: &str = "opencode";
const ID_WORKBUDDY: &str = "workbuddy";
const ID_DSH: &str = "dsh";
const ID_DOUBAO: &str = "doubao";
const ID_CLAUDE: &str = "claude";
const ID_CODEX: &str = "codex";
const ID_GEMINI: &str = "gemini";

#[derive(Debug, Clone, Copy)]
struct PlatformDef {
    id: &'static str,
    name: &'static str,
}

const PLATFORM_DEFS: &[PlatformDef] = &[
    PlatformDef { id: ID_OPENCODE, name: AGENT_OPENCODE },
    PlatformDef { id: ID_WORKBUDDY, name: AGENT_WORKBUDDY },
    PlatformDef { id: ID_DSH, name: AGENT_DSH },
    PlatformDef { id: ID_DOUBAO, name: AGENT_DOUBAO },
    PlatformDef { id: ID_CLAUDE, name: AGENT_CLAUDE },
    PlatformDef { id: ID_CODEX, name: AGENT_CODEX },
    PlatformDef { id: ID_GEMINI, name: AGENT_GEMINI },
];

fn platform_name(id: &str) -> &'static str {
    PLATFORM_DEFS
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.name)
        .unwrap_or("未知平台")
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct PlatformSource {
    pub platform_id: String,
    pub platform_name: String,
    /// 该平台上的配置或 Skill 目录位置（不含 env / header 等凭据）
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PlatformInfo {
    pub id: String,
    pub name: String,
    /// 本机是否探测到该 Agent 平台（配置目录、配置文件或 Skill 目录存在）
    pub available: bool,
    /// 探测到的配置位置
    pub paths: Vec<String>,
    pub mcp_count: usize,
    pub skill_count: usize,
    pub warning_count: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedMcp {
    pub name: String,
    pub transport: String,
    /// 提供该 MCP 的平台显示名（与 sources 对应）
    pub platforms: Vec<String>,
    pub sources: Vec<PlatformSource>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedSkill {
    pub name: String,
    /// 提供该 Skill 的平台显示名（与 sources 对应）
    pub platforms: Vec<String>,
    pub sources: Vec<PlatformSource>,
}

/// 知识库「共享 MCP / Skill」数据：全部来自本机探测，前端不做硬编码。
#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedIntegrations {
    pub platforms: Vec<PlatformInfo>,
    pub mcps: Vec<SharedMcp>,
    pub skills: Vec<SharedSkill>,
    pub warnings: Vec<String>,
    pub scanned_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SkillInfo {
    pub name: String,
    pub agents: Vec<String>,
    pub sources: Vec<PlatformSource>,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct McpInfo {
    pub name: String,
    pub transport: String,
    pub agents: Vec<String>,
    pub sources: Vec<PlatformSource>,
    pub from_machine: bool,
    pub from_extra: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MachineScan {
    pub platforms: Vec<PlatformInfo>,
    pub skills: Vec<SkillInfo>,
    pub mcps: Vec<McpInfo>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MaterializeOutcome {
    pub copied: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ProjectIntegrations {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub mcp_enabled: Vec<String>,
    #[serde(default)]
    pub extra_skill_paths: Vec<String>,
    #[serde(default)]
    pub extra_mcp: BTreeMap<String, ExtraMcp>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ExtraMcp {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, rename = "type", alias = "transport")]
    pub transport: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default)]
struct RawMcp {
    transport: String,
    command: Option<String>,
    args: Vec<String>,
    env: Vec<(String, String)>,
    url: Option<String>,
    headers: Vec<(String, String)>,
}

impl RawMcp {
    fn normalized_transport(&self) -> String {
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

fn default_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn default_local_app_data() -> PathBuf {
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
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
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

fn scan_machine(home: &Path, local_app_data: &Path) -> (MachineScan, BTreeMap<String, RawMcp>) {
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
        &[opencode_dir.clone(), opencode_cfg.clone(), opencode_skills.clone()],
    );
    merge_mcp_source(&mut acc, ID_OPENCODE, parse_opencode(&opencode_cfg), &opencode_cfg);
    scan_skill_dir(&mut acc, ID_OPENCODE, &opencode_skills);

    // WorkBuddy
    let workbuddy_dir = home.join(".workbuddy");
    let workbuddy_cfg = workbuddy_dir.join("mcp.json");
    let workbuddy_skills = workbuddy_dir.join("skills");
    register_platform(
        &mut acc,
        ID_WORKBUDDY,
        &[workbuddy_dir.clone(), workbuddy_cfg.clone(), workbuddy_skills.clone()],
    );
    merge_mcp_source(&mut acc, ID_WORKBUDDY, parse_workbuddy(&workbuddy_cfg), &workbuddy_cfg);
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
    register_platform(&mut acc, ID_DOUBAO, &[agent_mode.clone()]);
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
        &[claude_dir.clone(), claude_json.clone(), claude_skills.clone()],
    );
    merge_mcp_source(&mut acc, ID_CLAUDE, parse_claude(&claude_json), &claude_json);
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
            acc.platforms.remove(def.id).unwrap_or_else(|| PlatformInfo {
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

fn parse_opencode(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(servers) = root
        .get("mcp")
        .and_then(|m| m.get("servers"))
        .and_then(|s| s.as_object())
    else {
        return Err("缺少 mcp.servers 对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, true));
    }
    Ok(out)
}

fn parse_workbuddy(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(servers) = root.get("mcpServers").and_then(|s| s.as_object()) else {
        return Err("缺少 mcpServers 对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, false));
    }
    Ok(out)
}

fn raw_from_json(val: &Value, opencode: bool) -> RawMcp {
    let mut raw = RawMcp::default();
    if let Some(ty) = val.get("type").or_else(|| val.get("transport")).and_then(|v| v.as_str()) {
        raw.transport = ty.to_string();
    }
    if let Some(cmd) = val.get("command") {
        if let Some(s) = cmd.as_str() {
            raw.command = Some(s.to_string());
        } else if let Some(arr) = cmd.as_array() {
            let mut items = arr.iter().filter_map(|v| v.as_str().map(str::to_string));
            raw.command = items.next();
            raw.args.extend(items);
        }
    }
    if let Some(args) = val.get("args").and_then(|v| v.as_array()) {
        raw.args
            .extend(args.iter().filter_map(|v| v.as_str().map(str::to_string)));
    }
    if let Some(url) = val
        .get("url")
        .or_else(|| val.get("httpUrl"))
        .or_else(|| val.get("serverUrl"))
        .and_then(|v| v.as_str())
    {
        raw.url = Some(url.to_string());
    }
    let env_key = if opencode { "environment" } else { "env" };
    if let Some(obj) = val.get(env_key).or_else(|| val.get("env")).and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = json_scalar(v) {
                raw.env.push((k.clone(), s));
            }
        }
    }
    if let Some(obj) = val.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = json_scalar(v) {
                raw.headers.push((k.clone(), s));
            }
        }
    }
    raw
}

fn json_scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

// ---------------- Claude / Codex / Gemini 配置解析 ----------------

fn parse_claude(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(servers) = root.get("mcpServers") else {
        return Ok(BTreeMap::new());
    };
    let Some(servers) = servers.as_object() else {
        return Err("mcpServers 不是对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, false));
    }
    Ok(out)
}

fn parse_gemini(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let servers = root
        .get("mcpServers")
        .or_else(|| root.get("mcp").and_then(|m| m.get("servers")));
    let Some(servers) = servers else {
        return Ok(BTreeMap::new());
    };
    let Some(servers) = servers.as_object() else {
        return Err("mcpServers 不是对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, false));
    }
    Ok(out)
}

fn unquote_toml_key(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return s[1..s.len() - 1].to_string();
    }
    s.to_string()
}

fn split_toml_key_path(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in s.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                } else if c == '.' {
                    parts.push(cur.trim().to_string());
                    cur.clear();
                } else {
                    cur.push(c);
                }
            }
        }
    }
    parts.push(cur.trim().to_string());
    parts
        .into_iter()
        .map(|p| unquote_toml_key(&p))
        .filter(|p| !p.is_empty())
        .collect()
}

fn toml_string(val: &str) -> Option<String> {
    let s = val.trim();
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return Some(s[1..s.len() - 1].to_string());
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        }
        return Some(out);
    }
    None
}

fn toml_string_array(val: &str) -> Result<Vec<String>, String> {
    let s = val.trim().trim_end_matches(',').trim();
    let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else {
        return Err(format!("数组格式无效：{s}"));
    };
    let mut out = Vec::new();
    for part in split_flow(inner, ',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        match toml_string(p) {
            Some(v) => out.push(v),
            None => return Err(format!("数组项不是字符串：{p}")),
        }
    }
    Ok(out)
}

fn parse_codex(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let raw_lines: Vec<&str> = text.lines().collect();
    let mut out: BTreeMap<String, RawMcp> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut env_section: Option<String> = None;
    let mut i = 0;
    while i < raw_lines.len() {
        let line = strip_yaml_comment(raw_lines[i]).trim().to_string();
        let line_no = i + 1;
        i += 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line.starts_with("[[") {
                current = None;
                env_section = None;
                continue;
            }
            let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
                return Err(format!("TOML 解析失败：第 {line_no} 行节头未闭合"));
            };
            let parts = split_toml_key_path(inner);
            if parts.first().map(|s| s.as_str()) == Some("mcp_servers") && parts.len() >= 2 {
                let name = parts[1].clone();
                if parts.len() == 2 {
                    out.entry(name.clone()).or_default();
                    current = Some(name);
                    env_section = None;
                } else if parts.get(2).map(|s| s.as_str()) == Some("env") {
                    out.entry(name.clone()).or_default();
                    env_section = Some(name);
                    current = None;
                } else {
                    current = None;
                    env_section = None;
                }
            } else {
                current = None;
                env_section = None;
            }
            continue;
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        let key = unquote_toml_key(line[..eq].trim());
        let mut val = line[eq + 1..].trim().to_string();
        if val.starts_with('[') && !val.ends_with(']') {
            while i < raw_lines.len() {
                let next = strip_yaml_comment(raw_lines[i]).trim().to_string();
                i += 1;
                val.push(' ');
                val.push_str(&next);
                if next.trim_end_matches(',').ends_with(']') {
                    break;
                }
            }
        }
        if let Some(name) = &env_section {
            if let Some(s) = toml_string(&val) {
                out.entry(name.clone()).or_default().env.push((key, s));
            }
        } else if let Some(name) = &current {
            let raw = out.entry(name.clone()).or_default();
            match key.as_str() {
                "command" => {
                    if let Some(s) = toml_string(&val) {
                        raw.command = Some(s);
                    }
                }
                "args" => raw.args = toml_string_array(&val)?,
                "url" => {
                    if let Some(s) = toml_string(&val) {
                        raw.url = Some(s);
                    }
                }
                "transport" | "type" => {
                    if let Some(s) = toml_string(&val) {
                        raw.transport = s;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

// ---------------- DSH YAML patch 解析 ----------------

#[derive(Debug, Clone, PartialEq)]
enum Yaml {
    Null,
    Scalar(String),
    Seq(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl Yaml {
    fn get(&self, key: &str) -> Option<&Yaml> {
        let Yaml::Map(entries) = self else {
            return None;
        };
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Yaml::Scalar(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_seq(&self) -> Option<&[Yaml]> {
        match self {
            Yaml::Seq(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    fn as_map(&self) -> Option<&[(String, Yaml)]> {
        match self {
            Yaml::Map(v) => Some(v.as_slice()),
            _ => None,
        }
    }
}

struct YamlLine {
    indent: usize,
    text: String,
}

fn strip_yaml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if q == '\'' && c == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                        continue;
                    }
                    quote = None;
                } else if q == '"' && c == '"' {
                    if i > 0 && chars[i - 1] == '\\' {
                        // 转义引号，继续
                    } else {
                        quote = None;
                    }
                }
            }
            None => {
                if c == '\'' || c == '"' {
                    quote = Some(c);
                } else if c == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
                    let byte_idx = line
                        .char_indices()
                        .nth(i)
                        .map(|(b, _)| b)
                        .unwrap_or(line.len());
                    return &line[..byte_idx];
                }
            }
        }
        i += 1;
    }
    line
}

fn parse_yaml(text: &str) -> Result<Yaml, String> {
    let mut lines: Vec<YamlLine> = Vec::new();
    for raw in text.lines() {
        let no_comment = strip_yaml_comment(raw).trim_end();
        if no_comment.trim().is_empty() {
            continue;
        }
        let indent = no_comment.len() - no_comment.trim_start_matches(' ').len();
        let t = no_comment.trim().to_string();
        if t == "---" || t == "..." {
            continue;
        }
        lines.push(YamlLine { indent, text: t });
    }
    if lines.is_empty() {
        return Ok(Yaml::Null);
    }
    let indent = lines[0].indent;
    let (val, _) = parse_yaml_block(&lines, 0, indent)?;
    Ok(val)
}

fn parse_yaml_block(lines: &[YamlLine], i: usize, indent: usize) -> Result<(Yaml, usize), String> {
    if i >= lines.len() {
        return Ok((Yaml::Null, i));
    }
    let t = &lines[i].text;
    if t == "-" || t.starts_with("- ") {
        parse_yaml_seq(lines, i, indent)
    } else {
        parse_yaml_map(lines, i, indent)
    }
}

fn split_yaml_key(s: &str) -> Option<(String, String)> {
    let chars: Vec<char> = s.chars().collect();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if q == '\'' && c == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                        continue;
                    }
                    quote = None;
                } else if q == '"' && c == '"' && (i == 0 || chars[i - 1] != '\\') {
                    quote = None;
                }
            }
            None => {
                if c == '\'' || c == '"' {
                    quote = Some(c);
                } else if c == ':' && (i + 1 >= chars.len() || chars[i + 1].is_whitespace()) {
                    let key: String = chars[..i].iter().collect();
                    let val: String = chars[i + 1..].iter().collect();
                    let key = unquote_yaml_scalar(key.trim());
                    if key.is_empty() {
                        return None;
                    }
                    return Some((key, val.trim().to_string()));
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_yaml_map(lines: &[YamlLine], mut i: usize, indent: usize) -> Result<(Yaml, usize), String> {
    let mut map = Vec::new();
    while i < lines.len() && lines[i].indent == indent {
        let text = &lines[i].text;
        if text == "-" || text.starts_with("- ") {
            break;
        }
        let Some((key, rest)) = split_yaml_key(text) else {
            return Err(format!("无法解析第 {} 行：{text}", i + 1));
        };
        i += 1;
        let val = if rest.is_empty() {
            if i < lines.len() && lines[i].indent > indent {
                let child_indent = lines[i].indent;
                let (v, ni) = parse_yaml_block(lines, i, child_indent)?;
                i = ni;
                v
            } else {
                Yaml::Null
            }
        } else {
            parse_yaml_scalar(&rest)?
        };
        map.push((key, val));
    }
    Ok((Yaml::Map(map), i))
}

fn parse_yaml_seq(lines: &[YamlLine], mut i: usize, indent: usize) -> Result<(Yaml, usize), String> {
    let mut seq = Vec::new();
    while i < lines.len()
        && lines[i].indent == indent
        && (lines[i].text == "-" || lines[i].text.starts_with("- "))
    {
        let text = &lines[i].text;
        let rest = text[1..].trim_start();
        if rest.is_empty() {
            i += 1;
            if i < lines.len() && lines[i].indent > indent {
                let child_indent = lines[i].indent;
                let (v, ni) = parse_yaml_block(lines, i, child_indent)?;
                i = ni;
                seq.push(v);
            } else {
                seq.push(Yaml::Null);
            }
            continue;
        }
        if let Some((key, rest_val)) = split_yaml_key(rest) {
            let key_offset = text.len() - text[1..].trim_start().len();
            let key_indent = indent + key_offset;
            let mut map = Vec::new();
            i += 1;
            let val = if rest_val.is_empty() {
                if i < lines.len() && lines[i].indent > key_indent {
                    let child_indent = lines[i].indent;
                    let (v, ni) = parse_yaml_block(lines, i, child_indent)?;
                    i = ni;
                    v
                } else if i < lines.len() && lines[i].indent > indent && lines[i].indent <= key_indent {
                    let n = lines[i].indent;
                    let (v, ni) = parse_yaml_block(lines, i, n)?;
                    i = ni;
                    v
                } else {
                    Yaml::Null
                }
            } else {
                parse_yaml_scalar(&rest_val)?
            };
            map.push((key, val));
            if i < lines.len() && lines[i].indent == key_indent {
                let (more, ni) = parse_yaml_map(lines, i, key_indent)?;
                i = ni;
                if let Yaml::Map(entries) = more {
                    map.extend(entries);
                }
            }
            seq.push(Yaml::Map(map));
        } else {
            seq.push(parse_yaml_scalar(rest)?);
            i += 1;
        }
    }
    Ok((Yaml::Seq(seq), i))
}

fn parse_yaml_scalar(s: &str) -> Result<Yaml, String> {
    let s = s.trim();
    if s.starts_with('[') {
        let inner = s
            .strip_prefix('[')
            .and_then(|x| x.strip_suffix(']'))
            .ok_or_else(|| format!("流程列表未闭合：{s}"))?;
        let mut items = Vec::new();
        for part in split_flow(inner, ',') {
            let part = part.trim();
            if !part.is_empty() {
                items.push(parse_yaml_scalar(part)?);
            }
        }
        return Ok(Yaml::Seq(items));
    }
    if s.starts_with('{') {
        let inner = s
            .strip_prefix('{')
            .and_then(|x| x.strip_suffix('}'))
            .ok_or_else(|| format!("流程映射未闭合：{s}"))?;
        let mut map = Vec::new();
        for part in split_flow(inner, ',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((k, v)) = split_yaml_key(part) else {
                return Err(format!("无法解析流程映射项：{part}"));
            };
            map.push((k, parse_yaml_scalar(&v)?));
        }
        return Ok(Yaml::Map(map));
    }
    Ok(Yaml::Scalar(unquote_yaml_scalar(s)))
}

fn split_flow(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                cur.push(c);
                if q == '\'' && c == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        cur.push('\'');
                        i += 2;
                        continue;
                    }
                    quote = None;
                } else if q == '"' && c == '"' && (i == 0 || chars[i - 1] != '\\') {
                    quote = None;
                }
            }
            None => {
                if c == '\'' || c == '"' {
                    quote = Some(c);
                    cur.push(c);
                } else if c == '[' || c == '{' {
                    depth += 1;
                    cur.push(c);
                } else if c == ']' || c == '}' {
                    depth = depth.saturating_sub(1);
                    cur.push(c);
                } else if c == sep && depth == 0 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.push(c);
                }
            }
        }
        i += 1;
    }
    out.push(cur);
    out
}

fn unquote_yaml_scalar(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'");
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        return out;
    }
    s.to_string()
}

fn collect_dsh_mcp_nodes<'a>(node: &'a Yaml, out: &mut Vec<&'a Yaml>) {
    match node {
        Yaml::Seq(items) => {
            for it in items {
                collect_dsh_mcp_nodes(it, out);
            }
        }
        Yaml::Map(entries) => {
            let is_mcp = entries
                .iter()
                .any(|(k, v)| k == "name" && v.as_str() == Some("@deepseek-ai/dsh-mcp-client"));
            if is_mcp {
                out.push(node);
                return;
            }
            for (_, v) in entries {
                collect_dsh_mcp_nodes(v, out);
            }
        }
        _ => {}
    }
}

fn parse_dsh(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let root = parse_yaml(&text).map_err(|e| format!("YAML 解析失败：{e}"))?;
    let mut nodes = Vec::new();
    collect_dsh_mcp_nodes(&root, &mut nodes);
    let mut out = BTreeMap::new();
    for node in nodes {
        let Some(config) = node.get("config") else {
            continue;
        };
        let id = node.get("id").and_then(|v| v.as_str());
        let Some(name) = config
            .get("serverName")
            .and_then(|v| v.as_str())
            .or(id)
            .filter(|s| !s.trim().is_empty())
        else {
            continue;
        };
        let mut raw = RawMcp::default();
        if let Some(t) = config
            .get("transport")
            .or_else(|| config.get("type"))
            .and_then(|v| v.as_str())
        {
            raw.transport = t.to_string();
        }
        if let Some(c) = config.get("command").and_then(|v| v.as_str()) {
            raw.command = Some(c.to_string());
        }
        if let Some(seq) = config.get("args").and_then(|v| v.as_seq()) {
            raw.args
                .extend(seq.iter().filter_map(|v| v.as_str().map(str::to_string)));
        }
        if let Some(url) = config.get("url").and_then(|v| v.as_str()) {
            raw.url = Some(url.to_string());
        }
        if let Some(entries) = config.get("env").and_then(|v| v.as_map()) {
            for (k, v) in entries {
                if let Some(s) = v.as_str() {
                    raw.env.push((k.clone(), s.to_string()));
                }
            }
        }
        if let Some(entries) = config.get("headers").and_then(|v| v.as_map()) {
            for (k, v) in entries {
                if let Some(s) = v.as_str() {
                    raw.headers.push((k.clone(), s.to_string()));
                }
            }
        }
        out.insert(name.to_string(), raw);
    }
    Ok(out)
}

// ---------------- 知识库段落 ----------------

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
            let mark = if enabled.contains(&m.name) { "（已启用）" } else { "" };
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

fn valid_skill_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.starts_with('.') {
        return false;
    }
    !name.contains(['/', '\\', ':', '\0'])
        && !name.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
}

fn copy_file_if_changed(src: &Path, dst: &Path) -> Result<bool, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if let Ok(existing) = std::fs::read(dst) {
        if existing == bytes {
            return Ok(false);
        }
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建 {} 失败：{e}", parent.display()))?;
    }
    std::fs::write(dst, &bytes).map_err(|e| format!("写入 {} 失败：{e}", dst.display()))?;
    Ok(true)
}

fn copy_dir_checked(
    canon_src: &Path,
    cur_src: &Path,
    cur_dst: &Path,
) -> Result<(), String> {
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
            outcome
                .warnings
                .push(format!("额外 Skill 路径无效：{rel}"));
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
            Err(e) => outcome.warnings.push(format!("复制 Skill {name} 失败：{e}")),
        }
    }
    outcome
}

// ---------------- MCP 注入 ----------------

pub fn session_mcp_servers(root: &Path) -> Vec<McpServer> {
    let config = match load_project_config(root) {
        Ok(Some(c)) => c,
        Ok(None) => return Vec::new(),
        Err(e) => {
            eprintln!("[integrations] 警告：{e}");
            return Vec::new();
        }
    };
    if config.mcp_enabled.is_empty() {
        return Vec::new();
    }
    let (scan, raw_machine) = scan_machine(&default_home(), &default_local_app_data());
    for w in &scan.warnings {
        eprintln!("[integrations] 警告：{w}");
    }
    build_mcp_servers(&config, &raw_machine, &mut |w| eprintln!("[integrations] 警告：{w}"))
}

fn raw_from_extra(extra: &ExtraMcp) -> RawMcp {
    RawMcp {
        transport: extra.transport.clone().unwrap_or_default(),
        command: extra.command.clone(),
        args: extra.args.clone(),
        env: extra.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        url: extra.url.clone(),
        headers: extra
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    }
}

fn raw_to_mcp_server(name: &str, raw: &RawMcp) -> Option<McpServer> {
    let transport = raw.normalized_transport();
    if transport == "http" || transport == "sse" {
        let url = raw.url.clone()?;
        let headers: Vec<HttpHeader> = raw
            .headers
            .iter()
            .map(|(k, v)| HttpHeader::new(k.clone(), v.clone()))
            .collect();
        if transport == "sse" {
            Some(McpServer::Sse(
                McpServerSse::new(name, url).headers(headers),
            ))
        } else {
            Some(McpServer::Http(
                McpServerHttp::new(name, url).headers(headers),
            ))
        }
    } else {
        let command = raw.command.clone()?;
        let env: Vec<EnvVariable> = raw
            .env
            .iter()
            .map(|(k, v)| EnvVariable::new(k.clone(), v.clone()))
            .collect();
        Some(McpServer::Stdio(
            McpServerStdio::new(name, command)
                .args(raw.args.clone())
                .env(env),
        ))
    }
}

fn build_mcp_servers(
    config: &ProjectIntegrations,
    raw_machine: &BTreeMap<String, RawMcp>,
    warn: &mut dyn FnMut(String),
) -> Vec<McpServer> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw_name in &config.mcp_enabled {
        let name = raw_name.trim();
        if name.is_empty() || !seen.insert(name.to_string()) {
            continue;
        }
        let raw = if let Some(extra) = config.extra_mcp.get(name) {
            let mut r = raw_from_extra(extra);
            if let Some(m) = raw_machine.get(name) {
                if r.env.is_empty() {
                    r.env = m.env.clone();
                }
                if r.headers.is_empty() {
                    r.headers = m.headers.clone();
                }
            }
            r
        } else if let Some(m) = raw_machine.get(name) {
            m.clone()
        } else {
            warn(format!("MCP 白名单中的 `{name}` 未在本机配置或 extra_mcp 中找到"));
            continue;
        };
        match raw_to_mcp_server(name, &raw) {
            Some(server) => out.push(server),
            None => warn(format!("MCP `{name}` 缺少可用的 command 或 url")),
        }
    }
    out
}

/// 带 MCP 创建会话失败时退回空列表重试一次；返回 `(结果, 是否发生了回退)`。
pub async fn new_session_with_fallback<F, Fut, T, E>(
    workspace: PathBuf,
    mcp_servers: Vec<McpServer>,
    mut send: F,
) -> Result<(T, bool), E>
where
    F: FnMut(NewSessionRequest) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut first = NewSessionRequest::new(workspace.clone());
    first.mcp_servers = mcp_servers.clone();
    if mcp_servers.is_empty() {
        return send(first).await.map(|r| (r, false));
    }
    match send(first).await {
        Ok(r) => Ok((r, false)),
        Err(_) => {
            let mut retry = NewSessionRequest::new(workspace);
            retry.mcp_servers = Vec::new();
            send(retry).await.map(|r| (r, true))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn temp_root(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "coloop-integ-{name}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    fn machine_fixture() -> (PathBuf, PathBuf) {
        let root = temp_root("machine");
        let home = root.join("home");
        let local = root.join("local");
        write(
            &home.join(".config/opencode/opencode.json"),
            r#"{
              "mcp": { "servers": {
                "desk": { "type": "local", "command": ["python", "-m", "desk", "serve"], "environment": { "API_KEY": "secret-env-value" } },
                "m3e": { "type": "local", "command": ["npx", "-y", "@m3e/mcp"] }
              } }
            }"#,
        );
        write(
            &home.join(".workbuddy/mcp.json"),
            r#"{
              "mcpServers": {
                "m3e": { "command": "node", "args": ["m3e.js"] },
                "chrome-devtools": { "command": "node", "args": ["cdp.js"], "env": { "TOKEN": "secret-token-value" } }
              }
            }"#,
        );
        write(
            &home.join(".dsh/profiles/desktop/cordis.patch.yml"),
            r#"- id: some-other
  name: "@deepseek-ai/other"
  config:
    foo: bar
- insert:
    - id: windows-mcp
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: windows
        transport: stdio
        command: 'C:\python.exe'
        args: [ '-m', 'windows_mcp', 'serve' ]
        env:
          TEMP: 'C:\tmp'
          PYTHONUTF8: '1'
    - id: m3e-mcp
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: m3e
        transport: stdio
        command: 'D:\node.exe'
        args: [ 'C:\m3e.js' ]
"#,
        );
        for (rel, content) in [
            (".config/opencode/skills/apple-design/SKILL.md", "open"),
            (".config/opencode/skills/only-open/SKILL.md", "open-only"),
            (".workbuddy/skills/apple-design/SKILL.md", "wb"),
            (".dsh/skills/apple-design/SKILL.md", "dsh"),
        ] {
            write(&home.join(rel), content);
        }
        write(
            &local.join("doubao_cli/agent_mode/agent-1/workspace/.user_skills/doubao-skill/SKILL.md"),
            "doubao",
        );
        (home, local)
    }

    #[test]
    fn detects_and_merges_machine_configs() {
        let (home, local) = machine_fixture();
        let scan = detect_machine_in(&home, &local);
        assert!(scan.warnings.is_empty(), "warnings: {:?}", scan.warnings);

        let apple = scan.skills.iter().find(|s| s.name == "apple-design").unwrap();
        assert_eq!(apple.agents, vec!["OpenCode", "WorkBuddy", "DSH"]);
        let doubao = scan.skills.iter().find(|s| s.name == "doubao-skill").unwrap();
        assert_eq!(doubao.agents, vec!["豆包"]);
        assert!(scan.skills.iter().any(|s| s.name == "only-open"));

        let m3e = scan.mcps.iter().find(|m| m.name == "m3e").unwrap();
        assert_eq!(m3e.agents, vec!["OpenCode", "WorkBuddy", "DSH"]);
        assert_eq!(m3e.transport, "stdio");
        let desk = scan.mcps.iter().find(|m| m.name == "desk").unwrap();
        assert_eq!(desk.agents, vec!["OpenCode"]);
        let win = scan.mcps.iter().find(|m| m.name == "windows").unwrap();
        assert_eq!(win.agents, vec!["DSH"]);

        // 元信息不携带密钥；渲染出来的段落也不能泄露
        let section = render_section(&scan, None, &[]).unwrap();
        assert!(section.contains("## 本机 MCP 与 Skill"));
        assert!(section.contains("### Skill"));
        assert!(section.contains("apple-design"));
        assert!(section.contains(".project-os/skills/apple-design/"));
        assert!(!section.contains("secret-env-value"));
        assert!(!section.contains("secret-token-value"));
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[test]
    fn malformed_config_warns_and_others_still_parse() {
        let (home, local) = machine_fixture();
        write(&home.join(".config/opencode/opencode.json"), "{ broken json");
        write(&home.join(".workbuddy/mcp.json"), r#"{"mcpServers":"bad"}"#);
        let scan = detect_machine_in(&home, &local);
        assert_eq!(scan.warnings.len(), 2, "warnings: {:?}", scan.warnings);
        let m3e = scan.mcps.iter().find(|m| m.name == "m3e").unwrap();
        assert_eq!(m3e.agents, vec!["DSH"]);
        assert!(scan.mcps.iter().any(|m| m.name == "windows"));
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[test]
    fn renders_extra_mcp_and_enabled_marks() {
        let (home, local) = machine_fixture();
        let scan = detect_machine_in(&home, &local);
        let cfg = ProjectIntegrations {
            version: 1,
            mcp_enabled: vec!["m3e".into(), "custom".into()],
            extra_skill_paths: vec![],
            extra_mcp: BTreeMap::from([(
                "custom".to_string(),
                ExtraMcp {
                    command: Some("npx".into()),
                    args: vec!["-y".into(), "@scope/server".into()],
                    ..Default::default()
                },
            )]),
        };
        let section = render_section(&scan, Some(&cfg), &["apple-design".to_string()]).unwrap();
        assert!(section.contains("`m3e`：stdio；可用 Agent：OpenCode、WorkBuddy、DSH；来源：本机配置（已启用）"));
        assert!(section.contains("`custom`：stdio；可用 Agent：项目配置；来源：项目 extra_mcp（已启用）"));
        assert!(section.contains("`apple-design`") && section.contains("（已复制）"));
        assert!(section.contains("启用 MCP：m3e、custom"));
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[test]
    fn materialize_skills_is_idempotent_and_validates() {
        let root = temp_root("materialize");
        let home = root.join("home");
        let workspace = root.join("workspace");
        let source = root.join("source");
        write(&home.join(".config/opencode/skills/apple-design/SKILL.md"), "v1");
        write(&home.join(".config/opencode/skills/apple-design/sub/note.txt"), "note");
        write(&source.join("extra/helper/SKILL.md"), "helper");
        let scan = detect_machine_in(&home, &root.join("local"));
        let cfg = ProjectIntegrations {
            version: 1,
            mcp_enabled: vec![],
            extra_skill_paths: vec!["extra/helper".into(), "extra/missing".into()],
            extra_mcp: BTreeMap::new(),
        };

        let first = materialize_skills(&scan, Some(&cfg), &source, &workspace);
        assert!(first.copied.contains(&"apple-design".to_string()));
        assert!(first.copied.contains(&"helper".to_string()));
        assert!(first.warnings.iter().any(|w| w.contains("extra/missing")));
        let skill_file = workspace.join(".project-os/skills/apple-design/SKILL.md");
        assert_eq!(std::fs::read_to_string(&skill_file).unwrap(), "v1");
        assert_eq!(
            std::fs::read_to_string(workspace.join(".project-os/skills/apple-design/sub/note.txt")).unwrap(),
            "note"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join(".project-os/skills/helper/SKILL.md")).unwrap(),
            "helper"
        );

        // 二次渲染：内容一致不重写，结果幂等
        let second = materialize_skills(&scan, Some(&cfg), &source, &workspace);
        assert_eq!(second.copied, first.copied);
        assert_eq!(std::fs::read_to_string(&skill_file).unwrap(), "v1");

        // 没有项目配置时不复制 Skill
        let bare = root.join("bare");
        let none = materialize_skills(&scan, None, &source, &bare);
        assert!(none.copied.is_empty());
        assert!(!bare.join(".project-os").exists());

        assert!(!valid_skill_name(".."));
        assert!(!valid_skill_name("a/b"));
        assert!(!valid_skill_name(".hidden"));
        assert!(valid_skill_name("apple-design"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn session_servers_use_whitelist_and_read_env_at_session_time() {
        let (home, local) = machine_fixture();
        let (_scan, raw) = scan_machine(&home, &local);
        let cfg = ProjectIntegrations {
            version: 1,
            mcp_enabled: vec![
                "desk".into(),
                "chrome-devtools".into(),
                "windows".into(),
                "missing".into(),
                "desk".into(),
            ],
            extra_skill_paths: vec![],
            extra_mcp: BTreeMap::from([(
                "custom".to_string(),
                ExtraMcp {
                    command: Some("npx".into()),
                    args: vec!["-y".into(), "srv".into()],
                    env: BTreeMap::from([("X".into(), "1".into())]),
                    ..Default::default()
                },
            )]),
        };
        let mut warnings = Vec::new();
        let mut cfg2 = cfg.clone();
        cfg2.mcp_enabled.push("custom".into());
        let servers = build_mcp_servers(&cfg2, &raw, &mut |w| warnings.push(w));
        assert_eq!(servers.len(), 4);
        assert!(warnings.iter().any(|w| w.contains("missing")));

        match &servers[0] {
            McpServer::Stdio(s) => {
                assert_eq!(s.name, "desk");
                assert_eq!(s.command, PathBuf::from("python"));
                assert_eq!(s.args, vec!["-m", "desk", "serve"]);
                assert!(s.env.iter().any(|e| e.name == "API_KEY" && e.value == "secret-env-value"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match &servers[1] {
            McpServer::Stdio(s) => {
                assert_eq!(s.name, "chrome-devtools");
                assert!(s.env.iter().any(|e| e.name == "TOKEN" && e.value == "secret-token-value"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match &servers[2] {
            McpServer::Stdio(s) => {
                assert_eq!(s.name, "windows");
                assert_eq!(s.args, vec!["-m", "windows_mcp", "serve"]);
                assert!(s.env.iter().any(|e| e.name == "TEMP"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match &servers[3] {
            McpServer::Stdio(s) => {
                assert_eq!(s.name, "custom");
                assert_eq!(s.args, vec!["-y", "srv"]);
                assert!(s.env.iter().any(|e| e.name == "X" && e.value == "1"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        // 白名单为空时不生成
        let empty = ProjectIntegrations::default();
        assert!(build_mcp_servers(&empty, &raw, &mut |_| {}).is_empty());
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[test]
    fn extra_mcp_falls_back_to_machine_env_and_supports_http() {
        let (home, local) = machine_fixture();
        let (_scan, raw) = scan_machine(&home, &local);
        let cfg = ProjectIntegrations {
            version: 1,
            mcp_enabled: vec!["desk".into(), "remote".into()],
            extra_skill_paths: vec![],
            extra_mcp: BTreeMap::from([
                (
                    "desk".to_string(),
                    ExtraMcp {
                        command: Some("custom-desk".into()),
                        args: vec!["x".into()],
                        ..Default::default()
                    },
                ),
                (
                    "remote".to_string(),
                    ExtraMcp {
                        url: Some("https://example.test/mcp".into()),
                        transport: Some("http".into()),
                        headers: BTreeMap::from([("Authorization".into(), "Bearer token".into())]),
                        ..Default::default()
                    },
                ),
            ]),
        };
        let servers = build_mcp_servers(&cfg, &raw, &mut |_| {});
        assert_eq!(servers.len(), 2);
        match &servers[0] {
            McpServer::Stdio(s) => {
                assert_eq!(s.command, PathBuf::from("custom-desk"));
                assert!(s.env.iter().any(|e| e.name == "API_KEY"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        match &servers[1] {
            McpServer::Http(s) => {
                assert_eq!(s.url, "https://example.test/mcp");
                assert!(s.headers.iter().any(|h| h.name == "Authorization"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[tokio::test]
    async fn new_session_retries_without_mcp_once() {
        let calls = Arc::new(Mutex::new(Vec::<usize>::new()));
        let c = calls.clone();
        let servers = vec![McpServer::Stdio(McpServerStdio::new("x", "cmd"))];
        let res: Result<(String, bool), String> =
            new_session_with_fallback(PathBuf::from("/tmp/ws"), servers, |req| {
                let c = c.clone();
                async move {
                    c.lock().unwrap().push(req.mcp_servers.len());
                    if req.mcp_servers.is_empty() {
                        Ok("ok".to_string())
                    } else {
                        Err("mcp failed".to_string())
                    }
                }
            })
            .await;
        assert_eq!(res.unwrap(), ("ok".to_string(), true));
        assert_eq!(*calls.lock().unwrap(), vec![1, 0]);

        // 成功时不重试；空列表只发一次
        let calls2 = Arc::new(Mutex::new(Vec::<usize>::new()));
        let c2 = calls2.clone();
        let res2: Result<(String, bool), String> =
            new_session_with_fallback(PathBuf::from("/tmp/ws"), vec![], move |req| {
                let c = c2.clone();
                async move {
                    c.lock().unwrap().push(req.mcp_servers.len());
                    Ok("ok".to_string())
                }
            })
            .await;
        assert_eq!(res2.unwrap(), ("ok".to_string(), false));
        assert_eq!(*calls2.lock().unwrap(), vec![0]);
    }

    #[test]
    fn parses_yaml_patch_blocks() {
        let root = temp_root("yaml");
        let path = root.join("cordis.patch.yml");
        write(
            &path,
            r#"- id: ui-chat
  name: "@deepseek-ai/dsh-client-ui-chat"
  config:
    transcriptView: standard
- insert:
    - id: a
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: remote
        transport: sse
        url: 'https://example.test/sse'
        headers:
          X-Key: 'v'
"#,
        );
        let parsed = parse_dsh(&path).unwrap();
        assert_eq!(parsed.len(), 1);
        let raw = parsed.get("remote").unwrap();
        assert_eq!(raw.normalized_transport(), "sse");
        assert_eq!(raw.url.as_deref(), Some("https://example.test/sse"));
        assert!(raw.headers.iter().any(|(k, v)| k == "X-Key" && v == "v"));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn add_other_platforms(home: &Path) {
        write(
            &home.join(".claude.json"),
            r#"{"mcpServers":{"claude-mcp":{"command":"node","args":["claude-mcp.js"],"env":{"CLAUDE_SECRET":"secret-claude-value"}}}}"#,
        );
        write(&home.join(".claude/skills/claude-only/SKILL.md"), "claude");
        write(&home.join(".claude/skills/apple-design/SKILL.md"), "claude-apple");
        write(
            &home.join(".codex/config.toml"),
            r#"model = "gpt"
[mcp_servers.codex-mcp]
command = 'node'
args = ["codex-mcp.js", "--flag"]
startup_timeout_sec = 30
[mcp_servers.codex-mcp.env]
CODEX_SECRET = "secret-codex-value"
[mcp_servers.remote]
url = "https://example.test/mcp"
"#,
        );
        write(&home.join(".codex/skills/apple-design/SKILL.md"), "codex");
        write(&home.join(".codex/skills/.system/SKILL.md"), "hidden");
        write(
            &home.join(".gemini/config/mcp_config.json"),
            r#"{"mcpServers":{"gemini-mcp":{"command":"npx","args":["-y","gem"],"env":{"GEMINI_SECRET":"secret-gemini-value"}}}}"#,
        );
        write(&home.join(".gemini/skills/gemini-only/SKILL.md"), "gemini");
    }

    #[test]
    fn shared_lists_detect_all_platforms_with_attribution() {
        let (home, local) = machine_fixture();
        add_other_platforms(&home);
        let shared = detect_shared_in(&home, &local);
        assert!(shared.warnings.is_empty(), "warnings: {:?}", shared.warnings);
        assert!(shared.scanned_at > 0);

        let available: Vec<&str> = shared
            .platforms
            .iter()
            .filter(|p| p.available)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(
            available,
            vec!["opencode", "workbuddy", "dsh", "doubao", "claude", "codex", "gemini"]
        );

        let m3e = shared.mcps.iter().find(|m| m.name == "m3e").unwrap();
        let m3e_platforms: Vec<&str> = m3e.sources.iter().map(|s| s.platform_id.as_str()).collect();
        assert_eq!(m3e_platforms, vec!["opencode", "workbuddy", "dsh"]);
        assert_eq!(m3e.platforms, vec!["OpenCode", "WorkBuddy", "DSH"]);
        assert!(!m3e.sources[0].path.is_empty());

        let codex_mcp = shared.mcps.iter().find(|m| m.name == "codex-mcp").unwrap();
        assert_eq!(codex_mcp.transport, "stdio");
        assert_eq!(codex_mcp.sources[0].platform_id, "codex");
        let remote = shared.mcps.iter().find(|m| m.name == "remote").unwrap();
        assert_eq!(remote.transport, "http");
        assert!(shared
            .mcps
            .iter()
            .any(|m| m.name == "claude-mcp" && m.sources[0].platform_id == "claude"));
        assert!(shared
            .mcps
            .iter()
            .any(|m| m.name == "gemini-mcp" && m.sources[0].platform_id == "gemini"));

        let apple = shared.skills.iter().find(|s| s.name == "apple-design").unwrap();
        let apple_platforms: Vec<&str> = apple.sources.iter().map(|s| s.platform_id.as_str()).collect();
        assert_eq!(
            apple_platforms,
            vec!["opencode", "workbuddy", "dsh", "claude", "codex"]
        );
        assert!(apple.sources.iter().all(|s| !s.path.is_empty()));
        assert!(shared
            .skills
            .iter()
            .any(|s| s.name == "doubao-skill" && s.sources[0].platform_id == "doubao"));
        assert!(shared.skills.iter().any(|s| s.name == "gemini-only"));
        assert!(!shared.skills.iter().any(|s| s.name == ".system"));

        let oc = shared.platforms.iter().find(|p| p.id == "opencode").unwrap();
        assert_eq!(oc.mcp_count, 2);
        assert_eq!(oc.skill_count, 2);
        assert!(!oc.paths.is_empty());

        let json = serde_json::to_string(&shared).unwrap();
        for secret in [
            "secret-env-value",
            "secret-token-value",
            "secret-claude-value",
            "secret-codex-value",
            "secret-gemini-value",
        ] {
            assert!(!json.contains(secret), "共享结果不应包含密钥：{secret}");
        }
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[test]
    fn shared_lists_surface_parse_failures_without_breaking_others() {
        let (home, local) = machine_fixture();
        add_other_platforms(&home);
        write(&home.join(".claude.json"), "{ broken json");
        write(&home.join(".gemini/config/mcp_config.json"), "{ not json");
        let shared = detect_shared_in(&home, &local);
        assert_eq!(shared.warnings.len(), 2, "warnings: {:?}", shared.warnings);
        assert!(shared.warnings.iter().any(|w| w.contains(".claude.json")));
        assert!(shared.warnings.iter().any(|w| w.contains("mcp_config.json")));
        assert!(shared.mcps.iter().any(|m| m.name == "codex-mcp"));
        assert!(shared.mcps.iter().any(|m| m.name == "desk"));
        let claude = shared.platforms.iter().find(|p| p.id == "claude").unwrap();
        assert!(claude.available);
        assert_eq!(claude.warning_count, 1);
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[test]
    fn shared_lists_empty_when_no_platforms() {
        let root = temp_root("shared-empty");
        let shared = detect_shared_in(&root.join("home"), &root.join("local"));
        assert!(shared.platforms.iter().all(|p| !p.available));
        assert!(shared.mcps.is_empty());
        assert!(shared.skills.is_empty());
        assert!(shared.warnings.is_empty());
        let json = serde_json::to_string(&shared).unwrap();
        assert!(json.contains("\"mcps\":[]"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_codex_toml_multiline_and_quoted_names() {
        let root = temp_root("codex");
        let path = root.join("config.toml");
        write(
            &path,
            r#"# comment
[mcp_servers."my.server"]
command = "npx"
args = [
  "-y",
  "@scope/server",
]
[mcp_servers.http_one]
url = 'https://example.test/mcp'
"#,
        );
        let parsed = parse_codex(&path).unwrap();
        assert_eq!(parsed.len(), 2);
        let s = parsed.get("my.server").unwrap();
        assert_eq!(s.command.as_deref(), Some("npx"));
        assert_eq!(s.args, vec!["-y", "@scope/server"]);
        assert_eq!(s.normalized_transport(), "stdio");
        let h = parsed.get("http_one").unwrap();
        assert_eq!(h.url.as_deref(), Some("https://example.test/mcp"));
        assert_eq!(h.normalized_transport(), "http");

        write(&path, "[mcp_servers.bad\ntransport = 1");
        assert!(parse_codex(&path).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}