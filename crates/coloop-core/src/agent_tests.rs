use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn fake_file(root: &Path, rel: &str) -> PathBuf {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, "fake").unwrap();
    p
}

#[test]
fn builtin_catalog_has_seventeen_entries() {
    assert_eq!(BUILTIN_ACP.len(), 17);
    assert_eq!(AgentId::all().len(), 21); // 4 受管 + 17 内置通用
    assert_eq!(AgentId::parse("gemini"), None);
}

#[test]
fn antigravity_builtin_spec() {
    let a = AgentId::parse("antigravity").expect("antigravity should parse");
    assert_eq!(a.display(), "Antigravity");
    assert_eq!(a.default_args(), vec!["acp"]);
    assert_eq!(a.login_command().as_deref(), Some("agy acp --login"));
    assert!(!a.is_managed());
    assert!(!a.supports_session_resume());
}

#[test]
fn discover_antigravity_from_localappdata() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-agy-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(&tmp, "agy/bin/agy.exe");
    let ctx = ResolveCtx {
        vars: BTreeMap::new(),
        local: Some(tmp.clone()),
        roaming: None,
        home: None,
        path: None,
        ..Default::default()
    };
    assert_eq!(
        discover_bin_ctx(&AgentId::Generic("antigravity".into()), &ctx),
        Some(expected)
    );
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn parse_managed_and_generic() {
    assert_eq!(AgentId::parse("opencode"), Some(AgentId::OpenCode));
    assert_eq!(AgentId::parse("WB"), Some(AgentId::WorkBuddy));
    assert_eq!(
        AgentId::parse("claude-agent"),
        Some(AgentId::Generic("claude-agent".into()))
    );
    assert_eq!(AgentId::parse("not-an-agent"), None);
}

#[test]
fn generic_display_and_args() {
    let a = AgentId::Generic("claude-agent".into());
    assert_eq!(a.display(), "Claude Agent");
    assert_eq!(
        a.default_args(),
        vec!["dlx", "@agentclientprotocol/claude-agent-acp"]
    );
    assert!(!a.is_managed());
    assert!(AgentId::OpenCode.is_managed());
}

#[test]
fn slug_rules_reject_reserved_and_invalid() {
    assert!(slug_valid("my-acp"));
    assert!(!slug_valid("OpenCode"));
    assert!(!slug_valid("claude-agent"));
    assert!(!slug_valid("bad id"));
    assert!(!slug_valid("-bad"));
}

#[test]
fn env_var_beats_discovery() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-env-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fake_file(
        &tmp,
        "Programs/ai.opencode.desktop/resources/opencode-cli.exe",
    );
    let mut vars = BTreeMap::new();
    vars.insert(
        "COLOOP_OPENCODE_BIN".to_string(),
        "/fake/env-bin".to_string(),
    );
    let ctx = ResolveCtx {
        vars,
        local: Some(tmp.clone()),
        roaming: None,
        home: None,
        path: None,
        ..Default::default()
    };
    let a = AgentId::OpenCode;
    assert_eq!(a.resolve_bin_ctx(&ctx).as_deref(), Some("/fake/env-bin"));
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn discover_opencode_from_localappdata() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-oc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(
        &tmp,
        "Programs/ai.opencode.desktop/resources/opencode-cli.exe",
    );
    let ctx = ResolveCtx {
        vars: BTreeMap::new(),
        local: Some(tmp),
        roaming: None,
        home: None,
        path: None,
        ..Default::default()
    };
    assert_eq!(discover_bin_ctx(&AgentId::OpenCode, &ctx), Some(expected));
    let _ = fs::remove_dir_all(ctx.local.unwrap());
}

#[test]
fn workbuddy_node_picks_latest_version() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-wb-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fake_file(&tmp, ".workbuddy/binaries/node/versions/21.0.0/node");
    let expected = fake_file(&tmp, ".workbuddy/binaries/node/versions/22.23.4-6/node.exe");
    let ctx = ResolveCtx {
        vars: BTreeMap::new(),
        local: None,
        roaming: None,
        home: Some(tmp),
        path: None,
        ..Default::default()
    };
    assert_eq!(discover_bin_ctx(&AgentId::WorkBuddy, &ctx), Some(expected));
    let _ = fs::remove_dir_all(ctx.home.unwrap());
}

#[test]
fn discover_doubao_from_roaming_npm() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-db-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(&tmp, "npm/doubao.cmd");
    let ctx = ResolveCtx {
        vars: BTreeMap::new(),
        local: None,
        roaming: Some(tmp),
        home: None,
        path: None,
        ..Default::default()
    };
    assert_eq!(discover_bin_ctx(&AgentId::Doubao, &ctx), Some(expected));
    let _ = fs::remove_dir_all(ctx.roaming.unwrap());
}

#[test]
fn workbuddy_script_resolved_from_npm_prefix() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-wbs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(
        &tmp,
        "npm/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server",
    );
    let ctx = ResolveCtx {
        vars: BTreeMap::new(),
        local: None,
        roaming: Some(tmp),
        home: None,
        path: None,
        ..Default::default()
    };
    assert_eq!(discover_workbuddy_script(&ctx), Some(expected));
    let _ = fs::remove_dir_all(ctx.roaming.unwrap());
}

#[test]
fn discover_generic_from_pnpm_home() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-pnpm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let pnpm_home = tmp.join("pnpm-home");
    let local = tmp.join("local");
    let qwen = fake_file(&pnpm_home, "bin/qwen.cmd");
    let cline = fake_file(&local, "pnpm/bin/cline.cmd");
    let mut vars = BTreeMap::new();
    vars.insert("PNPM_HOME".into(), pnpm_home.to_string_lossy().to_string());
    let ctx = ResolveCtx {
        vars,
        local: Some(local),
        roaming: None,
        home: None,
        path: None,
        ..Default::default()
    };
    assert_eq!(
        discover_bin_ctx(&AgentId::Generic("qwen-code".into()), &ctx),
        Some(qwen)
    );
    assert_eq!(
        discover_bin_ctx(&AgentId::Generic("cline".into()), &ctx),
        Some(cline)
    );
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn strip_dlx_args_for_direct_binary() {
    assert_eq!(
        strip_dlx_args(vec!["dlx".into(), "@minimax-ai/code".into(), "acp".into()]),
        vec!["acp".to_string()]
    );
    assert_eq!(
        strip_dlx_args(vec![
            "dlx".into(),
            "@agentclientprotocol/claude-agent-acp".into()
        ]),
        Vec::<String>::new()
    );
    assert_eq!(strip_dlx_args(vec!["acp".into()]), vec!["acp".to_string()]);
}

#[test]
fn workbuddy_script_resolved_from_pnpm_global() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-wb-pnpm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(
        &tmp,
        "global/v11/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server",
    );
    let mut vars = BTreeMap::new();
    vars.insert("PNPM_HOME".into(), tmp.to_string_lossy().to_string());
    let ctx = ResolveCtx {
        vars,
        local: None,
        roaming: None,
        home: None,
        path: None,
        ..Default::default()
    };
    assert_eq!(discover_workbuddy_script(&ctx), Some(expected));
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn missing_hint_names_agent_and_env_var() {
    let ctx = ResolveCtx::default();
    let a = AgentId::OpenCode;
    assert!(a.resolve_bin_ctx(&ctx).is_none());
    let hint = a.missing_hint();
    assert!(hint.contains("COLOOP_OPENCODE_BIN"), "{hint}");
    assert!(hint.contains("未发现"), "{hint}");
    assert!(hint.contains("OpenCode"), "{hint}");
}

#[test]
fn discover_dsh_from_drive_root_and_install_location() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-dsh-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let drive_dir = tmp.join("drive");
    let reg_dir = tmp.join("reg/DeepSeek Harness");
    let by_drive = fake_file(&drive_dir, "DSH/resources/runtime/cli/bin/dsh.cmd");
    let by_reg = fake_file(&reg_dir, "resources/runtime/cli/bin/dsh.cmd");

    let ctx_drive = ResolveCtx {
        drive_roots: vec![drive_dir],
        ..Default::default()
    };
    assert_eq!(discover_bin_ctx(&AgentId::Dsh, &ctx_drive), Some(by_drive));

    let ctx_reg = ResolveCtx {
        install_roots: vec![("deepseek harness 0.2.1".to_string(), reg_dir)],
        ..Default::default()
    };
    assert_eq!(discover_bin_ctx(&AgentId::Dsh, &ctx_reg), Some(by_reg));
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn discover_doubao_from_drive_root() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-db-drv-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(&tmp, "doubao-cli/node_modules/.bin/doubao.cmd");
    let ctx = ResolveCtx {
        drive_roots: vec![tmp.clone()],
        ..Default::default()
    };
    assert_eq!(discover_bin_ctx(&AgentId::Doubao, &ctx), Some(expected));
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn discover_workbuddy_script_from_drive_root() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-wb-drv-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let expected = fake_file(
        &tmp,
        "workbuddycli/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server",
    );
    let ctx = ResolveCtx {
        drive_roots: vec![tmp.clone()],
        ..Default::default()
    };
    assert_eq!(discover_workbuddy_script(&ctx), Some(expected));
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn dlx_generic_agents_do_not_match_bare_pnpm_as_installed() {
    let tmp = std::env::temp_dir().join(format!("coloop-agent-dlx-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fake_file(&tmp, "pnpm.cmd");
    let ctx = ResolveCtx {
        path: Some(vec![tmp.clone()]),
        ..Default::default()
    };
    for id in ["claude-agent", "codex", "minimax-code"] {
        assert_eq!(
            discover_bin_ctx(&AgentId::Generic(id.into()), &ctx),
            None,
            "{id} should not treat bare pnpm.cmd as installed"
        );
    }
    let real_bin = fake_file(&tmp, "claude-agent-acp.cmd");
    assert_eq!(
        discover_bin_ctx(&AgentId::Generic("claude-agent".into()), &ctx),
        Some(real_bin)
    );
    let _ = fs::remove_dir_all(tmp);
}
