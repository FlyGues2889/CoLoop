use super::*;

fn info(kind: &str, rel: &str) -> PermissionInfo {
    PermissionInfo {
        tool: Some(kind.to_string()),
        kind: kind.to_string(),
        title: String::new(),
        paths: vec![],
        rel_paths: vec![rel.to_string()],
        outside: false,
        command: None,
    }
}

#[test]
fn builtin_allows_ws_read() {
    let p = Policy::builtin();
    assert_eq!(evaluate(&p, &info("read", "src/main.rs")).decision, "allow");
}

#[test]
fn builtin_denies_project_os() {
    let p = Policy::builtin();
    assert_eq!(
        evaluate(&p, &info("edit", ".project-os/policy.json")).decision,
        "deny"
    );
}

#[test]
fn outside_denied_hard() {
    let p = Policy::builtin();
    let mut i = info("read", "");
    i.outside = true;
    assert_eq!(evaluate(&p, &i).decision, "deny");
}

#[test]
fn sector_scope_basics() {
    assert!(path_in_scope("src/components", "src/components/App.vue"));
    assert!(!path_in_scope("src/components", "src/main.js"));
    assert!(!path_in_scope("src/components", "src/components-x/a.js"));
    assert!(path_in_scope(".", "README.md"));
    assert!(!path_in_scope(".", "docs/guide.md"));
}

#[test]
fn dangerous_command_denied() {
    let p = Policy::builtin();
    let mut i = info("execute", "");
    i.command = Some("rm -rf /".to_string());
    assert_eq!(evaluate(&p, &i).decision, "deny");
}

#[test]
fn knowledge_file_readable_but_project_os_still_denied() {
    let p = Policy::builtin();
    assert_eq!(
        evaluate(&p, &info("read", ".project-os/knowledge.md")).decision,
        "allow"
    );
    // 顺带读别的 .project-os 文件不算知识库读取
    let mut mixed = info("read", ".project-os/knowledge.md");
    mixed.rel_paths.push(".project-os/policy.json".to_string());
    assert_eq!(evaluate(&p, &mixed).decision, "deny");
    assert_eq!(
        evaluate(&p, &info("edit", ".project-os/knowledge.md")).decision,
        "deny"
    );
}

#[test]
fn contract_file_readable_but_not_writable() {
    let p = Policy::builtin();
    assert_eq!(
        evaluate(&p, &info("read", ".project-os/contract.md")).decision,
        "allow"
    );
    assert_eq!(
        evaluate(&p, &info("edit", ".project-os/contract.md")).decision,
        "deny"
    );
    let mut mixed = info("read", ".project-os/contract.md");
    mixed
        .rel_paths
        .push(".project-os/contracts.json".to_string());
    assert_eq!(evaluate(&p, &mixed).decision, "deny");
}

#[test]
fn skill_files_readable_but_other_project_os_still_denied() {
    let p = Policy::builtin();
    assert_eq!(
        evaluate(
            &p,
            &info("read", ".project-os/skills/apple-design/SKILL.md")
        )
        .decision,
        "allow"
    );
    let mut both = info("read", ".project-os/knowledge.md");
    both.rel_paths
        .push(".project-os/skills/ux-writer/SKILL.md".to_string());
    assert_eq!(evaluate(&p, &both).decision, "allow");

    // Skill 只读放行，写入仍拒绝
    assert_eq!(
        evaluate(
            &p,
            &info("edit", ".project-os/skills/apple-design/SKILL.md")
        )
        .decision,
        "deny"
    );
    // 混读其它 .project-os 文件拒绝
    let mut mixed = info("read", ".project-os/skills/apple-design/SKILL.md");
    mixed.rel_paths.push(".project-os/policy.json".to_string());
    assert_eq!(evaluate(&p, &mixed).decision, "deny");
    // 相似前缀与目录穿越不算 Skill 文件
    assert_eq!(
        evaluate(&p, &info("read", ".project-os/skills-evil/a.md")).decision,
        "deny"
    );
    assert!(!is_tool_file(".project-os/skills"));
    assert!(!is_tool_file(".project-os/skills/../policy.json"));
    assert!(is_tool_file(".project-os/skills/apple-design/SKILL.md"));
}

#[test]
fn dangerous_reason_flags_high_risk_only() {
    let mut rm = info("execute", "");
    rm.command = Some("Remove-Item -Recurse build".to_string());
    assert!(dangerous_reason(&rm).is_some());

    let mut del = info("edit", "src/a.rs");
    del.title = "Delete src/a.rs".to_string();
    assert!(dangerous_reason(&del).is_some());

    let git = info("edit", ".git/config");
    assert!(dangerous_reason(&git).is_some());

    let mut ok = info("edit", "src/a.rs");
    ok.title = "Write src/a.rs".to_string();
    assert!(dangerous_reason(&ok).is_none());
}

#[test]
fn preset_parse_and_labels() {
    assert_eq!(
        PermissionPreset::parse("auto"),
        Some(PermissionPreset::Auto)
    );
    assert_eq!(PermissionPreset::parse("full").unwrap().as_str(), "full");
    assert!(PermissionPreset::parse("bogus").is_none());
    assert_eq!(PermissionPreset::Full.label(), "完全访问");
    assert_eq!(PermissionPreset::Supervised.as_str(), "supervised");
}

#[test]
fn presets_decision_matrix() {
    let p = Policy::builtin();
    let scopes: Vec<String> = vec!["src".to_string()];
    // (kind, rel, command, sector_outside, outside, danger)
    type Case<'a> = (
        &'a str,
        &'a str,
        Option<&'a str>,
        bool,
        bool,
        Option<&'a str>,
    );
    let cases: Vec<Case> = vec![
        ("read", "src/a.rs", None, false, false, None), // 普通 read
        ("edit", "src/a.rs", None, false, false, None), // 普通 edit
        ("execute", "ls", None, false, false, None),    // 普通 execute
        (
            "execute",
            "",
            Some("Remove-Item -Recurse build"),
            false,
            false,
            Some("高危操作（删除 / 移除类）"),
        ), // 高危命令
        ("edit", "other/x.rs", None, true, false, None), // 跨板块
        ("edit", ".project-os/policy.json", None, false, false, None), // .project-os 写入
        ("read", "/etc/passwd", None, false, true, None), // 工作区外
    ];
    // 每场景四档预期：supervised / accept_edits / auto / full
    let expected: Vec<[&str; 4]> = vec![
        ["allow", "allow", "allow", "allow"],
        ["ask", "allow", "allow", "allow"],
        ["ask", "ask", "allow", "allow"],
        ["ask", "ask", "ask", "allow"],
        ["ask", "ask", "ask", "allow"],
        ["deny", "deny", "deny", "deny"],
        ["deny", "deny", "deny", "deny"],
    ];
    for (idx, (kind, rel, cmd, sector_outside, outside, danger)) in cases.iter().enumerate() {
        let mut i = info(kind, rel);
        i.command = cmd.map(|s| s.to_string());
        i.outside = *outside;
        let danger = danger.map(|s| s.to_string());
        for (pi, preset) in [
            PermissionPreset::Supervised,
            PermissionPreset::AcceptEdits,
            PermissionPreset::Auto,
            PermissionPreset::Full,
        ]
        .iter()
        .enumerate()
        {
            let (decision, _) = decide_with_preset(
                &p,
                *preset,
                &i,
                danger.as_deref(),
                *sector_outside,
                &scopes,
                false,
                false,
            );
            assert_eq!(decision, expected[idx][pi], "case {idx} preset {preset:?}");
        }
    }
}

#[test]
fn allow_all_still_blocks_danger_and_deny_keeps_winning() {
    let p = Policy::builtin();
    let scopes: Vec<String> = vec!["src".to_string()];
    // 会话无限制 + 高危：仍询问
    let mut danger = info("execute", "");
    danger.command = Some("Remove-Item -Recurse build".to_string());
    let d = dangerous_reason(&danger);
    let (decision, _) = decide_with_preset(
        &p,
        PermissionPreset::Supervised,
        &danger,
        d.as_deref(),
        false,
        &scopes,
        true,
        false,
    );
    assert_eq!(decision, "ask");
    // 项目策略 deny 不被任何预设 / 会话无限制越过
    let deny = info("edit", ".project-os/policy.json");
    for preset in [
        PermissionPreset::Supervised,
        PermissionPreset::AcceptEdits,
        PermissionPreset::Auto,
        PermissionPreset::Full,
    ] {
        let (decision, _) =
            decide_with_preset(&p, preset, &deny, None, false, &scopes, true, false);
        assert_eq!(decision, "deny");
    }
}
