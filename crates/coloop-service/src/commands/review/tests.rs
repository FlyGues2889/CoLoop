use super::*;
use coloop_core::task::{self, Task};
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coloop-review-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn resolve_inside_rejects_traversal_absolute_and_escape() {
    let base = temp_dir("traversal");
    std::fs::create_dir_all(base.join("sub")).unwrap();
    std::fs::write(base.join("sub/a.txt"), "x").unwrap();

    // 相对路径回退
    assert!(resolve_inside(&base, "../escape").is_err());
    assert!(resolve_inside(&base, "sub/../a.txt").is_err());
    // 绝对路径
    #[cfg(unix)]
    assert!(resolve_inside(&base, "/etc/hostname").is_err());
    #[cfg(windows)]
    assert!(resolve_inside(&base, r"C:\path\to\file").is_err());
    // 正常路径放行
    assert!(resolve_inside(&base, "sub/a.txt").is_ok());
    assert!(resolve_inside(&base, "").is_ok());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn resolve_inside_rejects_symlink_escape() {
    let base = temp_dir("symlink");
    let outside = base.parent().unwrap().join("coloop-review-outside");
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();

    let link = base.join("link");
    #[cfg(unix)]
    let link_result = std::os::unix::fs::symlink_dir(&outside, &link);
    #[cfg(windows)]
    let link_result = std::os::windows::fs::symlink_dir(&outside, &link);
    if let Err(e) = link_result {
        // Windows 未开开发者模式 / 无特权时无法创建符号链接：跳过本断言，不算失败
        let _ = e;
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&outside);
        return;
    }

    // 符号链接解析后落在 base 之外，必须拒绝
    assert!(resolve_inside(&base, "link/secret.txt").is_err());

    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(&outside);
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("启动 git 在 {}：{e}", dir.display()));
    assert!(
        out.status.success(),
        "git {:?} in {}: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 初始化一个带初始提交的 main 分支仓库（身份用本地 -c 等价的 repo config，不依赖全局 git 配置）。
fn init_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "coloop-test"]);
    git(dir, &["config", "user.email", "coloop@test.local"]);
    std::fs::write(dir.join("README.md"), "init\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

fn make_task(root: &Path, branch: &str) -> String {
    let t = Task {
        id: String::new(),
        title: "测试任务".into(),
        goal: "g".into(),
        status: "review".into(),
        branch: Some(branch.to_string()),
        ..Default::default()
    };
    let list = task::upsert_task(root, &t).unwrap();
    list[0].id.clone()
}

#[test]
fn prepare_without_remote_reports_unsupported() {
    let root = temp_dir("prepare");
    init_repo(&root);
    let id = make_task(&root, "feat/no-remote");

    let rt = tokio::runtime::Runtime::new().unwrap();
    let res = rt
        .block_on(task_pr_prepare(root.to_string_lossy().to_string(), id))
        .unwrap();

    assert_eq!(res["supported"], false);
    assert_eq!(res["host"], "other");
    assert_eq!(res["compareUrl"], "");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn push_open_to_local_bare_remote() {
    let base = temp_dir("push");
    let repo = base.join("repo");
    let bare = base.join("remote.git");
    init_repo(&repo);

    // 本地 bare 仓库模拟远端，全程不联网
    git(
        &base,
        &["init", "-q", "--bare", bare.to_string_lossy().as_ref()],
    );
    git(
        &repo,
        &["remote", "add", "origin", bare.to_string_lossy().as_ref()],
    );

    git(&repo, &["checkout", "-q", "-b", "feat/review-demo"]);
    std::fs::write(repo.join("feat.md"), "demo\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "demo change"]);
    let id = make_task(&repo, "feat/review-demo");

    let rt = tokio::runtime::Runtime::new().unwrap();
    let prep = rt
        .block_on(task_pr_prepare(
            repo.to_string_lossy().to_string(),
            id.clone(),
        ))
        .unwrap();
    assert_eq!(prep["supported"], true);
    assert_eq!(prep["branch"], "feat/review-demo");
    assert_eq!(prep["base"], "main");
    assert_eq!(prep["host"], "other");
    let prep_url = prep["compareUrl"].as_str().unwrap().to_string();
    assert!(!prep_url.is_empty());

    let pushed = rt
        .block_on(task_pr_push_open(
            repo.to_string_lossy().to_string(),
            id,
            "demo PR".into(),
            "正文".into(),
        ))
        .unwrap();
    assert_eq!(pushed["pushed"], true);
    assert_eq!(pushed["url"].as_str().unwrap(), prep_url);

    // 远端 bare 仓库应出现任务分支
    let refs = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(bare.to_string_lossy().as_ref())
        .args(["for-each-ref", "--format=%(refname:short)", "refs/heads"])
        .output()
        .unwrap();
    let refs_out = String::from_utf8_lossy(&refs.stdout).to_string();
    assert!(
        refs_out.lines().any(|l| l == "feat/review-demo"),
        "{}",
        refs_out
    );

    let _ = std::fs::remove_dir_all(&base);
}
