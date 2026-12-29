use super::base::git_run;
use super::tests_common::{g, init_repo, read_text};
use super::*;

#[test]
fn worktree_commit_precheck_merge_cleanup() {
    let base = std::env::temp_dir().join(format!("coloop-gitops-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let repo = base.join("repo");
    std::fs::create_dir_all(repo.join("src/web")).unwrap();
    std::fs::create_dir_all(repo.join("docs")).unwrap();
    std::fs::write(repo.join("README.md"), "init").unwrap();
    std::fs::write(repo.join("src/web/app.js"), "v1").unwrap();
    std::fs::write(repo.join("docs/guide.md"), "g1").unwrap();
    g(&repo, &["init", "-q", "-b", "main"]);
    g(&repo, &["config", "user.email", "t@local"]);
    g(&repo, &["config", "user.name", "t"]);
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "init"]);

    let wt_root = base.join("wt");
    // 任务 A：改 src/web
    let (branch_a, wt_a) =
        ensure_task_worktree(&repo, Some("src-web"), "t-aaaa", &wt_root).unwrap();
    assert_eq!(branch_a, "task/src-web/t-aaaa");
    assert!(wt_a.exists());
    std::fs::write(wt_a.join("src/web/app.js"), "v2 by task a").unwrap();
    // 派发时写给 Agent 的知识库文件与复制的 Skill：留在工作区，不进版本库
    std::fs::create_dir_all(wt_a.join(".project-os")).unwrap();
    std::fs::write(wt_a.join(".project-os/knowledge.md"), "# 项目知识库").unwrap();
    std::fs::create_dir_all(wt_a.join(".project-os/skills/demo")).unwrap();
    std::fs::write(wt_a.join(".project-os/skills/demo/SKILL.md"), "demo skill").unwrap();
    let c = commit_task_worktree(&repo, &wt_a, &branch_a, "task a").unwrap();
    assert!(c.committed);
    assert_eq!(c.changed_files, 1);
    assert_eq!(c.ahead, 1);
    assert!(!c.files.iter().any(|f| f.contains("knowledge.md")));
    assert!(!c.files.iter().any(|f| f.contains(".project-os/skills")));
    assert!(wt_a.join(".project-os/knowledge.md").exists());
    assert!(wt_a.join(".project-os/skills/demo/SKILL.md").exists());

    // 任务 B：改 docs（与 A 不冲突）
    let (branch_b, wt_b) = ensure_task_worktree(&repo, Some("docs"), "t-bbbb", &wt_root).unwrap();
    std::fs::write(wt_b.join("docs/guide.md"), "g2 by task b").unwrap();
    commit_task_worktree(&repo, &wt_b, &branch_b, "task b").unwrap();

    // 预检、合并 A
    let pre = branch_precheck(&repo, &branch_a);
    assert!(pre.clean, "precheck: {}", pre.message);
    let m = branch_merge(&repo, &branch_a, "merge task a").unwrap();
    assert!(m.merged);
    assert_eq!(
        std::fs::read_to_string(repo.join("src/web/app.js")).unwrap(),
        "v2 by task a"
    );
    assert!(
        !repo.join(".project-os/knowledge.md").exists(),
        "知识库临时文件不应合进主分支"
    );
    cleanup_task_worktree(&repo, &branch_a, &wt_a);
    assert!(!branch_exists(&repo, &branch_a));

    // 合并 B（主分支已前进，但仍无冲突）
    let m2 = branch_merge(&repo, &branch_b, "merge task b").unwrap();
    assert!(m2.merged);
    // 已合并的分支（不领先主分支）再次合并应直接成功，便于清理残留分支
    let again = branch_merge(&repo, &branch_b, "").unwrap();
    assert!(again.merged);
    assert!(again.already_merged);
    assert!(again.message.contains("已包含"), "msg: {}", again.message);
    let note = cleanup_merged_branch(&repo, &branch_b);
    assert!(note.contains("已删除分支"), "note: {note}");
    assert!(!branch_exists(&repo, &branch_b));
    assert!(!wt_b.exists(), "worktree 目录应被移除");

    // 普通分支（没有关联任务）不领先主分支：合并不产生新提交，清理能删掉分支
    g(&repo, &["branch", "feature/noop", "main"]);
    let noop = branch_merge(&repo, "feature/noop", "").unwrap();
    assert!(noop.merged && noop.already_merged);
    let note = cleanup_merged_branch(&repo, "feature/noop");
    assert!(note.contains("已删除分支"), "note: {note}");
    assert!(!branch_exists(&repo, "feature/noop"));

    // 任务 C、D 改同一行 → 冲突
    let (branch_c, wt_c) =
        ensure_task_worktree(&repo, Some("src-web"), "t-cccc", &wt_root).unwrap();
    std::fs::write(wt_c.join("src/web/app.js"), "v3 by c").unwrap();
    commit_task_worktree(&repo, &wt_c, &branch_c, "task c").unwrap();
    let (branch_d, wt_d) =
        ensure_task_worktree(&repo, Some("src-web"), "t-dddd", &wt_root).unwrap();
    std::fs::write(wt_d.join("src/web/app.js"), "v4 by d").unwrap();
    commit_task_worktree(&repo, &wt_d, &branch_d, "task d").unwrap();

    branch_merge(&repo, &branch_c, "merge task c").unwrap();
    let pre_d = branch_precheck(&repo, &branch_d);
    assert!(!pre_d.clean, "应检测到冲突");
    assert!(
        pre_d.conflicts.iter().any(|f| f.contains("src/web/app.js")),
        "conflicts: {:?}",
        pre_d.conflicts
    );
    let err = branch_merge(&repo, &branch_d, "").unwrap_err();
    assert!(err.contains("冲突"), "err: {err}");
    // 冲突拒绝后不应留下半合并状态
    assert!(is_clean(&repo), "主工作区应保持干净");

    // 删除分支：未合并时安全删除被拒绝，强制删除会连同 worktree 一起清掉
    let found = worktree_of(&repo, &branch_d).expect("应能找到分支的 worktree");
    assert!(found.exists(), "worktree 路径应存在：{}", found.display());
    assert_eq!(found.file_name(), wt_d.file_name());
    let err = delete_branch(&repo, &branch_d, false).unwrap_err();
    assert!(err.contains("强制删除"), "err: {err}");
    assert!(branch_exists(&repo, &branch_d));
    let msg = delete_branch(&repo, &branch_d, true).unwrap();
    assert!(msg.contains("已删除分支"), "msg: {msg}");
    assert!(!branch_exists(&repo, &branch_d));
    assert!(!wt_d.exists(), "worktree 目录应被移除");
    assert!(is_clean(&repo), "主工作区应保持干净");
    // 当前分支不能删
    assert!(delete_branch(&repo, "main", true).is_err());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn dirty_worktree_is_never_merged_or_discarded() {
    let repo = init_repo("gitops-dirty-wt");
    let wt_root = repo.parent().unwrap().join("wt");
    let _ = std::fs::remove_dir_all(&wt_root);

    // 场景 1：分支领先 0 个提交，worktree 里只有未提交改动（线上事故路径）
    let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-dirty", &wt_root).unwrap();
    std::fs::write(wt.join("docs/new.md"), "pending work\n").unwrap();
    assert_eq!(branch_ahead(&repo, &branch), 0);

    // 不能报「已包含在 main 中」放行，必须拒绝
    let err = branch_merge(&repo, &branch, "").unwrap_err();
    assert!(err.contains("未提交改动"), "err: {err}");
    assert!(wt.join("docs/new.md").exists());

    // 清理必须保留 worktree 与分支，文件不能被强制删除
    let note = cleanup_task_worktree(&repo, &branch, &wt);
    assert!(note.contains("已保留"), "note: {note}");
    assert!(wt.exists(), "有未提交改动的 worktree 不应被移除");
    assert!(wt.join("docs/new.md").exists());
    assert!(branch_exists(&repo, &branch));

    // 先补提交再合并清理：改动进入主分支且不丢
    let c = commit_task_worktree(&repo, &wt, &branch, "task dirty pending").unwrap();
    assert!(c.committed);
    assert_eq!(c.ahead, 1);
    assert!(c.files.iter().any(|f| f == "docs/new.md"), "{:?}", c.files);
    branch_merge(&repo, &branch, "merge dirty").unwrap();
    assert_eq!(read_text(repo.join("docs/new.md")), "pending work\n");
    let note = cleanup_task_worktree(&repo, &branch, &wt);
    assert!(note.contains("已移除 worktree"), "note: {note}");
    assert!(!wt.exists());
    assert!(!branch_exists(&repo, &branch));

    // 场景 2：分支已有提交，worktree 里还有后续未提交改动 → 同样拒绝合并与清理
    let (branch2, wt2) = ensure_task_worktree(&repo, Some("docs"), "t-dirty2", &wt_root).unwrap();
    std::fs::write(wt2.join("docs/a.md"), "committed part\n").unwrap();
    commit_task_worktree(&repo, &wt2, &branch2, "task part").unwrap();
    std::fs::write(wt2.join("docs/b.md"), "uncommitted part\n").unwrap();
    assert!(branch_ahead(&repo, &branch2) >= 1);
    let err = branch_merge(&repo, &branch2, "").unwrap_err();
    assert!(err.contains("未提交改动"), "err: {err}");
    let note = cleanup_task_worktree(&repo, &branch2, &wt2);
    assert!(note.contains("已保留"), "note: {note}");
    assert!(wt2.join("docs/b.md").exists());
    assert!(branch_exists(&repo, &branch2));

    let _ = std::fs::remove_dir_all(&wt_root);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn commit_skips_gitignored_ephemeral_files() {
    let repo = init_repo("gitops-ignored-ephemeral");
    std::fs::write(
        repo.join(".gitignore"),
        ".project-os/knowledge.md\n.project-os/skills/\n",
    )
    .unwrap();
    g(&repo, &["add", ".gitignore"]);
    g(&repo, &["commit", "-q", "-m", "ignore ephemeral"]);

    let wt_root = repo.parent().unwrap().join("wt");
    let _ = std::fs::remove_dir_all(&wt_root);
    let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-ign", &wt_root).unwrap();
    std::fs::write(wt.join("docs/a.md"), "a2\n").unwrap();
    std::fs::create_dir_all(wt.join(".project-os/skills/demo")).unwrap();
    std::fs::write(wt.join(".project-os/knowledge.md"), "# kb\n").unwrap();
    std::fs::write(wt.join(".project-os/skills/demo/SKILL.md"), "skill\n").unwrap();

    // 被 .gitignore 忽略的临时文件不进脏文件清单
    assert_eq!(dirty_paths(&wt), vec!["docs/a.md".to_string()]);

    // 关键：.gitignore 命中 CoLoop 临时文件时，提交仍必须成功（git 2.55 不接受把命中
    // 忽略规则的路径写进 :(exclude) pathspec）
    let c = commit_task_worktree(&repo, &wt, &branch, "task ignored ephemeral").unwrap();
    assert!(c.committed, "{}", c.note);
    assert_eq!(c.changed_files, 1);
    assert_eq!(c.ahead, 1);
    assert_eq!(c.files, vec!["docs/a.md".to_string()]);
    assert_eq!(
        git_run(&wt, &["show", &format!("{branch}:docs/a.md")])
            .unwrap()
            .trim(),
        "a2"
    );
    let tree = git_run(&wt, &["ls-tree", "-r", "--name-only", "HEAD"]).unwrap();
    assert!(!tree.contains("knowledge.md"), "tree: {tree}");
    assert!(!tree.contains("skills"), "tree: {tree}");
    // 临时文件保留在 worktree，不随提交进版本库
    assert!(wt.join(".project-os/knowledge.md").exists());
    assert!(wt.join(".project-os/skills/demo/SKILL.md").exists());
    // 提交后工作区干净（只剩被忽略的临时文件）
    assert!(is_clean(&wt));

    let _ = std::fs::remove_dir_all(&wt_root);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn dirty_entries_parse_and_ephemeral() {
    let repo = init_repo("gitops-dirty");
    // 改名（暂存区）+ 未跟踪目录里的文件 + CoLoop 临时文件
    g(&repo, &["mv", "docs/b.md", "docs/c.md"]);
    std::fs::create_dir_all(repo.join("newdir/sub")).unwrap();
    std::fs::write(repo.join("newdir/sub/x.txt"), "x").unwrap();
    std::fs::create_dir_all(repo.join(".project-os")).unwrap();
    std::fs::write(repo.join(".project-os/knowledge.md"), "# 知识库").unwrap();
    std::fs::create_dir_all(repo.join(".project-os/skills/demo")).unwrap();
    std::fs::write(repo.join(".project-os/skills/demo/SKILL.md"), "demo").unwrap();

    let mut entries = dirty_entries(&repo);
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(
        entries,
        vec![
            DirtyEntry {
                status: "R ".into(),
                path: "docs/c.md".into()
            },
            DirtyEntry {
                status: "??".into(),
                path: "newdir/sub/x.txt".into()
            },
        ]
    );
    assert_eq!(
        dirty_paths(&repo),
        vec!["docs/c.md".to_string(), "newdir/sub/x.txt".to_string()]
    );
    assert!(!is_clean(&repo));

    // 只有临时文件时视为干净
    g(&repo, &["reset", "--hard", "-q", "HEAD"]);
    let _ = std::fs::remove_dir_all(repo.join("newdir"));
    assert!(
        dirty_entries(&repo).is_empty(),
        "entries: {:?}",
        dirty_entries(&repo)
    );
    assert!(dirty_paths(&repo).is_empty());
    assert!(is_clean(&repo));

    assert!(!is_ephemeral(".project-os/skills"));
    assert!(!is_ephemeral(".project-os/skills-evil/a.md"));
    assert!(!is_ephemeral(".project-os/integrations.json"));
    assert!(is_ephemeral(".project-os/skills/demo/SKILL.md"));
    assert!(is_ephemeral(".project-os\\skills\\demo\\SKILL.md"));

    // 清理 worktree 时一并移除临时文件，但保留 .project-os 其它文件
    std::fs::write(repo.join(".project-os/policy.json"), "{}").unwrap();
    assert!(purge_worktree_artifacts(&repo));
    assert!(!repo.join(".project-os/knowledge.md").exists());
    assert!(!repo.join(".project-os/skills").exists());
    assert!(repo.join(".project-os/policy.json").exists());

    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}
