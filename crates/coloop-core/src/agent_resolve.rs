use super::*;

/* ---------------- 运行时路径发现（上下文可注入，便于单测） ---------------- */

/// 发现上下文：环境变量与目录路径显式注入；生产环境由 [`ResolveCtx::real`] 从真实环境读取。
#[derive(Default, Clone)]
pub(crate) struct ResolveCtx {
    pub(crate) vars: BTreeMap<String, String>,
    pub(crate) local: Option<PathBuf>,
    pub(crate) roaming: Option<PathBuf>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) path: Option<Vec<PathBuf>>,
    /// 运行时枚举到的本地盘符根目录（Windows 下动态探测，非 Windows 为空）
    pub(crate) drive_roots: Vec<PathBuf>,
    /// 卸载注册表解析到的 `(display_name_lowercase, install_location)` 项（可注入用于单测）
    pub(crate) install_roots: Vec<(String, PathBuf)>,
    /// 是否允许惰性读取真实 Windows 卸载注册表（仅 `ResolveCtx::real()` 为 true）
    pub(crate) allow_registry: bool,
}

impl ResolveCtx {
    pub(crate) fn real() -> Self {
        let vars: BTreeMap<String, String> = std::env::vars().collect();
        let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect());
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        Self {
            vars,
            local: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            roaming: std::env::var_os("APPDATA").map(PathBuf::from),
            home,
            path,
            drive_roots: detect_drive_roots(),
            install_roots: Vec::new(),
            allow_registry: true,
        }
    }

    pub(crate) fn var(&self, key: &str) -> Option<String> {
        self.vars
            .get(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    pub(crate) fn install_roots_matching(&self, keywords: &[&str]) -> Vec<PathBuf> {
        let source = if !self.install_roots.is_empty() {
            self.install_roots.as_slice()
        } else if self.allow_registry {
            cached_uninstall_roots()
        } else {
            &[]
        };
        let mut out = Vec::new();
        for (name, dir) in source {
            if keywords.iter().any(|k| name.contains(k)) && !out.contains(dir) {
                out.push(dir.clone());
            }
        }
        out
    }
}

#[cfg(windows)]
fn detect_drive_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for letter in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", letter as char));
        if root.is_dir() {
            out.push(root);
        }
    }
    out
}

#[cfg(not(windows))]
fn detect_drive_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
fn cached_uninstall_roots() -> &'static [(String, PathBuf)] {
    static CACHE: std::sync::OnceLock<Vec<(String, PathBuf)>> = std::sync::OnceLock::new();
    CACHE.get_or_init(query_uninstall_roots).as_slice()
}

#[cfg(not(windows))]
fn cached_uninstall_roots() -> &'static [(String, PathBuf)] {
    &[]
}

#[cfg(windows)]
fn query_uninstall_roots() -> Vec<(String, PathBuf)> {
    const KEYS: &[&str] = &[
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    let mut out = Vec::new();
    for key in KEYS {
        let Ok(output) = crate::project::hidden_command("reg")
            .args(["query", key, "/s", "/v", "DisplayName"])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut matched_keys: Vec<(String, String)> = Vec::new();
        let mut cur_key: Option<String> = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("HKEY_") {
                cur_key = Some(trimmed.to_string());
                continue;
            }
            if let Some(sub) = &cur_key
                && let Some(val) = parse_reg_sz_value(trimmed, "DisplayName")
            {
                let lower = val.to_ascii_lowercase();
                if lower.contains("deepseek")
                    || lower.contains("dsh")
                    || lower.contains("opencode")
                    || lower.contains("workbuddy")
                    || lower.contains("codebuddy")
                    || lower.contains("doubao")
                    || lower.contains("antigravity")
                    || lower.contains("cursor")
                {
                    matched_keys.push((lower, sub.clone()));
                }
            }
        }
        for (display_lower, subkey) in matched_keys {
            if let Some(dir) = query_reg_install_dir(&subkey) {
                out.push((display_lower, dir));
            }
        }
    }
    out
}

#[cfg(windows)]
fn query_reg_install_dir(subkey: &str) -> Option<PathBuf> {
    if let Ok(output) = crate::project::hidden_command("reg")
        .args(["query", subkey, "/v", "InstallLocation"])
        .output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if let Some(val) = parse_reg_sz_value(line.trim(), "InstallLocation") {
                let p = PathBuf::from(val.trim().trim_matches('"'));
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }
    if let Ok(output) = crate::project::hidden_command("reg")
        .args(["query", subkey, "/v", "DisplayIcon"])
        .output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            if let Some(val) = parse_reg_sz_value(line.trim(), "DisplayIcon") {
                let cleaned = val.split(',').next().unwrap_or("").trim().trim_matches('"');
                if !cleaned.is_empty()
                    && let Some(parent) = Path::new(cleaned).parent()
                    && parent.is_dir()
                {
                    return Some(parent.to_path_buf());
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn parse_reg_sz_value(line: &str, name: &str) -> Option<String> {
    let rest = line.strip_prefix(name)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let idx = rest.find("REG_SZ").or_else(|| rest.find("REG_EXPAND_SZ"))?;
    let after = &rest[idx..];
    let val = after
        .strip_prefix("REG_EXPAND_SZ")
        .or_else(|| after.strip_prefix("REG_SZ"))?
        .trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

pub(crate) fn pnpm_global_bin_dirs(ctx: &ResolveCtx) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(home) = ctx.var("PNPM_HOME") {
        let p = PathBuf::from(home);
        out.push(p.join("bin"));
        out.push(p);
    }
    if let Some(local) = &ctx.local {
        let p = local.join("pnpm");
        out.push(p.join("bin"));
        out.push(p);
    }
    if let Some(home) = &ctx.home {
        let p = home.join(".local/share/pnpm");
        out.push(p.join("bin"));
        out.push(p);
    }
    out
}

pub(crate) fn find_in_dirs(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub(crate) fn discover_bin_ctx(id: &AgentId, ctx: &ResolveCtx) -> Option<PathBuf> {
    match id {
        AgentId::OpenCode => {
            let fixed = [ctx.local.clone(), ctx.roaming.clone(), ctx.home.clone()];
            let desktop_rels = [
                "Programs/ai.opencode.desktop/resources/opencode-cli.exe",
                "Programs/opencode/opencode.exe",
            ];
            let legacy_rels = [
                "npm/opencode.cmd",
                "npm/opencode.exe",
                ".local/bin/opencode",
                ".local/bin/opencode.exe",
            ];
            first_existing(&fixed, &desktop_rels)
                .or_else(|| {
                    find_in_dirs(
                        &pnpm_global_bin_dirs(ctx),
                        &["opencode.cmd", "opencode.exe", "opencode"],
                    )
                })
                .or_else(|| first_existing(&fixed, &legacy_rels))
                .or_else(|| {
                    find_in_path_ctx(
                        ctx,
                        &[
                            "opencode-cli.exe",
                            "opencode.exe",
                            "opencode.cmd",
                            "opencode",
                        ],
                    )
                })
        }
        AgentId::WorkBuddy => find_in_dirs(
            &pnpm_global_bin_dirs(ctx),
            &["codebuddy-acp-server.cmd", "codebuddy-acp-server.exe"],
        )
        .or_else(|| {
            find_in_path_ctx(
                ctx,
                &["codebuddy-acp-server.cmd", "codebuddy-acp-server.exe"],
            )
        })
        .or_else(|| discover_workbuddy_node(ctx))
        .or_else(|| find_in_path_ctx(ctx, &["node.exe", "node"])),
        AgentId::Dsh => {
            let dirs = [ctx.local.clone(), ctx.home.clone()];
            let rels = [
                "Programs/DSH/resources/runtime/cli/bin/dsh.cmd",
                "Programs/DSH/resources/runtime/cli/bin/dsh.exe",
                ".dsh/bin/dsh",
                ".dsh/bin/dsh.cmd",
            ];
            let reg_rels = [
                "resources/runtime/cli/bin/dsh.cmd",
                "resources/runtime/cli/bin/dsh.exe",
            ];
            let drive_rels = [
                "DSH/resources/runtime/cli/bin/dsh.cmd",
                "DSH/resources/runtime/cli/bin/dsh.exe",
                "Program Files/DSH/resources/runtime/cli/bin/dsh.cmd",
                "Program Files/DSH/resources/runtime/cli/bin/dsh.exe",
                "dsh/resources/runtime/cli/bin/dsh.cmd",
                "dsh/resources/runtime/cli/bin/dsh.exe",
            ];
            first_existing(&dirs, &rels)
                .or_else(|| {
                    find_in_roots_rels(
                        &ctx.install_roots_matching(&["deepseek harness", "dsh"]),
                        &reg_rels,
                    )
                })
                .or_else(|| find_in_roots_rels(&ctx.drive_roots, &drive_rels))
                .or_else(|| find_in_path_ctx(ctx, &["dsh.exe", "dsh.cmd", "dsh"]))
        }
        AgentId::Doubao => {
            let dirs = [ctx.roaming.clone(), ctx.home.clone()];
            let legacy_rels = [
                "npm/doubao.cmd",
                "npm/doubao.exe",
                "npm/node_modules/.bin/doubao.cmd",
                ".local/bin/doubao",
                ".local/bin/doubao.cmd",
            ];
            let drive_rels = [
                "doubao-cli/node_modules/.bin/doubao.cmd",
                "doubao-cli/node_modules/.bin/doubao.exe",
                "doubao-cli/node_modules/.bin/doubao",
                "doubao-cli/doubao.cmd",
                "doubao-cli/doubao.exe",
            ];
            find_in_dirs(
                &pnpm_global_bin_dirs(ctx),
                &["doubao.cmd", "doubao.exe", "doubao"],
            )
            .or_else(|| first_existing(&dirs, &legacy_rels))
            .or_else(|| find_in_roots_rels(&ctx.drive_roots, &drive_rels))
            .or_else(|| find_in_path_ctx(ctx, &["doubao.exe", "doubao.cmd", "doubao"]))
        }
        AgentId::Generic(id) => {
            let spec = builtin_spec(id)?;
            // 避免把通用包管理器（pnpm / npx）当作该 Agent 本身已安装
            let direct_launchers: &[&str] = match id.as_str() {
                "claude-agent" => &[
                    "claude-agent-acp.cmd",
                    "claude-agent-acp.exe",
                    "claude-agent-acp",
                ],
                "codex" => &["codex-acp.cmd", "codex-acp.exe", "codex-acp"],
                "minimax-code" => &["minimax-code.cmd", "minimax.cmd", "minimax-code", "minimax"],
                _ => spec.launchers,
            };
            find_in_path_ctx(ctx, direct_launchers)
                .or_else(|| find_in_dirs(&pnpm_global_bin_dirs(ctx), direct_launchers))
                .or_else(|| match id.as_str() {
                    "antigravity" => {
                        let dirs = [ctx.local.clone(), ctx.home.clone()];
                        let rels = [
                            "agy/bin/agy.exe",
                            "agy/bin/agy.cmd",
                            ".local/bin/agy",
                            ".local/bin/agy.exe",
                        ];
                        let drive_rels = ["agy/bin/agy.exe", "agy/bin/agy.cmd"];
                        first_existing(&dirs, &rels)
                            .or_else(|| find_in_roots_rels(&ctx.drive_roots, &drive_rels))
                    }
                    "cursor" => {
                        let dirs = [ctx.local.clone(), ctx.home.clone()];
                        let rels = [
                            "cursor-agent/cursor-agent.exe",
                            "cursor-agent/cursor-agent.cmd",
                        ];
                        first_existing(&dirs, &rels)
                    }
                    _ => None,
                })
        }
    }
}

pub(crate) fn find_in_roots_rels(roots: &[PathBuf], rels: &[&str]) -> Option<PathBuf> {
    for root in roots {
        for rel in rels {
            let p = root.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub(crate) fn first_existing(dirs: &[Option<PathBuf>], rels: &[&str]) -> Option<PathBuf> {
    for d in dirs.iter().flatten() {
        for rel in rels {
            let p = d.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub(crate) fn find_in_path_ctx(ctx: &ResolveCtx, names: &[&str]) -> Option<PathBuf> {
    let dirs = ctx.path.as_ref()?;
    for dir in dirs {
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// WorkBuddy 内置 Node：扫描 `~/.workbuddy/binaries/node/versions/<版本>/`，按版本号取最新可用项。
pub(crate) fn discover_workbuddy_node(ctx: &ResolveCtx) -> Option<PathBuf> {
    let home = ctx.home.as_ref()?;
    let versions = home.join(".workbuddy/binaries/node/versions");
    latest_versioned_bin(&versions, &["node.exe", "node"])
}

pub(crate) fn latest_versioned_bin(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort_by(|a, b| version_key(a).cmp(&version_key(b)).reverse());
    for d in entries {
        for name in names {
            let p = d.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// 从版本目录名中提取数字段用于比较（缺段按 0 处理）。
pub(crate) fn version_key(p: &Path) -> Vec<u32> {
    p.file_name()
        .and_then(|n| n.to_str())
        .map(|s| {
            s.split(|c: char| !c.is_ascii_digit())
                .filter(|x| !x.is_empty())
                .filter_map(|x| x.parse::<u32>().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// WorkBuddy ACP 服务脚本：优先扫描 pnpm 全局目录，再兼容历史 npm 全局前缀与常见安装目录。
pub(crate) fn discover_workbuddy_script(ctx: &ResolveCtx) -> Option<PathBuf> {
    const MODULE_DIR: &str = "node_modules/@tencent-ai/codebuddy-code/bin";
    let names = [
        "codebuddy-acp-server",
        "codebuddy-acp-server.cmd",
        "codebuddy-acp-server.js",
    ];
    let pnpm_roots: Vec<PathBuf> = [
        ctx.var("PNPM_HOME").map(PathBuf::from),
        ctx.local.as_ref().map(|l| l.join("pnpm")),
        ctx.home.as_ref().map(|h| h.join(".local/share/pnpm")),
    ]
    .into_iter()
    .flatten()
    .collect();
    for root in pnpm_roots {
        let global_dir = root.join("global");
        if let Ok(rd) = std::fs::read_dir(&global_dir) {
            let mut vers: Vec<PathBuf> = rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            vers.sort_by(|a, b| version_key(a).cmp(&version_key(b)).reverse());
            for v in vers {
                let dir = v.join(MODULE_DIR);
                for name in names {
                    let p = dir.join(name);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    if let Some(p) = find_in_dirs(
        &pnpm_global_bin_dirs(ctx),
        &["codebuddy-acp-server.cmd", "codebuddy-acp-server"],
    ) {
        return Some(p);
    }
    let prefixes: Vec<PathBuf> = [
        ctx.roaming.as_ref().map(|r| r.join("npm")),
        ctx.home.as_ref().map(|h| h.join(".local/lib")),
        ctx.home.as_ref().map(|h| h.join("workbuddycli")),
    ]
    .into_iter()
    .flatten()
    .collect();
    for base in prefixes {
        let dir = base.join(MODULE_DIR);
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let drive_rels = [
        "workbuddycli/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server",
        "workbuddycli/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server.js",
        "workbuddycli/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server.cmd",
    ];
    if let Some(p) = find_in_roots_rels(&ctx.drive_roots, &drive_rels) {
        return Some(p);
    }
    find_in_path_ctx(
        ctx,
        &[
            "codebuddy-acp-server.cmd",
            "codebuddy-acp-server.js",
            "codebuddy-acp-server",
        ],
    )
}
