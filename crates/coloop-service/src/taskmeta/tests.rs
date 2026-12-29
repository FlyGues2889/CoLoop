use super::*;
use coloop_core::task::AcceptanceItem;
use coloop_core::task::Task;

#[test]
fn resolve_preset_maps_legacy_defaults_and_explicit() {
    // 显式值生效
    assert_eq!(
        resolve_preset(Some("auto"), None, false),
        ("auto".to_string(), true)
    );
    // 旧无人值守映射为 full，优先于项目默认
    assert_eq!(
        resolve_preset(None, Some("auto"), true),
        ("full".to_string(), false)
    );
    // 显式值非法时回退到旧无人值守
    assert_eq!(
        resolve_preset(Some("bogus"), None, true),
        ("full".to_string(), false)
    );
    // 无显式、无旧数据时取项目默认
    assert_eq!(
        resolve_preset(None, Some("full"), false),
        ("full".to_string(), false)
    );
    // 全部缺省 → supervised
    assert_eq!(
        resolve_preset(None, None, false),
        ("supervised".to_string(), false)
    );
}

#[test]
fn enrich_carries_effective_preset() {
    let t = Task {
        id: "t-preset".into(),
        title: "修复".into(),
        goal: "示例".into(),
        ..Default::default()
    };
    let meta = TaskMeta::default();
    let v = enrich_task_with(&t, &meta, Some("auto"), true);
    assert_eq!(v["permission_preset"], "full");
    assert_eq!(v["permission_preset_explicit"], false);
}

#[test]
fn slim_enrich_strips_detail_fields_keeps_summary() {
    let t = Task {
        id: "t-slim".into(),
        title: "修复".into(),
        goal: "把按钮改短".into(),
        acceptance: vec![AcceptanceItem {
            text: "验收一条".into(),
            done: false,
            note: None,
        }],
        changed_files: vec!["src/a.js".into()],
        last_reply: Some("最近一次长回复".into()),
        knowledge_candidate: Some(coloop_core::task::KnowledgeCandidate {
            text: "候选知识".into(),
            kind: "norm".into(),
            at: 1,
        }),
        ..Default::default()
    };
    let meta = TaskMeta {
        replies: vec![ReplyEntry {
            text: "历史回复".into(),
            ts: 2,
            status: "review".into(),
        }],
        ..Default::default()
    };
    let v = enrich_task_slim_with(&t, &meta, None, false);
    // 详情重型字段一律不进列表响应
    assert!(v.get("last_reply").is_none());
    assert!(v.get("replies").is_none());
    assert!(v.get("knowledge_candidate").is_none());
    // 列表渲染 / 搜索 / 摘要要用的字段保留
    assert_eq!(v["id"], "t-slim");
    assert_eq!(v["goal"], "把按钮改短");
    assert_eq!(v["acceptance"][0]["text"], "验收一条");
    assert_eq!(v["changed_files"][0], "src/a.js");
    assert_eq!(v["category"], "修复");
}

#[test]
fn full_enrich_replies_priority_and_last_reply_fallback() {
    let t = Task {
        id: "t-replies".into(),
        title: "x".into(),
        status: "review".into(),
        updated_at: 5,
        last_reply: Some("兜底回复".into()),
        ..Default::default()
    };
    // meta.replies 优先，last_reply 仍作为任务字段原样保留
    let meta = TaskMeta {
        replies: vec![ReplyEntry {
            text: "历史回复".into(),
            ts: 2,
            status: "review".into(),
        }],
        ..Default::default()
    };
    let v = enrich_task_with(&t, &meta, None, false);
    let replies = v["replies"].as_array().expect("完整 enrich 应带 replies");
    assert_eq!(replies[0]["text"], "历史回复");
    assert_eq!(v["last_reply"], "兜底回复");

    // meta.replies 为空时回退：last_reply 包成一条历史回复
    let meta2 = TaskMeta::default();
    let v2 = enrich_task_with(&t, &meta2, None, false);
    let replies2 = v2["replies"].as_array().expect("回退也应生成一条 replies");
    assert_eq!(replies2[0]["text"], "兜底回复");
}

#[test]
fn slim_tasks_list_strips_detail_fields() {
    let root = std::env::temp_dir().join(format!("coloop-slim-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let tasks = vec![Task {
        id: "t-list".into(),
        title: "y".into(),
        goal: "目标说明".into(),
        last_reply: Some("回复".into()),
        ..Default::default()
    }];
    let list = enrich_tasks_slim(&root, &tasks);
    assert_eq!(list.len(), 1);
    assert!(list[0].get("last_reply").is_none());
    assert!(list[0].get("replies").is_none());
    assert!(list[0].get("knowledge_candidate").is_none());
    assert_eq!(list[0]["goal"], "目标说明");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn legacy_category_title_is_split() {
    let t = Task {
        id: "t-1".into(),
        title: "优化".into(),
        goal: "把列表按钮改短，并补充搜索与排序\n第二行".into(),
        ..Default::default()
    };
    let meta = TaskMeta::default();
    let v = enrich_task_with(&t, &meta, None, false);
    assert_eq!(v["category"], "优化");
    assert_eq!(v["title"], "");
    assert_eq!(v["display_title"], "优化#t-1");
    assert_eq!(v["archived"], false);

    let t2 = Task {
        id: "t-2".into(),
        title: "增加功能".into(),
        goal: "加一个导出按钮".into(),
        ..Default::default()
    };
    let v2 = enrich_task_with(&t2, &meta, None, false);
    assert_eq!(v2["category"], "新增");
    assert_eq!(v2["title"], "");
    assert_eq!(v2["display_title"], "新增#t-2");

    let t3 = Task {
        id: "t-3".into(),
        title: "检查文档".into(),
        goal: "看一下 README".into(),
        ..Default::default()
    };
    let v3 = enrich_task_with(&t3, &meta, None, false);
    assert_eq!(v3["category"], "");
    assert_eq!(v3["title"], "检查文档");

    let meta4 = TaskMeta {
        category: "修复".into(),
        ..Default::default()
    };
    let t4 = Task {
        id: "t-4".into(),
        title: "".into(),
        goal: "修一下".into(),
        ..Default::default()
    };
    let v4 = enrich_task_with(&t4, &meta4, None, false);
    assert_eq!(v4["title"], "");
    assert_eq!(v4["display_title"], "修复#t-4");
}

#[test]
fn meta_update_and_clean_title() {
    let root = std::env::temp_dir().join(format!("coloop-meta-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    update(&root, "t-1", |m| {
        m.category = "修复".into();
        m.archived = true;
    })
    .unwrap();
    let ids = vec!["t-1".to_string(), "t-2".to_string()];
    update_many(&root, &ids, |m| m.archived = true).unwrap();
    assert!(get(&root, "t-1").archived);
    assert!(get(&root, "t-2").archived);
    assert_eq!(get(&root, "t-1").category, "修复");
    remove(&root, "t-1").unwrap();
    assert_eq!(get(&root, "t-1"), TaskMeta::default());

    assert_eq!(clean_title("", "做点什么", "优化"), "");
    assert_eq!(clean_title("优化", "", "优化"), "");
    assert_eq!(clean_title("  修好登录页 ", "goal", ""), "修好登录页");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn merge_state_roundtrip_and_enrich() {
    let root = std::env::temp_dir().join(format!("coloop-meta-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    update(&root, "t-9", |m| {
        m.merge_state = Some(MergeState {
            main_head: "abc123".into(),
            conflicts: vec!["docs/a.md".into()],
            started_at: 123,
        });
    })
    .unwrap();
    let meta = get(&root, "t-9");
    let ms = meta.merge_state.clone().expect("应保存 merge_state");
    assert_eq!(ms.main_head, "abc123");
    assert_eq!(ms.conflicts, vec!["docs/a.md".to_string()]);
    let t = Task {
        id: "t-9".into(),
        title: "x".into(),
        ..Default::default()
    };
    let v = enrich_task_with(&t, &meta, None, false);
    assert_eq!(v["merge_state"]["conflicts"][0], "docs/a.md");
    assert_eq!(v["merge_state"]["main_head"], "abc123");

    update(&root, "t-9", |m| m.merge_state = None).unwrap();
    assert!(get(&root, "t-9").merge_state.is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gate_blocks_when_unconfigured() {
    let root = std::env::temp_dir().join(format!("coloop-gate-block-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let t = Task {
        id: "t-g".into(),
        title: "x".into(),
        ..Default::default()
    };
    let reason = gate_block_reason(&root, &t, "main", false).expect("未配置且未确认应拒绝合并");
    assert!(reason.contains("未配置"), "reason: {reason}");
    assert!(
        gate_block_reason(&root, &t, "main", true).is_none(),
        "用户确认后未配置应允许合并"
    );

    // 已配置命令后：即使确认跳过“未配置”，也必须在合并前运行并通过门禁
    std::fs::create_dir_all(root.join(".project-os")).unwrap();
    std::fs::write(
        root.join(".project-os").join("gates.json"),
        r#"{"test_command":"echo ok","lint_command":""}"#,
    )
    .unwrap();
    let reason =
        gate_block_reason(&root, &t, "main", true).expect("已配置但未运行时即使确认也应拒绝");
    assert!(reason.contains("尚未运行"), "reason: {reason}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn refs_must_be_done_before_dispatch_or_merge() {
    let mk = |id: &str, status: &str| Task {
        id: id.into(),
        title: format!("任务 {id}"),
        status: status.into(),
        ..Default::default()
    };
    let mut task = mk("t-new", "draft");
    task.refs = vec!["t-old".into()];
    let mut tasks = vec![mk("t-old", "review"), task.clone()];
    let reason = refs_block_reason(&tasks, &task).expect("前置任务未完成应拒绝");
    assert!(
        reason.contains("前置任务未完成") && reason.contains("t-old"),
        "{reason}"
    );

    tasks[0].status = "merged".into();
    assert!(refs_block_reason(&tasks, &task).is_none());

    tasks[0].status = "completed".into();
    assert!(refs_block_reason(&tasks, &task).is_none());

    task.refs = vec!["t-missing".into()];
    let reason = refs_block_reason(&tasks, &task).expect("缺失的前置任务应拒绝");
    assert!(reason.contains("不存在"), "{reason}");
}

#[test]
fn legacy_meta_json_is_migrated_into_sqlite() {
    let root = std::env::temp_dir().join(format!("coloop-meta-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".project-os")).unwrap();
    std::fs::write(
        meta_path(&root),
        r#"{"t-1":{"category":"修复","archived":true,"archived_at":1700000000},"t-2":{"category":"优化"}}"#,
    )
    .unwrap();

    let all = load_all(&root);
    assert_eq!(all.len(), 2);
    assert_eq!(all["t-1"].category, "修复");
    assert!(all["t-1"].archived);
    assert_eq!(all["t-2"].category, "优化");

    // 迁移幂等：再读一次不重复、不报错
    assert_eq!(load_all(&root).len(), 2);
    // 旧 JSON 文件保留不删
    assert!(meta_path(&root).exists());

    // 迁移后新增 / 更新走 SQLite
    update(&root, "t-1", |m| m.category = "新增".into()).unwrap();
    assert_eq!(get(&root, "t-1").category, "新增");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn meta_row_update_does_not_touch_other_rows() {
    let root = std::env::temp_dir().join(format!("coloop-meta-isolate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    update(&root, "t-1", |m| m.category = "修复".into()).unwrap();
    update(&root, "t-2", |m| m.category = "优化".into()).unwrap();
    update(&root, "t-1", |m| m.category = "重构".into()).unwrap();
    assert_eq!(get(&root, "t-1").category, "重构");
    assert_eq!(get(&root, "t-2").category, "优化");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn purge_expired_archived_removes_only_old_archived() {
    let root = std::env::temp_dir().join(format!("coloop-meta-purge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let now = chrono::Utc::now().timestamp();
    // 旧归档：超过保留期
    update(&root, "t-old", |m| {
        m.archived = true;
        m.archived_at = now - 100 * 24 * 3600;
    })
    .unwrap();
    // 新归档：仍在保留期内
    update(&root, "t-new", |m| {
        m.archived = true;
        m.archived_at = now;
    })
    .unwrap();
    // 未归档：不参与清理
    update(&root, "t-active", |m| m.category = "修复".into()).unwrap();

    let cutoff = now - ARCHIVE_RETENTION_DAYS * 24 * 3600;
    let removed = purge_expired_archived_before(&root, cutoff).unwrap();
    assert_eq!(removed, vec!["t-old".to_string()]);
    assert!(get(&root, "t-new").archived);
    assert_eq!(get(&root, "t-active").category, "修复");
    assert_eq!(get(&root, "t-old"), TaskMeta::default());

    // 任务行也一并删除
    assert!(coloop_core::task::get_task(&root, "t-old").is_none());
    let _ = std::fs::remove_dir_all(&root);
}
