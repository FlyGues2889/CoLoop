use chrono::Utc;
use std::collections::BTreeMap;
use std::path::Path;

use super::git::{
    clean_root, detect_main, git_cmd, owner_of, parse_log_commits, path_string, unquote,
};
use super::model::{
    BranchRef, CONTAINER_DIRS, Coupling, DIRTY_CAP, IGNORED_DIRS, ProjectInfo, SCAN_FILE_BUDGET,
    Sector, SectorCommit, SectorTask,
};
use super::scan::{build_subdirs, has_subdir, make_sector};
use super::sector::{apply_sector_config, load_sector_config};
use super::snapshot::load_snapshots;

pub fn scan_project(root: &Path) -> ProjectInfo {
    let root = clean_root(root);
    let mut sectors: Vec<Sector> = Vec::new();
    let mut budget = SCAN_FILE_BUDGET;

    if let Ok(rd) = std::fs::read_dir(&root) {
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut root_file_count = 0u64;
        for e in entries {
            let fname = e.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') {
                continue;
            }
            let ft = match e.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_dir() {
                let lower = fname.to_lowercase();
                if IGNORED_DIRS.contains(&lower.as_str()) {
                    continue;
                }
                let dir = e.path();
                let is_container = CONTAINER_DIRS.contains(&lower.as_str()) && has_subdir(&dir);
                if is_container {
                    // 容器：子目录各自成板块；容器内直属文件单独成板块
                    if let Ok(sub) = std::fs::read_dir(&dir) {
                        let mut subdirs: Vec<_> = sub
                            .flatten()
                            .filter(|s| {
                                let n = s.file_name().to_string_lossy().to_string();
                                !n.starts_with('.')
                                    && !IGNORED_DIRS.contains(&n.to_lowercase().as_str())
                                    && s.file_type().map(|t| t.is_dir()).unwrap_or(false)
                            })
                            .collect();
                        subdirs.sort_by_key(|s| s.file_name());
                        for s in subdirs {
                            let child = s.file_name().to_string_lossy().to_string();
                            let rel = format!("{fname}/{child}");
                            sectors.push(make_sector(&root, &rel, &child, true, &mut budget));
                        }
                    }
                    let loose = make_sector(&root, &fname, ".\\", false, &mut budget);
                    if loose.files > 0 {
                        sectors.push(loose);
                    }
                } else {
                    sectors.push(make_sector(&root, &fname, &fname, true, &mut budget));
                }
            } else if ft.is_file() {
                root_file_count += 1;
            }
        }
        if root_file_count > 0 {
            sectors.push(make_sector(&root, ".", ".\\", false, &mut budget));
        }
    }

    // 子目录树（逐层下钻）：推断板块与容器直属文件组
    for s in sectors.iter_mut() {
        if s.children.is_empty() && s.dir != "." {
            let abs = root.join(&s.dir);
            s.children = build_subdirs(&abs, &s.dir, 3, &mut budget);
        }
    }

    // 用户自定义板块配置：忽略 / 覆盖 / 跨目录虚拟板块
    let cfg = load_sector_config(&root);
    apply_sector_config(&root, &mut sectors, &cfg, &mut budget);
    // 固定顺序：置顶优先，其次自定义/推断；前端再按文件夹与名称分组
    sectors.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then(a.custom.cmp(&b.custom))
            .then(a.dir.cmp(&b.dir))
            .then(a.id.cmp(&b.id))
    });

    // 目录匹配表：dir 越长越优先；根目录 "." 放最后；虚拟板块登记它的全部目录
    let mut dirs: Vec<(String, usize)> = Vec::new();
    for (i, s) in sectors.iter().enumerate() {
        for d in s.scope_dirs() {
            dirs.push((d, i));
        }
    }
    dirs.sort_by(|a, b| {
        let ka = if a.0 == "." { 0 } else { a.0.len() + 1 };
        let kb = if b.0 == "." { 0 } else { b.0.len() + 1 };
        kb.cmp(&ka)
    });

    // ---- Git 信息 ----
    let mut is_git = false;
    let mut branch = String::new();
    let mut main_branch = String::new();
    let mut remote = String::new();
    let mut head_subject = String::new();
    let mut head_author = String::new();
    let mut head_time = 0i64;
    let mut branches: Vec<BranchRef> = Vec::new();
    let mut dirty_total = 0u64;
    let mut note = String::new();
    let mut couplings: Vec<Coupling> = Vec::new();
    let mut head = String::new();

    let inside = git_cmd(&root, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false);

    if inside {
        is_git = true;
        branch = git_cmd(&root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if branch == "HEAD" {
            branch.clear(); // 分离头指针或无提交
        }
        remote = git_cmd(&root, &["remote", "get-url", "origin"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if let Some(line) = git_cmd(&root, &["log", "-1", "--format=%h%x1f%s%x1f%an%x1f%at"]) {
            let p: Vec<&str> = line.trim_end().split('\x1f').collect();
            if p.len() >= 4 {
                head_subject = p[1].to_string();
                head_author = p[2].to_string();
                head_time = p[3].trim().parse().unwrap_or(0);
            }
        }
        main_branch = detect_main(&root, &branch);
        head = git_cmd(&root, &["rev-parse", "--short", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        // 提交历史：板块活跃度、时间线、共同变更频次
        if let Some(log) = git_cmd(
            &root,
            &[
                "log",
                "-n",
                "300",
                "--format=%x1e%H%x1f%at%x1f%an%x1f%s",
                "--name-only",
            ],
        ) {
            let now = Utc::now().timestamp();
            let commits = parse_log_commits(&log);
            let mut pair: BTreeMap<(usize, usize), (u32, i64)> = BTreeMap::new();
            for (hash, author, time, subject, files) in commits {
                let mut touched: Vec<usize> = vec![];
                let mut per: BTreeMap<usize, Vec<String>> = BTreeMap::new();
                for f in files {
                    if let Some(idx) = owner_of(&f, &dirs) {
                        per.entry(idx).or_default().push(f);
                        if !touched.contains(&idx) {
                            touched.push(idx);
                        }
                    }
                }
                for idx in &touched {
                    let s = &mut sectors[*idx];
                    if time > s.last_touched {
                        s.last_touched = time;
                    }
                    if time > 0 && now - time <= 7 * 86400 {
                        s.commits7 += 1;
                    }
                    if time > 0 && now - time <= 30 * 86400 {
                        s.commits30 += 1;
                    }
                    if s.commits.len() < 25 {
                        let mut fl = per.get(idx).cloned().unwrap_or_default();
                        fl.truncate(12);
                        s.commits.push(SectorCommit {
                            hash: hash.chars().take(8).collect(),
                            author: author.clone(),
                            time,
                            subject: subject.clone(),
                            files: fl,
                        });
                    }
                }
                touched.sort();
                for i in 0..touched.len() {
                    for j in (i + 1)..touched.len() {
                        let e = pair.entry((touched[i], touched[j])).or_insert((0, 0));
                        e.0 += 1;
                        if time > e.1 {
                            e.1 = time;
                        }
                    }
                }
            }
            let mut list: Vec<Coupling> = pair
                .into_iter()
                .filter(|(_, (c, _))| *c >= 2)
                .map(|((i, j), (c, last))| Coupling {
                    a: sectors[i].id.clone(),
                    b: sectors[j].id.clone(),
                    count: c,
                    last,
                })
                .collect();
            list.sort_by(|x, y| y.count.cmp(&x.count).then(y.last.cmp(&x.last)));
            list.truncate(80);
            couplings = list;
        }

        // 工作区未提交改动
        if let Some(st) = git_cmd(&root, &["status", "--porcelain"]) {
            let mut per_sector: BTreeMap<usize, Vec<String>> = BTreeMap::new();
            for line in st.lines() {
                if line.len() < 4 {
                    continue;
                }
                let raw = &line[3..];
                let raw = raw.rsplit(" -> ").next().unwrap_or(raw);
                let path = unquote(raw).replace('\\', "/");
                if path.is_empty() {
                    continue;
                }
                dirty_total += 1;
                if let Some(idx) = owner_of(&path, &dirs) {
                    per_sector.entry(idx).or_default().push(path);
                }
            }
            for (idx, mut files) in per_sector {
                files.sort();
                files.dedup();
                files.truncate(DIRTY_CAP);
                sectors[idx].dirty = files;
            }
        }

        // 本地分支
        if let Some(out) = git_cmd(
            &root,
            &[
                "for-each-ref",
                "--format=%(refname:short)%1f%(subject)%1f%(committerdate:unix)",
                "refs/heads",
            ],
        ) {
            for line in out.lines() {
                let p: Vec<&str> = line.split('\x1f').collect();
                if p.len() < 3 {
                    continue;
                }
                let name = p[0].to_string();
                let subject = p[1].to_string();
                let time: i64 = p[2].trim().parse().unwrap_or(0);
                let ahead = if name == main_branch {
                    0
                } else {
                    git_cmd(
                        &root,
                        &["rev-list", "--count", &format!("{main_branch}..{name}")],
                    )
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .unwrap_or(0)
                };
                branches.push(BranchRef {
                    name,
                    ahead,
                    subject,
                    time,
                    worktree: None,
                    changed: 0,
                });
            }
        }

        // worktree 归属
        if let Some(wt) = git_cmd(&root, &["worktree", "list", "--porcelain"]) {
            let mut cur_path = String::new();
            for line in wt.lines() {
                if let Some(p) = line.strip_prefix("worktree ") {
                    cur_path = p.trim().to_string();
                } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                    let b = b.trim();
                    if let Some(br) = branches.iter_mut().find(|x| x.name == b) {
                        br.worktree = Some(cur_path.clone());
                    }
                }
            }
        }

        // 任务分支 → 板块归属
        let task_branches: Vec<(String, String, String, i64, u64, Option<String>)> = branches
            .iter()
            .filter(|b| b.name.starts_with("task/"))
            .map(|b| {
                (
                    b.name.clone(),
                    b.subject.clone(),
                    b.name.clone(),
                    b.time,
                    b.ahead,
                    b.worktree.clone(),
                )
            })
            .collect();
        for (bname, subject, _n, time, ahead, worktree) in task_branches {
            let spec = format!("{main_branch}...{bname}");
            let Some(files) = git_cmd(&root, &["diff", "--name-only", &spec]) else {
                continue;
            };
            let list: Vec<String> = files
                .lines()
                .map(|l| l.trim().replace('\\', "/"))
                .filter(|l| !l.is_empty())
                .collect();
            if let Some(br) = branches.iter_mut().find(|x| x.name == bname) {
                br.changed = list.len() as u32;
            }
            let mut per_sector: BTreeMap<usize, Vec<String>> = BTreeMap::new();
            for f in list {
                if let Some(idx) = owner_of(&f, &dirs) {
                    per_sector.entry(idx).or_default().push(f);
                }
            }
            for (idx, mut files) in per_sector {
                files.sort();
                files.truncate(20);
                sectors[idx].tasks.push(SectorTask {
                    branch: bname.clone(),
                    ahead,
                    subject: subject.clone(),
                    time,
                    worktree: worktree.clone(),
                    files,
                });
            }
        }

        branches.sort_by(|a, b| {
            // 当前分支优先，其次主分支，再按领先提交数与时间
            let ka = (
                a.name != branch && a.name != main_branch,
                a.name == main_branch,
            );
            let kb = (
                b.name != branch && b.name != main_branch,
                b.name == main_branch,
            );
            ka.cmp(&kb)
                .then(b.ahead.cmp(&a.ahead))
                .then(b.time.cmp(&a.time))
                .then(a.name.cmp(&b.name))
        });

        if branch.is_empty() {
            note = "仓库尚无提交：分支与提交历史暂不可用".to_string();
        }
    } else {
        note = "未检测到 Git 仓库：只生成目录板块，改动与分支信息不可用".to_string();
    }

    let total_files = sectors.iter().map(|s| s.files).sum();
    let total_bytes = sectors.iter().map(|s| s.bytes).sum();

    let name = root
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| path_string(&root));

    ProjectInfo {
        root: path_string(&root),
        name,
        is_git,
        branch,
        main_branch,
        remote,
        head_subject,
        head_author,
        head_time,
        sectors,
        branches,
        total_files,
        total_bytes,
        dirty_total,
        generated_at: Utc::now().timestamp(),
        note,
        couplings,
        snapshots: load_snapshots(&root),
        head,
    }
}
