use std::path::Path;
use std::process::Command;

use super::git::owner_of;
use super::scan::lang_of;
use super::*;

#[test]
fn owner_prefers_longest_dir_and_root_only_top_level() {
    let dirs = vec![
        ("src/components".to_string(), 0usize),
        ("src".to_string(), 3usize),
        ("crates".to_string(), 1usize),
        (".".to_string(), 2usize),
    ];
    assert_eq!(owner_of("src/components/App.vue", &dirs), Some(0));
    assert_eq!(owner_of("src/main.js", &dirs), Some(3));
    assert_eq!(owner_of("crates/x/lib.rs", &dirs), Some(1));
    assert_eq!(owner_of("README.md", &dirs), Some(2));
}

#[test]
fn lang_mapping_basics() {
    assert_eq!(lang_of("rs"), "Rust");
    assert_eq!(lang_of("vue"), "Vue");
    assert_eq!(lang_of("xyz"), "XYZ");
}

fn git_ok(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(ok, "git {args:?} failed");
}

#[test]
fn scan_container_sectors_and_task_branch_overlay() {
    let base = std::env::temp_dir().join(format!("coloop-scan-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src/web")).unwrap();
    std::fs::create_dir_all(base.join("src/shared")).unwrap();
    std::fs::create_dir_all(base.join("docs")).unwrap();
    std::fs::write(base.join("README.md"), "hi").unwrap();
    std::fs::write(base.join("src/main.js"), "console.log(1)").unwrap();
    std::fs::write(base.join("src/web/app.js"), "app").unwrap();
    std::fs::write(base.join("src/shared/util.js"), "u").unwrap();
    std::fs::write(base.join("docs/guide.md"), "g").unwrap();

    git_ok(&base, &["init", "-q", "-b", "main"]);
    git_ok(&base, &["config", "user.email", "t@local"]);
    git_ok(&base, &["config", "user.name", "t"]);
    git_ok(&base, &["add", "-A"]);
    git_ok(&base, &["commit", "-q", "-m", "init"]);
    git_ok(&base, &["checkout", "-q", "-b", "task/src-web/t1"]);
    std::fs::write(base.join("src/web/app.js"), "app v2").unwrap();
    git_ok(&base, &["add", "-A"]);
    git_ok(&base, &["commit", "-q", "-m", "web: change app"]);
    git_ok(&base, &["checkout", "-q", "main"]);
    // 未提交改动落在 docs
    std::fs::write(base.join("docs/guide.md"), "g v2").unwrap();

    let info = scan_project(&base);
    assert!(info.is_git, "should detect git");
    assert_eq!(info.main_branch, "main");
    assert_eq!(info.branch, "main");
    assert_eq!(info.dirty_total, 1);

    let ids: Vec<&str> = info.sectors.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["root", "docs", "src", "src-shared", "src-web"],
        "sectors: {ids:?}"
    );

    let web = info.sectors.iter().find(|s| s.id == "src-web").unwrap();
    assert_eq!(web.files, 1);
    assert_eq!(web.tasks.len(), 1);
    assert_eq!(web.tasks[0].branch, "task/src-web/t1");
    assert_eq!(web.tasks[0].files, vec!["src/web/app.js".to_string()]);

    let loose = info.sectors.iter().find(|s| s.id == "src").unwrap();
    assert_eq!(loose.name, ".\\");

    let docs = info.sectors.iter().find(|s| s.id == "docs").unwrap();
    assert_eq!(docs.dirty, vec!["docs/guide.md".to_string()]);

    let task_branch = info
        .branches
        .iter()
        .find(|b| b.name == "task/src-web/t1")
        .unwrap();
    assert_eq!(task_branch.ahead, 1);
    assert_eq!(task_branch.changed, 1);

    // 子目录树下钻数据
    let web_children = &info
        .sectors
        .iter()
        .find(|s| s.id == "docs")
        .unwrap()
        .children;
    assert!(web_children.is_empty() || web_children.iter().all(|c| !c.name.is_empty()));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn coupling_activity_custom_sectors_and_snapshot() {
    let base = std::env::temp_dir().join(format!("coloop-scan2-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src/web/sub")).unwrap();
    std::fs::create_dir_all(base.join("src/ui/parts")).unwrap();
    std::fs::create_dir_all(base.join("legacy")).unwrap();
    std::fs::create_dir_all(base.join("docs")).unwrap();
    std::fs::write(base.join("src/web/app.js"), "app").unwrap();
    std::fs::write(base.join("src/web/sub/x.js"), "x").unwrap();
    std::fs::write(base.join("src/ui/panel.vue"), "p").unwrap();
    std::fs::write(base.join("src/ui/parts/btn.vue"), "b").unwrap();
    std::fs::write(base.join("legacy/old.js"), "o").unwrap();
    std::fs::write(base.join("docs/a.md"), "d").unwrap();

    git_ok(&base, &["init", "-q", "-b", "main"]);
    git_ok(&base, &["config", "user.email", "t@local"]);
    git_ok(&base, &["config", "user.name", "t"]);
    git_ok(&base, &["add", "-A"]);
    git_ok(&base, &["commit", "-q", "-m", "init"]);
    for i in 0..2 {
        std::fs::write(base.join("src/web/app.js"), format!("app {i}")).unwrap();
        std::fs::write(base.join("src/ui/panel.vue"), format!("p {i}")).unwrap();
        git_ok(&base, &["add", "-A"]);
        git_ok(&base, &["commit", "-q", "-m", &format!("both {i}")]);
    }

    // 自定义配置：忽略 legacy，重命名 src-web，合并 src-ui + docs 为虚拟板块
    let mut cfg = SectorConfig {
        ignore: vec!["legacy".into()],
        ..Default::default()
    };
    cfg.overrides.insert(
        "src-web".into(),
        SectorOverride {
            name: Some("Web 前端".into()),
            icon: Some("web".into()),
            pinned: Some(true),
            desc: Some("负责界面".into()),
            ..Default::default()
        },
    );
    cfg.custom.push(CustomSector {
        id: "infra".into(),
        name: "工程基建".into(),
        dirs: vec!["src/ui".into(), "docs".into()],
        ..Default::default()
    });
    save_sector_config(&base, &cfg).unwrap();

    let info = scan_project(&base);
    let ids: Vec<&str> = info.sectors.iter().map(|s| s.id.as_str()).collect();
    assert!(
        !ids.contains(&"legacy"),
        "ignored sector should be removed: {ids:?}"
    );
    assert!(
        !ids.contains(&"src-ui"),
        "merged dir should be replaced: {ids:?}"
    );
    assert!(
        !ids.contains(&"docs"),
        "merged dir should be replaced: {ids:?}"
    );
    assert!(ids.contains(&"infra"), "virtual sector missing: {ids:?}");

    let web = info.sectors.iter().find(|s| s.id == "src-web").unwrap();
    assert_eq!(web.name, "Web 前端");
    assert_eq!(web.icon, "web");
    assert!(web.pinned);
    assert!(!web.inferred);
    assert_eq!(web.desc, "负责界面");
    assert!(web.commits30 >= 3, "activity should count recent commits");
    assert!(web.last_touched > 0);
    assert!(!web.commits.is_empty());
    assert_eq!(web.children[0].name, "sub");
    assert_eq!(web.children[0].files, 1);

    let infra = info.sectors.iter().find(|s| s.id == "infra").unwrap();
    assert!(infra.custom);
    assert_eq!(infra.dirs, vec!["src/ui".to_string(), "docs".to_string()]);
    assert_eq!(infra.files, 3);
    assert!(infra.paths.contains(&"src/ui/**".to_string()));

    // 同次提交共同变更：src-web 与 src-ui 共现（合并成 infra 后仍按目录归属统计到 infra）
    assert!(
        info.couplings.iter().any(|c| c.count >= 2
            && ((c.a == "src-web" && c.b == "infra") || (c.b == "src-web" && c.a == "infra"))),
        "couplings: {:?}",
        info.couplings
    );

    // 快照：首次记录一份，无变化不重复，变化后追加
    let mut info = info;
    record_snapshot(&base, &mut info, &[]);
    assert_eq!(info.snapshots.len(), 1);
    record_snapshot(&base, &mut info, &[]);
    assert_eq!(info.snapshots.len(), 1);
    std::fs::write(base.join("src/web/new.js"), "n").unwrap();
    let mut info2 = scan_project(&base);
    record_snapshot(&base, &mut info2, &[]);
    assert_eq!(info2.snapshots.len(), 2);

    let _ = std::fs::remove_dir_all(&base);
}
