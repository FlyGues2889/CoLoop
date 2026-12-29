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
        vec!["-y", "@agentclientprotocol/claude-agent-acp"]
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
    };
    assert_eq!(discover_workbuddy_script(&ctx), Some(expected));
    let _ = fs::remove_dir_all(ctx.roaming.unwrap());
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
