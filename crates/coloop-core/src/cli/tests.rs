use super::inspect::diagnosis;
use super::probe::{parse_process_json, process_matches_agent, tasklist_has_process};
use super::reset::{parse_opencode_credentials, reset_note};
use super::*;
use crate::agent::AgentId;

#[test]
fn classifies_doubao_desktop_conflict() {
    let d = "error=Some(\"Error { code: -32603: Internal error, message: \\\"\\\\\\\"invalid argument\\\\\\\"\\\" }\")";
    assert_eq!(
        classify_failure(&AgentId::Doubao, d, true),
        "desktop_conflict"
    );
    assert_eq!(classify_failure(&AgentId::Doubao, d, false), "cli_internal");
}

#[test]
fn classifies_auth_timeout_missing() {
    assert_eq!(
        classify_failure(&AgentId::OpenCode, "Error -32000: 未登录", false),
        "auth"
    );
    assert_eq!(
        classify_failure(&AgentId::Dsh, "handshake timeout", false),
        "timeout"
    );
    assert_eq!(
        classify_failure(&AgentId::OpenCode, "os error 2", false),
        "missing_bin"
    );
    assert_eq!(
        classify_failure(&AgentId::WorkBuddy, "some failure", false),
        "check_failed"
    );
}

#[test]
fn diagnosis_prefers_missing_binary() {
    let (p, _, _, sug) = diagnosis(&AgentId::OpenCode, false, "failed", None, false);
    assert_eq!(p, "not_installed");
    assert!(sug.is_some());
}

#[test]
fn parses_opencode_credential_connections_only() {
    let sample = r#"[
      {"id":"deepseek","name":"DeepSeek","connections":[
        {"type":"credential","id":"cred_1","label":"DeepSeek","method":"key"},
        {"type":"env","name":"DEEPSEEK_API_KEY"}
      ]},
      {"id":"opencode","name":"OpenCode","connections":[
        {"type":"credential","id":"cred_2","label":"Personal","method":"oauth"}
      ]}
    ]"#;
    let creds = parse_opencode_credentials(sample);
    assert_eq!(
        creds,
        vec![
            ("deepseek".to_string(), "cred_1".to_string()),
            ("opencode".to_string(), "cred_2".to_string()),
        ]
    );
    assert!(parse_opencode_credentials("[]").is_empty());
    assert!(parse_opencode_credentials("not json").is_empty());
    assert!(
        parse_opencode_credentials("[{\"id\":\"x\",\"connections\":[{\"type\":\"env\"}]}]")
            .is_empty()
    );
}

#[test]
fn tasklist_parser_only_matches_real_csv_rows() {
    let none = "信息: 没有运行的任务匹配指定标准。\r\n";
    assert!(!tasklist_has_process(none, "Doubao.exe"));
    let one = "\"Doubao.exe\",\"4321\",\"Console\",\"1\",\"120,000 K\"\r\n";
    assert!(tasklist_has_process(one, "Doubao.exe"));
    assert!(tasklist_has_process(one, "doubao.EXE"));
    assert!(!tasklist_has_process(one, "Doubao.exe.bak"));
    let many = "\"node.exe\",\"10\",\"Console\",\"1\",\"1 K\"\r\n\"DoubaoHelper.exe\",\"20\",\"Console\",\"1\",\"1 K\"\r\n";
    assert!(!tasklist_has_process(many, "Doubao.exe"));
    assert!(tasklist_has_process(many, "node.exe"));
}

#[test]
fn parses_process_json_single_and_array() {
    let single = r#"{"Name":"Doubao.exe","ProcessId":42,"CommandLine":"<install>/Doubao.exe"}"#;
    let list = parse_process_json(single).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].pid, 42);
    assert_eq!(list[0].name, "Doubao.exe");

    let arr = r#"[{"Name":"node.exe","ProcessId":7,"CommandLine":null},{"Name":"x","ProcessId":0,"CommandLine":""}]"#;
    let list = parse_process_json(arr).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].command_line, "");
    assert!(parse_process_json(" ").unwrap().is_empty());
}

#[test]
fn process_matching_covers_all_agents() {
    assert!(process_matches_agent(
        &AgentId::OpenCode,
        "opencode-cli.exe",
        ""
    ));
    assert!(process_matches_agent(
        &AgentId::OpenCode,
        "node.exe",
        "<tools>/opencode.cmd"
    ));
    assert!(!process_matches_agent(
        &AgentId::OpenCode,
        "node.exe",
        "<tools>/other.cmd"
    ));

    assert!(process_matches_agent(
        &AgentId::WorkBuddy,
        "node.exe",
        "node <npm-global>/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server"
    ));
    assert!(process_matches_agent(
        &AgentId::WorkBuddy,
        "WorkBuddy.exe",
        ""
    ));
    assert!(!process_matches_agent(
        &AgentId::WorkBuddy,
        "node.exe",
        "vite"
    ));

    assert!(process_matches_agent(
        &AgentId::Dsh,
        "cmd.exe",
        "cmd /c <install>/DSH/resources/runtime/cli/bin/dsh.cmd --profile acp"
    ));
    assert!(process_matches_agent(&AgentId::Dsh, "dsh.exe", ""));
    assert!(!process_matches_agent(&AgentId::Dsh, "cmd.exe", "npm test"));

    assert!(process_matches_agent(&AgentId::Doubao, "Doubao.exe", ""));
    assert!(process_matches_agent(
        &AgentId::Doubao,
        "node.exe",
        "node <npm-global>/node_modules/.bin/doubao.cmd acp serve"
    ));
    assert!(!process_matches_agent(&AgentId::Doubao, "node.exe", "vite"));
}

#[test]
fn reset_note_covers_each_agent() {
    assert!(reset_note(&AgentId::OpenCode, "done").contains("退出 OpenCode"));
    assert!(reset_note(&AgentId::Doubao, "done").contains("退出豆包"));
    assert!(reset_note(&AgentId::Dsh, "done").contains("DEEPSEEK_API_KEY"));
    assert!(reset_note(&AgentId::WorkBuddy, "unsupported").contains("未代为退出"));
    assert!(reset_note(&AgentId::Doubao, "none").contains("未处于登录状态"));
    assert!(reset_note(&AgentId::OpenCode, "failed").contains("退出登录未完成"));
}

#[test]
fn bounded_parallel_preserves_order_and_runs_concurrently() {
    use super::inspect::run_bounded_parallel;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    assert!(run_bounded_parallel::<i32, i32, _>(vec![], 4, |x| *x).is_empty());
    assert_eq!(run_bounded_parallel(vec![42], 4, |x| x * 2), vec![84]);

    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let out = run_bounded_parallel(vec![0, 1, 2, 3, 4, 5], 3, |x| {
        let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(cur, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(40));
        active.fetch_sub(1, Ordering::SeqCst);
        x * 10
    });
    assert_eq!(out, vec![0, 10, 20, 30, 40, 50]);
    assert!(
        peak.load(Ordering::SeqCst) >= 2,
        "expected concurrent execution"
    );
}
