use std::path::{Path, PathBuf};
use std::process::Command;

use super::conflicts::rev_parse;

pub(crate) fn g(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(ok, "git {args:?} failed in {}", dir.display());
}

pub(crate) fn init_repo(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("coloop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let repo = base.join("repo");
    std::fs::create_dir_all(repo.join("docs")).unwrap();
    std::fs::write(repo.join("README.md"), "init\n").unwrap();
    std::fs::write(repo.join("docs/a.md"), "a1\n").unwrap();
    std::fs::write(repo.join("docs/b.md"), "l1\nl2\nl3\nl4\nl5\n").unwrap();
    std::fs::write(repo.join("notes.txt"), "n1\n").unwrap();
    g(&repo, &["init", "-q", "-b", "main"]);
    g(&repo, &["config", "user.email", "t@local"]);
    g(&repo, &["config", "user.name", "t"]);
    g(&repo, &["add", "-A"]);
    g(&repo, &["commit", "-q", "-m", "init"]);
    repo
}

pub(crate) fn branch_commit(repo: &Path, branch: &str, edits: &[(&str, &str)], msg: &str) {
    g(repo, &["checkout", "-q", "-b", branch]);
    for (p, c) in edits {
        if let Some(parent) = repo.join(p).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(repo.join(p), c).unwrap();
    }
    g(repo, &["add", "-A"]);
    g(repo, &["commit", "-q", "-m", msg]);
    g(repo, &["checkout", "-q", "main"]);
}

pub(crate) fn head_of(dir: &Path, rev: &str) -> String {
    rev_parse(dir, rev).unwrap_or_default()
}

pub(crate) fn read_text(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
}
