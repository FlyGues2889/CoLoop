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
        }
    }

    pub(crate) fn var(&self, key: &str) -> Option<String> {
        self.vars
            .get(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
}

pub(crate) fn discover_bin_ctx(id: &AgentId, ctx: &ResolveCtx) -> Option<PathBuf> {
    match id {
        AgentId::OpenCode => {
            let dirs = [ctx.local.clone(), ctx.roaming.clone(), ctx.home.clone()];
            let rels = [
                "Programs/ai.opencode.desktop/resources/opencode-cli.exe",
                "Programs/opencode/opencode.exe",
                "npm/opencode.cmd",
                "npm/opencode.exe",
                ".local/bin/opencode",
                ".local/bin/opencode.exe",
            ];
            first_existing(&dirs, &rels).or_else(|| {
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
        AgentId::WorkBuddy => {
            discover_workbuddy_node(ctx).or_else(|| find_in_path_ctx(ctx, &["node.exe", "node"]))
        }
        AgentId::Dsh => {
            let dirs = [ctx.local.clone(), ctx.home.clone()];
            let rels = [
                "Programs/DSH/resources/runtime/cli/bin/dsh.cmd",
                "Programs/DSH/resources/runtime/cli/bin/dsh.exe",
                ".dsh/bin/dsh",
                ".dsh/bin/dsh.cmd",
            ];
            first_existing(&dirs, &rels)
                .or_else(|| find_in_path_ctx(ctx, &["dsh.exe", "dsh.cmd", "dsh"]))
        }
        AgentId::Doubao => {
            let dirs = [ctx.roaming.clone(), ctx.home.clone()];
            let rels = [
                "npm/doubao.cmd",
                "npm/doubao.exe",
                "npm/node_modules/.bin/doubao.cmd",
                ".local/bin/doubao",
                ".local/bin/doubao.cmd",
            ];
            first_existing(&dirs, &rels)
                .or_else(|| find_in_path_ctx(ctx, &["doubao.exe", "doubao.cmd", "doubao"]))
        }
        AgentId::Generic(id) => builtin_spec(id).and_then(|b| find_in_path_ctx(ctx, b.launchers)),
    }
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

/// WorkBuddy ACP 服务脚本：在 npm 全局前缀与常见安装目录下解析完整路径。
pub(crate) fn discover_workbuddy_script(ctx: &ResolveCtx) -> Option<PathBuf> {
    const MODULE_DIR: &str = "node_modules/@tencent-ai/codebuddy-code/bin";
    let prefixes: Vec<PathBuf> = [
        ctx.roaming.as_ref().map(|r| r.join("npm")),
        ctx.home.as_ref().map(|h| h.join(".local/lib")),
        ctx.home.as_ref().map(|h| h.join("workbuddycli")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let names = [
        "codebuddy-acp-server",
        "codebuddy-acp-server.cmd",
        "codebuddy-acp-server.js",
    ];
    for base in prefixes {
        let dir = base.join(MODULE_DIR);
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}
