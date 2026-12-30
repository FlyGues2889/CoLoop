use super::tests_common::{branch_commit, g, head_of, init_repo, read_text};
use super::*;

#[test]
fn branch_create_switch_rename_delete_and_validation() {
    let repo = init_repo("gitops-branch-ops");
    let main_oid = head_of(&repo, "main");

    // 非法名称与不存在的起始引用被拒绝
    assert!(branch_create(&repo, "-bad", None, false).is_err());
    assert!(branch_create(&repo, "feat/x", Some("no-such-ref"), false).is_err());

    // 仅创建不切换
    let msg = branch_create(&repo, "feat/a", Some(&main_oid), false).unwrap();
    assert!(msg.contains("feat/a"));
    assert_eq!(current_branch(&repo), "main");
    assert!(branch_exists(&repo, "feat/a"));
    assert!(branch_create(&repo, "feat/a", None, false).is_err());

    // 创建并切换
    let msg = branch_create(&repo, "feat/b", None, true).unwrap();
    assert!(msg.contains("切换"));
    assert_eq!(current_branch(&repo), "feat/b");

    // 切换回 main 并重命名 feat/a -> feat/a2
    assert!(branch_switch(&repo, "no-such").is_err());
    branch_switch(&repo, "main").unwrap();
    assert_eq!(current_branch(&repo), "main");

    branch_rename(&repo, "feat/a", "feat/a2").unwrap();
    assert!(!branch_exists(&repo, "feat/a"));
    assert!(branch_exists(&repo, "feat/a2"));
    assert!(branch_rename(&repo, "feat/a2", "feat/b").is_err());

    // 删除分支（当前检出分支不能删除）
    assert!(delete_branch(&repo, "main", false).is_err());
    delete_branch(&repo, "feat/a2", false).unwrap();
    assert!(!branch_exists(&repo, "feat/a2"));
    delete_branch(&repo, "feat/b", false).unwrap();
    assert!(!branch_exists(&repo, "feat/b"));

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn tag_create_delete_and_error_cases() {
    let repo = init_repo("gitops-tags");
    let head = head_of(&repo, "HEAD");

    tag_create(&repo, "v0.1.0", "").unwrap();
    assert_eq!(
        rev_parse(&repo, "refs/tags/v0.1.0").as_deref(),
        Some(head.as_str())
    );

    assert!(tag_create(&repo, "-bad", "HEAD").is_err());
    assert!(tag_create(&repo, "v0.2.0", "nonexistent-sha").is_err());

    tag_delete(&repo, "v0.1.0").unwrap();
    assert!(rev_parse(&repo, "refs/tags/v0.1.0").is_none());
    assert!(tag_delete(&repo, "v0.1.0").is_err());

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn stage_unstage_commit_staged_and_discard_paths() {
    let repo = init_repo("gitops-index");

    std::fs::write(repo.join("docs/a.md"), "a-modified\n").unwrap();
    std::fs::write(repo.join("notes.txt"), "n-modified\n").unwrap();
    std::fs::write(repo.join("untracked.txt"), "temp\n").unwrap();

    // 仅暂存 docs/a.md
    stage_paths(&repo, &["docs/a.md".into()]).unwrap();
    let changes = worktree_changes(&repo);
    assert!(changes.staged.iter().any(|f| f.path == "docs/a.md"));
    assert!(changes.unstaged.iter().any(|f| f.path == "notes.txt"));
    assert!(changes.unstaged.iter().any(|f| f.path == "untracked.txt"));

    // 取消暂存再重新暂存并提交
    unstage_paths(&repo, &["docs/a.md".into()]).unwrap();
    let after_unstage = worktree_changes(&repo);
    assert!(after_unstage.staged.is_empty());

    stage_paths(&repo, &["docs/a.md".into()]).unwrap();
    let oid_before = head_of(&repo, "HEAD");
    commit_staged(&repo, "commit staged docs/a").unwrap();
    assert_ne!(head_of(&repo, "HEAD"), oid_before);
    assert_eq!(read_text(repo.join("docs/a.md")), "a-modified\n");

    // 丢弃已追踪修改与未追踪文件
    discard_paths(&repo, &["notes.txt".into(), "untracked.txt".into()]).unwrap();
    assert_eq!(read_text(repo.join("notes.txt")), "n1\n");
    assert!(!repo.join("untracked.txt").exists());
    assert!(is_clean(&repo));

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn cherry_pick_revert_and_reset_modes() {
    let repo = init_repo("gitops-history-ops");
    let base_oid = head_of(&repo, "main");

    // 在分支上提交两个文件修改
    branch_commit(&repo, "feat/cp", &[("docs/cp.md", "picked\n")], "add cp.md");
    let cp_oid = head_of(&repo, "feat/cp");

    let msg = cherry_pick(&repo, &cp_oid).unwrap();
    assert!(msg.contains("cherry-pick"));
    assert_eq!(read_text(repo.join("docs/cp.md")), "picked\n");
    let picked_head = head_of(&repo, "main");
    assert_ne!(picked_head, base_oid);

    // revert 回退刚 cherry-pick 的提交
    let rev_msg = revert(&repo, &picked_head).unwrap();
    assert!(rev_msg.contains("revert"));
    assert!(!repo.join("docs/cp.md").exists());

    // soft / mixed / hard reset 及非法模式校验
    assert!(git_reset(&repo, &base_oid, "bogus").is_err());

    let before_reset = head_of(&repo, "main");
    git_reset(&repo, &picked_head, "soft").unwrap();
    assert_eq!(head_of(&repo, "main"), picked_head);
    assert_ne!(picked_head, before_reset);

    git_reset(&repo, &base_oid, "hard").unwrap();
    assert_eq!(head_of(&repo, "main"), base_oid);
    assert!(is_clean(&repo));

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn bare_remote_push_fetch_pull_and_remote_url_parsing() {
    let repo = init_repo("gitops-remote-ops");
    let base = repo.parent().unwrap();
    let bare = base.join("origin.git");
    std::fs::create_dir_all(&bare).unwrap();
    g(&bare, &["init", "--bare", "-q", "-b", "main"]);

    // 绑定本地 bare 远端并推送 main
    g(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let push_msg = git_push(&repo, Some("main"), true).unwrap();
    assert!(push_msg.contains("origin/main"));

    // 另一个克隆推送新提交，原仓库 fetch + pull 同步
    let peer = base.join("peer");
    g(
        base,
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            peer.to_str().unwrap(),
        ],
    );
    g(&peer, &["config", "user.email", "p@local"]);
    g(&peer, &["config", "user.name", "peer"]);
    std::fs::write(peer.join("from_peer.txt"), "hi\n").unwrap();
    g(&peer, &["add", "-A"]);
    g(&peer, &["commit", "-q", "-m", "peer commit"]);
    g(&peer, &["push", "-q", "origin", "main"]);

    git_fetch(&repo, None).unwrap();
    git_pull(&repo).unwrap();
    assert_eq!(read_text(repo.join("from_peer.txt")), "hi\n");

    // 远端 host 与 PR compare URL 解析校验
    assert_eq!(parse_remote_host("git@github.com:org/app.git"), "github");
    assert_eq!(
        parse_remote_host("https://github.com/org/app.git"),
        "github"
    );
    assert_eq!(parse_remote_host("git@gitlab.com:org/app.git"), "gitlab");
    assert_eq!(
        parse_remote_host("https://git.internal/org/app.git"),
        "other"
    );

    let gh_url = compare_url(
        "git@github.com:org/app.git",
        "github",
        "main",
        "task/core/t-1",
        "Fix bug",
        "details",
    );
    assert!(
        gh_url.starts_with("https://github.com/org/app/compare/main...task/core/t-1?expand=1"),
        "got: {gh_url}"
    );
    assert!(gh_url.contains("title=Fix%20bug"), "got: {gh_url}");

    let gl_url = compare_url(
        "https://gitlab.com/org/app.git",
        "gitlab",
        "main",
        "feat/x",
        "Title",
        "Body",
    );
    assert!(gl_url.contains("/-/merge_requests/new"), "got: {gl_url}");

    let other_url = compare_url(
        "https://git.internal/org/app.git",
        "other",
        "main",
        "feat/x",
        "Title",
        "Body",
    );
    assert_eq!(other_url, "https://git.internal/org/app");

    let _ = std::fs::remove_dir_all(base);
}
