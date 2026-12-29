use super::*;

#[test]
fn task_crud_roundtrip() {
    let root = std::env::temp_dir().join(format!("coloop-task-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut t = Task {
        title: "示例".into(),
        goal: "做点什么".into(),
        agent: "opencode".into(),
        acceptance: vec![AcceptanceItem {
            text: "文件存在".into(),
            done: false,
            ..Default::default()
        }],
        ..Default::default()
    };
    let list = upsert_task(&root, &t).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].id.starts_with("t-"));
    assert_eq!(list[0].status, "draft");
    let id = list[0].id.clone();

    t.id = id.clone();
    t.title = "改过".into();
    let list = upsert_task(&root, &t).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "改过");

    let got = get_task(&root, &id).unwrap();
    assert_eq!(got.title, "改过");

    let list = delete_task(&root, &id).unwrap();
    assert!(list.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn delete_unexecuted_for_contract_only_removes_unstarted() {
    let root = std::env::temp_dir().join(format!(
        "coloop-task-contract-cleanup-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mk = |cid: &str, status: &str| Task {
        contract_id: Some(cid.into()),
        status: status.into(),
        ..Default::default()
    };
    let draft = upsert_task(&root, &mk("c-1", "draft")).unwrap()[0]
        .id
        .clone();
    let awaiting = upsert_task(&root, &mk("c-1", "awaiting_approval")).unwrap()[0]
        .id
        .clone();
    let legacy = upsert_task(&root, &mk("c-1", "")).unwrap()[0].id.clone();
    let running = upsert_task(&root, &mk("c-1", "running")).unwrap()[0]
        .id
        .clone();
    let completed = upsert_task(&root, &mk("c-1", "completed")).unwrap()[0]
        .id
        .clone();
    let other = upsert_task(&root, &mk("c-2", "draft")).unwrap()[0]
        .id
        .clone();

    let removed = delete_unexecuted_for_contract(&root, "c-1").unwrap();
    assert_eq!(removed.len(), 3);
    assert!(removed.contains(&draft));
    assert!(removed.contains(&awaiting));
    assert!(removed.contains(&legacy));
    let left: Vec<String> = load_tasks(&root).into_iter().map(|t| t.id).collect();
    assert!(left.contains(&running));
    assert!(left.contains(&completed));
    assert!(left.contains(&other));
    assert!(!left.contains(&draft));
    assert!(!left.contains(&awaiting));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn delete_stale_unexecuted_for_contract_keeps_current_and_started() {
    let root = std::env::temp_dir().join(format!(
        "coloop-task-contract-stale-cleanup-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mk = |cid: &str, status: &str, version: u32| Task {
        contract_id: Some(cid.into()),
        status: status.into(),
        contract_version: version,
        ..Default::default()
    };
    let old_draft = upsert_task(&root, &mk("c-1", "draft", 1)).unwrap()[0]
        .id
        .clone();
    let old_awaiting = upsert_task(&root, &mk("c-1", "awaiting_approval", 1)).unwrap()[0]
        .id
        .clone();
    let old_running = upsert_task(&root, &mk("c-1", "running", 1)).unwrap()[0]
        .id
        .clone();
    let current_draft = upsert_task(&root, &mk("c-1", "draft", 3)).unwrap()[0]
        .id
        .clone();
    let other = upsert_task(&root, &mk("c-2", "draft", 1)).unwrap()[0]
        .id
        .clone();

    let removed = delete_stale_unexecuted_for_contract(&root, "c-1", 3).unwrap();
    assert_eq!(removed.len(), 2);
    assert!(removed.contains(&old_draft));
    assert!(removed.contains(&old_awaiting));
    let left: Vec<String> = load_tasks(&root).into_iter().map(|t| t.id).collect();
    assert!(left.contains(&old_running));
    assert!(left.contains(&current_draft));
    assert!(left.contains(&other));
    assert!(!left.contains(&old_draft));
    assert!(!left.contains(&old_awaiting));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn refs_complete_cascade_and_transitive() {
    let root = std::env::temp_dir().join(format!("coloop-task-refs-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mk = |title: &str, status: &str, refs: Vec<String>| Task {
        title: title.into(),
        goal: "g".into(),
        agent: "opencode".into(),
        status: status.into(),
        acceptance: vec![AcceptanceItem {
            text: "a".into(),
            done: false,
            ..Default::default()
        }],
        refs,
        ..Default::default()
    };
    let old2 = upsert_task(&root, &mk("旧任务2", "failed", vec![])).unwrap()[0].clone();
    let mut old1_src = mk("旧任务1", "review", vec![old2.id.clone()]);
    old1_src.id = String::new();
    let old1 = upsert_task(&root, &old1_src).unwrap()[0].clone();
    let mut fix_src = mk("解决冲突", "draft", vec![old1.id.clone()]);
    fix_src.id = String::new();
    let fix = upsert_task(&root, &fix_src).unwrap()[0].clone();
    assert_ne!(fix.id, old1.id);

    // 新任务还没完成时不级联
    assert!(cascade_referenced(&root, &fix.id).unwrap().is_empty());

    let (saved, cascaded) = complete_task(&root, &fix.id, Some("已手动标记完成")).unwrap();
    assert_eq!(saved.status, "completed");
    assert_eq!(cascaded.len(), 2);
    let o1 = get_task(&root, &old1.id).unwrap();
    assert_eq!(o1.status, "completed");
    assert_eq!(o1.resolved_by.as_deref(), Some(fix.id.as_str()));
    assert!(o1.acceptance.iter().all(|a| a.done));
    assert!(o1.note.as_deref().unwrap_or("").contains("一并完成"));
    let o2 = get_task(&root, &old2.id).unwrap();
    assert_eq!(o2.status, "completed");
    assert!(o2.note.as_deref().unwrap_or("").contains("一并完成"));

    // 循环引用不会死循环
    let mut cyc = get_task(&root, &old2.id).unwrap();
    cyc.refs = vec![fix.id.clone()];
    upsert_task(&root, &cyc).unwrap();
    assert!(cascade_referenced(&root, &fix.id).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn legacy_json_is_migrated_into_sqlite() {
    let root = std::env::temp_dir().join(format!("coloop-task-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".project-os")).unwrap();
    // 旧版 JSON：两条任务
    std::fs::write(
        tasks_path(&root),
        r#"[{"id":"t-old-1","title":"旧任务1","status":"done","refs":[]},{"id":"t-old-2","title":"旧任务2","goal":"g"}]"#,
    )
    .unwrap();

    let list = load_tasks(&root);
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|t| t.id == "t-old-1"));
    assert!(list.iter().any(|t| t.id == "t-old-2"));

    // 迁移幂等：再读一次不报错、不重复
    let again = load_tasks(&root);
    assert_eq!(again.len(), 2);
    // 旧 JSON 文件保留不删
    assert!(tasks_path(&root).exists());

    // 新增一条后，旧迁移数据仍在
    upsert_task(
        &root,
        &Task {
            title: "新".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(load_tasks(&root).len(), 3);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn row_update_does_not_touch_other_rows() {
    let root = std::env::temp_dir().join(format!("coloop-task-isolate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let a = upsert_task(
        &root,
        &Task {
            title: "A".into(),
            goal: "ga".into(),
            ..Default::default()
        },
    )
    .unwrap()[0]
        .id
        .clone();
    let b = upsert_task(
        &root,
        &Task {
            title: "B".into(),
            goal: "gb".into(),
            ..Default::default()
        },
    )
    .unwrap()[0]
        .id
        .clone();
    update_task(&root, &a, |t| t.title = "A2".into()).unwrap();
    let b_after = get_task(&root, &b).unwrap();
    assert_eq!(b_after.title, "B");
    assert_eq!(b_after.goal, "gb");
    let a_after = get_task(&root, &a).unwrap();
    assert_eq!(a_after.title, "A2");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn paged_load_respects_limit_and_offset() {
    let root = std::env::temp_dir().join(format!("coloop-task-paged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    for i in 0..5 {
        upsert_task(
            &root,
            &Task {
                title: format!("t{i}"),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let all = load_tasks_paged(&root, None, None);
    assert_eq!(all.len(), 5);
    let page1 = load_tasks_paged(&root, Some(2), Some(0));
    assert_eq!(page1.len(), 2);
    let page2 = load_tasks_paged(&root, Some(2), Some(2));
    assert_eq!(page2.len(), 2);
    let page3 = load_tasks_paged(&root, Some(2), Some(4));
    assert_eq!(page3.len(), 1);
    // 分页结果互不重叠
    let first: Vec<String> = page1.iter().map(|t| t.id.clone()).collect();
    assert!(!first.contains(&page2[0].id));
    let _ = std::fs::remove_dir_all(&root);
}
