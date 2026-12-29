use super::base::git_run;
use super::links::{dir_link, path_is_link};
use super::tests_common::{branch_commit, g, head_of, init_repo, read_text};
use super::*;

#[test]
fn dirty_non_overlap_merge_and_overlap_commit() {
    let repo = init_repo("gitops-overlap");
    branch_commit(&repo, "feat", &[("docs/a.md", "a2\n")], "feat a");

    // 不重叠的本地改动：直接放行且保留
    std::fs::write(repo.join("notes.txt"), "n2 local\n").unwrap();
    let plan = merge_plan(&repo, "feat");
    assert_eq!(plan.branch, "feat");
    assert_eq!(plan.target, "main");
    assert_eq!(plan.ahead, 1);
    assert_eq!(plan.changed, vec!["docs/a.md".to_string()]);
    assert!(plan.dirty.iter().any(|e| e.path == "notes.txt"));
    assert!(plan.overlap.is_empty(), "overlap: {:?}", plan.overlap);
    assert!(plan.conflicts.is_empty());
    assert!(plan.conflict_message.is_empty());
    let m = branch_merge(&repo, "feat", "merge feat").unwrap();
    assert!(m.merged);
    assert_eq!(read_text(repo.join("docs/a.md")), "a2\n");
    assert_eq!(read_text(repo.join("notes.txt")), "n2 local\n");
    assert!(dirty_paths(&repo).contains(&"notes.txt".to_string()));

    // 重叠的本地改动：默认拒绝；提交重叠文件后放行，其他脏文件保持未提交
    let repo2 = init_repo("gitops-overlap2");
    branch_commit(
        &repo2,
        "feat",
        &[("docs/b.md", "l1\nl2\nl3\nl4\nl5-branch\n")],
        "feat b",
    );
    std::fs::write(repo2.join("docs/b.md"), "l1-local\nl2\nl3\nl4\nl5\n").unwrap();
    std::fs::write(repo2.join("notes.txt"), "n2 local\n").unwrap();
    let before = head_of(&repo2, "main");
    let plan = merge_plan(&repo2, "feat");
    assert_eq!(plan.overlap, vec!["docs/b.md".to_string()]);
    assert!(plan.conflicts.is_empty());
    let err = branch_merge(&repo2, "feat", "merge feat").unwrap_err();
    assert!(
        err.contains("重叠") || err.contains("未提交改动"),
        "err: {err}"
    );
    assert_eq!(head_of(&repo2, "main"), before, "被拒绝时不应改动主分支");
    assert!(!merge_head_exists(&repo2));
    assert!(!has_unmerged_conflicts(&repo2));

    let committed = commit_paths_as_user(&repo2, &plan.overlap, "保存本地改动").unwrap();
    assert_eq!(committed, vec!["docs/b.md".to_string()]);
    let last_files = git_run(&repo2, &["show", "--name-only", "--format=", "HEAD"]).unwrap();
    assert!(last_files.contains("docs/b.md"));
    assert!(!last_files.contains("notes.txt"));
    assert_eq!(dirty_paths(&repo2), vec!["notes.txt".to_string()]);
    assert_eq!(read_text(repo2.join("notes.txt")), "n2 local\n");

    let m = branch_merge(&repo2, "feat", "merge feat").unwrap();
    assert!(m.merged);
    assert_eq!(
        read_text(repo2.join("docs/b.md")),
        "l1-local\nl2\nl3\nl4\nl5-branch\n"
    );
    assert_eq!(read_text(repo2.join("notes.txt")), "n2 local\n");
    assert_eq!(dirty_paths(&repo2), vec!["notes.txt".to_string()]);

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    let _ = std::fs::remove_dir_all(repo2.parent().unwrap());
}

#[test]
fn stash_merge_restore_and_conflict_keeps_entry() {
    // 恢复成功
    let repo = init_repo("gitops-stash-ok");
    branch_commit(&repo, "feat", &[("docs/a.md", "a2\n")], "feat a");
    std::fs::write(repo.join("notes.txt"), "n2 local\n").unwrap();
    std::fs::create_dir_all(repo.join("scratch")).unwrap();
    std::fs::write(repo.join("scratch/new.txt"), "new\n").unwrap();
    std::fs::create_dir_all(repo.join(".project-os")).unwrap();
    std::fs::write(repo.join(".project-os/knowledge.md"), "# kb\n").unwrap();

    let oid = stash_dirty(&repo, "coloop pre-merge feat").unwrap();
    assert!(locate_stash(&repo, &oid).is_some());
    assert!(
        dirty_entries(&repo).is_empty(),
        "entry: {:?}",
        dirty_entries(&repo)
    );
    assert!(branch_merge(&repo, "feat", "merge feat").unwrap().merged);
    let out = restore_stash(&repo, &oid).unwrap();
    assert!(out.restored && !out.conflict);
    assert_eq!(read_text(repo.join("notes.txt")), "n2 local\n");
    assert!(repo.join("scratch/new.txt").exists());
    assert!(repo.join(".project-os/knowledge.md").exists());
    assert!(locate_stash(&repo, &oid).is_none());

    // 恢复冲突：stash 条目保留，工作区出现未解决路径
    let repo2 = init_repo("gitops-stash-conflict");
    branch_commit(&repo2, "feat", &[("docs/b.md", "b2 by branch\n")], "feat b");
    std::fs::write(repo2.join("docs/b.md"), "b1 local\n").unwrap();
    let oid2 = stash_dirty(&repo2, "coloop pre-merge feat").unwrap();
    let m = branch_merge(&repo2, "feat", "merge feat").unwrap();
    assert!(m.merged);
    assert_eq!(read_text(repo2.join("docs/b.md")), "b2 by branch\n");
    let out2 = restore_stash(&repo2, &oid2).unwrap();
    assert!(!out2.restored && out2.conflict);
    assert!(
        locate_stash(&repo2, &oid2).is_some(),
        "冲突时 stash 条目必须保留"
    );
    assert!(has_unmerged_conflicts(&repo2));
    assert_eq!(unmerged_paths(&repo2), vec!["docs/b.md".to_string()]);

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    let _ = std::fs::remove_dir_all(repo2.parent().unwrap());
}

#[test]
fn worktree_conflict_resolve_and_abort() {
    let repo = init_repo("gitops-resolve");
    let branch = "task/docs/t-cccc";
    g(&repo, &["checkout", "-q", "-b", branch]);
    std::fs::write(repo.join("docs/a.md"), "a by task\n").unwrap();
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "task change"]);
    g(&repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join("docs/a.md"), "a by main\n").unwrap();
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "main change"]);

    let plan = merge_plan(&repo, branch);
    assert!(
        plan.conflicts.iter().any(|f| f.contains("docs/a.md")),
        "{:?}",
        plan.conflicts
    );
    assert!(!plan.conflict_message.is_empty());

    let wt_root = repo.parent().unwrap().join("wt");
    let (b, wt) = ensure_task_worktree(&repo, Some("docs"), "t-cccc", &wt_root).unwrap();
    assert_eq!(b, branch);
    let tip_before = head_of(&repo, branch);

    // 合并留下冲突
    let out = worktree_merge_main(&wt, "main");
    assert!(!out.merged);
    assert!(
        out.conflicts.iter().any(|f| f.contains("docs/a.md")),
        "{:?}",
        out.conflicts
    );
    assert!(merge_head_exists(&wt));
    // 未解决冲突时不能盲提交
    let err = commit_task_worktree(&repo, &wt, &b, "task c").unwrap_err();
    assert!(err.contains("未解决冲突"), "err: {err}");
    assert!(merge_head_exists(&wt));
    assert_eq!(head_of(&repo, branch), tip_before);

    // 放弃：回到合并前
    abort_worktree_merge(&wt).unwrap();
    assert!(!merge_head_exists(&wt));
    assert!(unmerged_paths(&wt).is_empty());
    assert!(is_clean(&wt));
    assert_eq!(head_of(&repo, branch), tip_before);

    // 再合并并解决：手动 add 后不提交，finalize 生成合并提交
    let out2 = worktree_merge_main(&wt, "main");
    assert!(!out2.merged && !out2.conflicts.is_empty());
    std::fs::write(wt.join("docs/a.md"), "a resolved\n").unwrap();
    g(&wt, &["add", "docs/a.md"]);
    assert!(unmerged_paths(&wt).is_empty());
    assert!(merge_head_exists(&wt));
    finalize_worktree_merge(&wt).unwrap();
    assert!(!merge_head_exists(&wt));
    assert!(is_clean(&wt));
    assert_ne!(head_of(&repo, branch), tip_before);
    assert!(branch_precheck(&repo, branch).clean);
    assert!(branch_merge(&repo, branch, "merge task c").unwrap().merged);
    assert_eq!(read_text(repo.join("docs/a.md")), "a resolved\n");

    // 临时解决 worktree 路径转义
    assert_eq!(escape_branch_name("feature/x:y"), "feature-x-y");
    assert!(
        resolve_worktree_path(&repo, "feature/x")
            .to_string_lossy()
            .replace('\\', "/")
            .ends_with("_resolve/feature-x")
    );

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn worktree_shares_node_modules_and_prunes_stale_dirs() {
    let repo = init_repo("gitops-nm");
    std::fs::write(repo.join("package.json"), "{\"name\":\"x\"}\n").unwrap();
    std::fs::write(repo.join("pnpm-lock.yaml"), "lockfileVersion: 1\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "node_modules\n").unwrap();
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "deps"]);
    std::fs::create_dir_all(repo.join("node_modules/vue")).unwrap();
    std::fs::write(repo.join("node_modules/vue/index.js"), "main dep").unwrap();

    let base = repo.parent().unwrap();
    let wt_root = isolation_root(&repo);
    let (branch_a, wt_a) = ensure_task_worktree(&repo, Some("docs"), "t-aaaa", &wt_root).unwrap();
    // 依赖清单一致：worktree 里的 node_modules 是指向主仓库的目录联接，不复制文件
    assert!(
        path_is_link(&wt_a.join("node_modules")),
        "应创建 node_modules 联接"
    );
    assert_eq!(
        read_text(wt_a.join("node_modules/vue/index.js")),
        "main dep"
    );

    // 清理 worktree 时只删联接本身，主仓库依赖保持完整
    cleanup_task_worktree(&repo, &branch_a, &wt_a);
    assert!(!wt_a.exists());
    assert!(!branch_exists(&repo, &branch_a));
    assert_eq!(
        read_text(repo.join("node_modules/vue/index.js")),
        "main dep"
    );

    // 第二个已登记 worktree：清理残留目录时不能误删
    let (_branch_b, wt_b) = ensure_task_worktree(&repo, Some("docs"), "t-bbbb", &wt_root).unwrap();
    // 依赖清单不一致（主工作区 package.json 改过）时不建联接
    std::fs::write(repo.join("package.json"), "{\"name\":\"changed\"}\n").unwrap();
    let (_branch_c, wt_c) = ensure_task_worktree(&repo, Some("docs"), "t-cccc", &wt_root).unwrap();
    assert!(
        !path_is_link(&wt_c.join("node_modules")),
        "依赖清单不一致时不应建联接"
    );
    // 残留目录：空壳、带联接的旧目录、只有联接的空目录
    let stale = wt_root.join("t-stale");
    std::fs::create_dir_all(stale.join("src-tauri/target")).unwrap();
    std::fs::write(stale.join("src-tauri/target/old.o"), "bin").unwrap();
    assert!(dir_link(
        &repo.join("node_modules"),
        &stale.join("node_modules")
    ));
    let stale2 = wt_root.join("t-stale2");
    std::fs::create_dir_all(&stale2).unwrap();
    let running = wt_root.join("t-running");
    std::fs::create_dir_all(&running).unwrap();

    // 删不掉的目录里可再生的构建产物能单独清掉
    let target_dir = wt_b.join("src-tauri/target");
    std::fs::create_dir_all(&target_dir).unwrap();
    std::fs::write(target_dir.join("artifact.o"), "bin").unwrap();
    assert!(purge_worktree_artifacts(&wt_b));
    assert!(!target_dir.exists());
    assert!(wt_b.join("docs/b.md").exists());
    assert!(!wt_b.join("node_modules").exists());
    assert_eq!(
        read_text(repo.join("node_modules/vue/index.js")),
        "main dep"
    );

    let keep = vec!["t-running".to_string()];
    let notes = prune_stale_worktrees(&repo, &keep);
    assert!(
        notes.iter().any(|n| n.contains("t-stale")),
        "notes: {notes:?}"
    );
    assert!(!stale.exists(), "残留目录应被清理");
    assert!(!stale2.exists(), "空残留目录应被清理");
    assert!(running.exists(), "keep_ids 里的执行中目录不能删");
    assert!(wt_b.exists(), "已登记的 worktree 不能删");
    assert_eq!(
        read_text(repo.join("node_modules/vue/index.js")),
        "main dep"
    );

    let _ = prune_stale_worktrees(&repo, &[]);
    assert!(!running.exists());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn repo_overview_state_graph_and_detail() {
    let repo = init_repo("gitops-overview");
    branch_commit(&repo, "feat", &[("docs/a.md", "a2\n")], "feat a");
    std::fs::write(repo.join("README.md"), "init changed\n").unwrap();
    std::fs::write(repo.join("new.txt"), "hello\nworld\n").unwrap();
    std::fs::create_dir_all(repo.join(".project-os")).unwrap();
    std::fs::write(repo.join(".project-os/knowledge.md"), "# kb\n").unwrap();

    let refs = repo_refs(&repo).unwrap();
    let main_ref = refs
        .iter()
        .find(|r| r.kind == "branch" && r.name == "main")
        .unwrap();
    assert!(main_ref.current);
    let feat = refs
        .iter()
        .find(|r| r.kind == "branch" && r.name == "feat")
        .unwrap();
    assert!(!feat.current);
    assert_eq!(feat.ahead, Some(1));
    assert_eq!(feat.ahead_base, "main");
    assert_eq!(feat.changed, Some(1));
    assert_eq!(feat.files[0].path, "docs/a.md");
    assert!(!main_ref.worktree.is_empty());
    assert!(feat.worktree.is_empty());

    let state = repo_state(&repo).unwrap();
    assert_eq!(state.current, "main");
    assert!(!state.detached);
    assert!(
        state
            .changes
            .iter()
            .any(|c| c.path == "README.md" && !c.staged && c.status == "M")
    );
    assert!(
        state
            .changes
            .iter()
            .any(|c| c.path == "new.txt" && c.untracked)
    );
    assert!(
        !state
            .changes
            .iter()
            .any(|c| c.path.contains("knowledge.md"))
    );
    assert!(state.stashes.is_empty());

    let untracked_diff = file_diff(&repo, "new.txt", false).unwrap();
    assert!(untracked_diff.contains("+hello"), "diff: {untracked_diff}");
    stage_paths(&repo, &["README.md".to_string()]).unwrap();
    let state = repo_state(&repo).unwrap();
    assert!(
        state
            .changes
            .iter()
            .any(|c| c.path == "README.md" && c.staged)
    );
    assert!(
        !state
            .changes
            .iter()
            .any(|c| c.path == "README.md" && !c.staged)
    );
    commit_staged(&repo, "update readme").unwrap();
    let head = head_of(&repo, "HEAD");

    let graph = commit_graph(&repo, "HEAD", 10).unwrap();
    assert_eq!(graph[0].hash, head);
    assert_eq!(graph[0].subject, "update readme");
    assert!(graph[0].refs.iter().any(|r| r == "main"));
    assert!(graph[0].parents.len() == 1);
    let all = commit_graph(&repo, "--all", 20).unwrap();
    assert!(
        all.iter()
            .any(|c| c.subject == "feat a" && c.refs.iter().any(|r| r == "feat"))
    );

    let detail = commit_detail(&repo, &head, None).unwrap();
    assert_eq!(detail.subject, "update readme");
    assert!(detail.files.iter().any(|f| f.path == "README.md"));
    assert!(
        detail.diff.contains("+init changed"),
        "diff: {}",
        detail.diff
    );
    let one = commit_detail(&repo, &head, Some("README.md")).unwrap();
    assert!(one.diff.contains("+init changed"));
    assert!(!one.diff.contains("new.txt"));

    std::fs::write(repo.join("README.md"), "again\n").unwrap();
    let unstaged = file_diff(&repo, "README.md", false).unwrap();
    assert!(unstaged.contains("+again"), "diff: {unstaged}");
    discard_paths(&repo, &["README.md".to_string()]).unwrap();
    assert_eq!(read_text(repo.join("README.md")), "init changed\n");
    discard_paths(&repo, &["new.txt".to_string()]).unwrap();
    assert!(!repo.join("new.txt").exists());

    std::fs::write(repo.join("README.md"), "stash me\n").unwrap();
    stash_push(&repo, Some("test stash")).unwrap();
    let state = repo_state(&repo).unwrap();
    assert_eq!(state.stashes.len(), 1);
    assert!(state.stashes[0].message.contains("test stash"));
    assert!(state.changes.iter().all(|c| c.path != "README.md"));
    stash_pop(&repo, Some("stash@{0}")).unwrap();
    assert_eq!(read_text(repo.join("README.md")), "stash me\n");
    stash_push(&repo, None).unwrap();
    let state = repo_state(&repo).unwrap();
    assert_eq!(state.stashes.len(), 1);
    stash_drop(&repo, Some("stash@{0}")).unwrap();
    assert!(repo_state(&repo).unwrap().stashes.is_empty());

    let staged_on_init = repo.join("docs/a.md");
    std::fs::write(&staged_on_init, "a staged\n").unwrap();
    stage_paths(&repo, &["docs/a.md".to_string()]).unwrap();
    unstage_paths(&repo, &["docs/a.md".to_string()]).unwrap();
    let state = repo_state(&repo).unwrap();
    assert!(
        state
            .changes
            .iter()
            .any(|c| c.path == "docs/a.md" && !c.staged)
    );

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn branch_tag_history_and_remote_ops() {
    let repo = init_repo("gitops-ops");
    branch_create(&repo, "feature/x", Some("main"), true).unwrap();
    assert_eq!(current_branch(&repo), "feature/x");
    branch_rename(&repo, "feature/x", "feature/y").unwrap();
    assert!(branch_exists(&repo, "feature/y"));
    assert!(!branch_exists(&repo, "feature/x"));
    branch_switch(&repo, "main").unwrap();
    branch_create(&repo, "feature/z", Some("main"), false).unwrap();
    assert!(branch_exists(&repo, "feature/z"));
    assert_eq!(current_branch(&repo), "main");

    tag_create(&repo, "v1", "HEAD").unwrap();
    assert!(
        repo_refs(&repo)
            .unwrap()
            .iter()
            .any(|r| r.kind == "tag" && r.name == "v1")
    );
    tag_delete(&repo, "v1").unwrap();
    assert!(
        !repo_refs(&repo)
            .unwrap()
            .iter()
            .any(|r| r.kind == "tag" && r.name == "v1")
    );

    branch_switch(&repo, "feature/z").unwrap();
    std::fs::write(repo.join("docs/a.md"), "from feat\n").unwrap();
    stage_paths(&repo, &["docs/a.md".to_string()]).unwrap();
    commit_staged(&repo, "feat change").unwrap();
    let feat_commit = head_of(&repo, "HEAD");
    branch_switch(&repo, "main").unwrap();
    cherry_pick(&repo, &feat_commit).unwrap();
    assert_eq!(read_text(repo.join("docs/a.md")), "from feat\n");
    let picked = head_of(&repo, "HEAD");
    revert(&repo, &picked).unwrap();
    assert_eq!(read_text(repo.join("docs/a.md")), "a1\n");

    let base = head_of(&repo, "HEAD");
    std::fs::write(repo.join("notes.txt"), "n2\n").unwrap();
    stage_paths(&repo, &["notes.txt".to_string()]).unwrap();
    commit_staged(&repo, "notes change").unwrap();
    git_reset(&repo, &base, "soft").unwrap();
    assert_eq!(head_of(&repo, "HEAD"), base);
    assert!(
        repo_state(&repo)
            .unwrap()
            .changes
            .iter()
            .any(|c| c.path == "notes.txt" && c.staged)
    );
    git_reset(&repo, &base, "hard").unwrap();
    assert_eq!(read_text(repo.join("notes.txt")), "n1\n");

    let parent = repo.parent().unwrap();
    let remote = parent.join("remote.git");
    g(
        parent,
        &[
            "init",
            "--bare",
            "-q",
            "-b",
            "main",
            remote.to_string_lossy().as_ref(),
        ],
    );
    g(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            remote.to_string_lossy().replace('\\', "/").as_str(),
        ],
    );
    git_push(&repo, Some("main"), true).unwrap();
    assert!(git_run(&remote, &["rev-parse", "--verify", "refs/heads/main"]).is_ok());

    let other = parent.join("other");
    g(
        parent,
        &[
            "clone",
            "-q",
            remote.to_string_lossy().as_ref(),
            other.to_string_lossy().as_ref(),
        ],
    );
    g(&other, &["config", "user.email", "o@local"]);
    g(&other, &["config", "user.name", "o"]);
    std::fs::write(other.join("README.md"), "from remote\n").unwrap();
    g(&other, &["add", "-A"]);
    g(&other, &["commit", "-q", "-m", "remote change"]);
    g(&other, &["push", "-q", "origin", "main"]);

    git_fetch(&repo, None).unwrap();
    git_pull(&repo).unwrap();
    assert_eq!(read_text(repo.join("README.md")), "from remote\n");

    let _ = std::fs::remove_dir_all(parent);
}

#[test]
fn cleaned_terminal_worktree_is_rebuilt_for_resume() {
    let repo = init_repo("gitops-rebuild-wt");
    let base = repo.parent().unwrap().to_path_buf();
    let wt_root = base.join("wt");
    let _ = std::fs::remove_dir_all(&wt_root);

    // 已完成：worktree 已清理但分支保留，重建后仍沿用原分支内容
    let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-done", &wt_root).unwrap();
    std::fs::write(wt.join("docs/done.md"), "done work\n").unwrap();
    commit_task_worktree(&repo, &wt, &branch, "done").unwrap();
    worktree_remove_force(&repo, &wt).unwrap();
    assert!(branch_exists(&repo, &branch));
    assert!(!wt.exists());
    let main_head = head_of(&repo, "main");
    let (b2, wt2) = ensure_task_worktree(&repo, Some("docs"), "t-done", &wt_root).unwrap();
    assert_eq!(b2, branch);
    assert!(wt2.exists());
    assert_eq!(read_text(wt2.join("docs/done.md")), "done work\n");
    assert_eq!(head_of(&repo, "main"), main_head);
    assert!(!repo.join("docs/done.md").exists());

    // 已合并：worktree 与分支都已清理，重建时从主分支切出且不改动主分支
    let (branch2, wt_b) = ensure_task_worktree(&repo, Some("docs"), "t-merged", &wt_root).unwrap();
    std::fs::write(wt_b.join("docs/merged.md"), "merged work\n").unwrap();
    commit_task_worktree(&repo, &wt_b, &branch2, "merged").unwrap();
    branch_merge(&repo, &branch2, "merge").unwrap();
    let note = cleanup_merged_branch(&repo, &branch2);
    assert!(note.contains("已删除分支"), "{note}");
    assert!(!branch_exists(&repo, &branch2));
    assert!(!wt_b.exists());
    let main_head = head_of(&repo, "main");
    let main_readme = read_text(repo.join("README.md"));
    let (b3, wt3) = ensure_task_worktree(&repo, Some("docs"), "t-merged", &wt_root).unwrap();
    assert_eq!(b3, branch2);
    assert!(wt3.exists());
    assert_eq!(head_of(&repo, &branch2), main_head);
    assert_eq!(read_text(repo.join("README.md")), main_readme);
    assert_eq!(current_branch(&repo), "main");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn compare_url_and_parse_host_cover_ssh_and_https() {
    let cases = [
        ("git@github.com:FlyGues/coloop.git", "github"),
        ("https://github.com/FlyGues/coloop.git", "github"),
        ("git@gitlab.com:team/coloop.git", "gitlab"),
        ("https://gitlab.com/team/coloop", "gitlab"),
        ("git@codeup.aliyun.com:team/coloop.git", "other"),
        ("https://example.com/team/coloop", "other"),
    ];
    for (url, host) in cases {
        assert_eq!(parse_remote_host(url), host, "url: {url}");
    }

    let gh = compare_url(
        "git@github.com:FlyGues/coloop.git",
        "github",
        "main",
        "task/x-1",
        "标题 A",
        "正文 1",
    );
    assert_eq!(
        gh,
        "https://github.com/FlyGues/coloop/compare/main...task/x-1?expand=1&title=%E6%A0%87%E9%A2%98%20A&body=%E6%AD%A3%E6%96%87%201"
    );

    let gl = compare_url(
        "https://gitlab.com/team/coloop",
        "gitlab",
        "main",
        "feat/x",
        "T",
        "B",
    );
    assert!(gl.starts_with("https://gitlab.com/team/coloop/-/merge_requests/new?"));
    assert!(gl.contains("merge_request[source_branch]=feat%2Fx"));
    assert!(gl.contains("merge_request[target_branch]=main"));

    let other = compare_url(
        "git@example.com:team/coloop.git",
        "other",
        "main",
        "x",
        "T",
        "B",
    );
    assert_eq!(other, "https://example.com/team/coloop");
}

#[test]
fn branch_diff_range_lists_files_uses_merge_base() {
    let repo = init_repo("gitops-review-range");
    let wt_root = repo.parent().unwrap().join("wt-review");
    let _ = std::fs::remove_dir_all(&wt_root);
    let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-range", &wt_root).unwrap();
    std::fs::write(wt.join("docs/a.md"), "a1\n a2\n").unwrap();
    std::fs::write(wt.join("docs/new.md"), "brand new\n").unwrap();
    commit_task_worktree(&repo, &wt, &branch, "review range").unwrap();

    let diff = branch_diff_range(&repo, &branch, 300_000).unwrap();
    let paths: Vec<&str> = diff.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"docs/a.md"), "{:?}", paths);
    assert!(paths.contains(&"docs/new.md"), "{:?}", paths);
    assert!(
        diff.files.iter().any(|f| f.status == "A"),
        "{:?}",
        diff.files
    );
    assert!(
        !diff
            .files
            .iter()
            .any(|f| f.path.starts_with(".project-os/"))
    );
    assert!(!diff.base.is_empty());
    assert!(!diff.diff.is_empty());
    assert!(diff.diff.contains("docs/new.md"));

    // 主分支本身相对自己没有改动
    let main_diff = branch_diff_range(&repo, "main", 300_000).unwrap();
    assert!(main_diff.files.is_empty());

    let _ = std::fs::remove_dir_all(&wt_root);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn worktree_changes_groups_staged_unstaged_and_untracked() {
    let repo = init_repo("gitops-review-wt");
    std::fs::write(repo.join("docs/a.md"), "original\n").unwrap();
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "base"]);

    // 暂存：改 docs/a.md 后 add
    std::fs::write(repo.join("docs/a.md"), "staged edit\n").unwrap();
    g(&repo, &["add", "docs/a.md"]);
    // 未暂存：改 notes.txt
    std::fs::write(repo.join("notes.txt"), "unstaged edit\n").unwrap();
    // 未跟踪：新文件
    std::fs::write(repo.join("docs/untracked.md"), "new file\n").unwrap();

    let changes = worktree_changes(&repo);
    let staged_paths: Vec<&str> = changes.staged.iter().map(|f| f.path.as_str()).collect();
    let unstaged_paths: Vec<&str> = changes.unstaged.iter().map(|f| f.path.as_str()).collect();
    assert!(staged_paths.contains(&"docs/a.md"), "{:?}", staged_paths);
    assert!(
        unstaged_paths.contains(&"notes.txt"),
        "{:?}",
        unstaged_paths
    );
    assert!(
        unstaged_paths.contains(&"docs/untracked.md"),
        "{:?}",
        unstaged_paths
    );
    assert!(changes.staged.iter().all(|f| f.staged == Some(true)));
    assert!(changes.unstaged.iter().all(|f| f.staged == Some(false)));

    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn remote_url_missing_returns_none() {
    let repo = init_repo("gitops-review-noremote");
    assert!(remote_url(&repo, "origin").is_none());
    let _ = std::fs::remove_dir_all(&repo);
}
