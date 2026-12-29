#[cfg(test)]
use agent_client_protocol::v1::schema::{McpServer, McpServerStdio};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::parse::{parse_codex, parse_dsh};
use super::render::valid_skill_name;
use super::scan::scan_machine;
use super::session::build_mcp_servers;

use super::*;
use std::sync::{Arc, Mutex};

fn temp_root(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("coloop-integ-{name}-{}-{seq}", std::process::id()));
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
        command: '<tools>/python.exe'
        args: [ '-m', 'windows_mcp', 'serve' ]
        env:
          TEMP: '<tmp>'
          PYTHONUTF8: '1'
    - id: m3e-mcp
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: m3e
        transport: stdio
        command: '<tools>/node.exe'
        args: [ '<tools>/m3e.js' ]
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

    let apple = scan
        .skills
        .iter()
        .find(|s| s.name == "apple-design")
        .unwrap();
    assert_eq!(apple.agents, vec!["OpenCode", "WorkBuddy", "DSH"]);
    let doubao = scan
        .skills
        .iter()
        .find(|s| s.name == "doubao-skill")
        .unwrap();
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
    write(
        &home.join(".config/opencode/opencode.json"),
        "{ broken json",
    );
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
    assert!(
        section.contains(
            "`m3e`：stdio；可用 Agent：OpenCode、WorkBuddy、DSH；来源：本机配置（已启用）"
        )
    );
    assert!(
        section.contains("`custom`：stdio；可用 Agent：项目配置；来源：项目 extra_mcp（已启用）")
    );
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
    write(
        &home.join(".config/opencode/skills/apple-design/SKILL.md"),
        "v1",
    );
    write(
        &home.join(".config/opencode/skills/apple-design/sub/note.txt"),
        "note",
    );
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
        std::fs::read_to_string(workspace.join(".project-os/skills/apple-design/sub/note.txt"))
            .unwrap(),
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
            assert!(
                s.env
                    .iter()
                    .any(|e| e.name == "API_KEY" && e.value == "secret-env-value")
            );
        }
        other => panic!("unexpected: {other:?}"),
    }
    match &servers[1] {
        McpServer::Stdio(s) => {
            assert_eq!(s.name, "chrome-devtools");
            assert!(
                s.env
                    .iter()
                    .any(|e| e.name == "TOKEN" && e.value == "secret-token-value")
            );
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
    write(
        &home.join(".claude/skills/apple-design/SKILL.md"),
        "claude-apple",
    );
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
    assert!(
        shared.warnings.is_empty(),
        "warnings: {:?}",
        shared.warnings
    );
    assert!(shared.scanned_at > 0);

    let available: Vec<&str> = shared
        .platforms
        .iter()
        .filter(|p| p.available)
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(
        available,
        vec![
            "opencode",
            "workbuddy",
            "dsh",
            "doubao",
            "claude",
            "codex",
            "gemini"
        ]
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
    assert!(
        shared
            .mcps
            .iter()
            .any(|m| m.name == "claude-mcp" && m.sources[0].platform_id == "claude")
    );
    assert!(
        shared
            .mcps
            .iter()
            .any(|m| m.name == "gemini-mcp" && m.sources[0].platform_id == "gemini")
    );

    let apple = shared
        .skills
        .iter()
        .find(|s| s.name == "apple-design")
        .unwrap();
    let apple_platforms: Vec<&str> = apple
        .sources
        .iter()
        .map(|s| s.platform_id.as_str())
        .collect();
    assert_eq!(
        apple_platforms,
        vec!["opencode", "workbuddy", "dsh", "claude", "codex"]
    );
    assert!(apple.sources.iter().all(|s| !s.path.is_empty()));
    assert!(
        shared
            .skills
            .iter()
            .any(|s| s.name == "doubao-skill" && s.sources[0].platform_id == "doubao")
    );
    assert!(shared.skills.iter().any(|s| s.name == "gemini-only"));
    assert!(!shared.skills.iter().any(|s| s.name == ".system"));

    let oc = shared
        .platforms
        .iter()
        .find(|p| p.id == "opencode")
        .unwrap();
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
    assert!(
        shared
            .warnings
            .iter()
            .any(|w| w.contains("mcp_config.json"))
    );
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
