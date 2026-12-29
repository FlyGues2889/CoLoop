use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::model::{IGNORED_DIRS, LangShare, Sector, SubDir};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub(crate) struct Acc {
    pub(crate) files: u64,
    pub(crate) bytes: u64,
    exts: BTreeMap<String, (u64, u64)>,
}

impl Acc {
    pub(crate) fn langs(&self) -> Vec<LangShare> {
        let mut v: Vec<LangShare> = self
            .exts
            .iter()
            .map(|(name, (files, bytes))| LangShare {
                name: name.clone(),
                files: *files,
                bytes: *bytes,
                share: if self.bytes > 0 {
                    (*bytes as f64) / (self.bytes as f64)
                } else {
                    0.0
                },
            })
            .collect();
        v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
        v.truncate(5);
        v
    }
}

pub(crate) fn lang_of(ext: &str) -> String {
    match ext {
        "rs" => "Rust",
        "vue" => "Vue",
        "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "json" | "jsonc" => "JSON",
        "css" | "scss" | "less" => "CSS",
        "html" | "htm" => "HTML",
        "md" | "mdx" => "Markdown",
        "py" => "Python",
        "toml" => "TOML",
        "yml" | "yaml" => "YAML",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" => "PowerShell",
        "sql" => "SQL",
        "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" => "图像",
        "lock" => "Lock",
        "txt" => "文本",
        "" => "其他",
        other => {
            let up = other.to_ascii_uppercase();
            return up;
        }
    }
    .to_string()
}

pub(crate) fn walk_acc(dir: &Path, acc: &mut Acc, budget: &mut u32) {
    if *budget == 0 {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for e in rd.flatten() {
        if *budget == 0 {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let ft = match e.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_dir() {
            if IGNORED_DIRS.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            walk_acc(&e.path(), acc, budget);
        } else if ft.is_file() {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            acc.files += 1;
            acc.bytes += len;
            let ext = Path::new(&name)
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let ent = acc.exts.entry(lang_of(&ext)).or_insert((0, 0));
            ent.0 += 1;
            ent.1 += len;
            *budget = budget.saturating_sub(1);
        }
    }
}

pub(crate) fn slug(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == ' ' {
                '-'
            } else {
                c
            }
        })
        .collect()
}

pub(crate) fn has_subdir(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        !n.starts_with('.')
            && !IGNORED_DIRS.contains(&n.to_lowercase().as_str())
            && e.file_type().map(|t| t.is_dir()).unwrap_or(false)
    })
}

pub(crate) fn make_sector(
    root: &Path,
    rel: &str,
    name: &str,
    whole_dir: bool,
    budget: &mut u32,
) -> Sector {
    let abs = if rel == "." {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let mut acc = Acc::default();
    if rel == "." {
        // 根目录只统计根层文件，不递归
        if let Ok(rd) = std::fs::read_dir(&abs) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with('.') {
                    continue;
                }
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                    acc.files += 1;
                    acc.bytes += len;
                    let ext = Path::new(&n)
                        .extension()
                        .map(|x| x.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    let ent = acc.exts.entry(lang_of(&ext)).or_insert((0, 0));
                    ent.0 += 1;
                    ent.1 += len;
                }
            }
        }
    } else if whole_dir {
        walk_acc(&abs, &mut acc, budget);
    } else {
        // 容器内的直属文件
        if let Ok(rd) = std::fs::read_dir(&abs) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with('.') {
                    continue;
                }
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                    acc.files += 1;
                    acc.bytes += len;
                    let ext = Path::new(&n)
                        .extension()
                        .map(|x| x.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    let ent = acc.exts.entry(lang_of(&ext)).or_insert((0, 0));
                    ent.0 += 1;
                    ent.1 += len;
                }
            }
        }
    }
    let paths = if rel == "." {
        vec!["*".to_string()]
    } else if whole_dir {
        vec![format!("{rel}/**")]
    } else {
        vec![format!("{rel}/*")]
    };
    Sector {
        id: if rel == "." {
            "root".to_string()
        } else {
            slug(rel)
        },
        name: name.to_string(),
        dir: rel.to_string(),
        paths,
        files: acc.files,
        bytes: acc.bytes,
        langs: acc.langs(),
        dirty: Vec::new(),
        tasks: Vec::new(),
        inferred: true,
        dirs: vec![rel.to_string()],
        ..Default::default()
    }
}

fn count_tree(dir: &Path, budget: &mut u32) -> (u64, u64) {
    let mut acc = Acc::default();
    walk_acc(dir, &mut acc, budget);
    (acc.files, acc.bytes)
}

pub(crate) fn build_subdirs(abs: &Path, rel: &str, depth: u32, budget: &mut u32) -> Vec<SubDir> {
    if depth == 0 || *budget == 0 {
        return vec![];
    }
    let Ok(rd) = std::fs::read_dir(abs) else {
        return vec![];
    };
    let mut names: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with('.') || IGNORED_DIRS.contains(&n.to_lowercase().as_str()) {
                return None;
            }
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                return None;
            }
            Some((n, e.path()))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = vec![];
    for (n, p) in names {
        if out.len() >= 40 || *budget == 0 {
            break;
        }
        let (files, bytes) = count_tree(&p, budget);
        let child_rel = if rel.is_empty() || rel == "." {
            n.clone()
        } else {
            format!("{rel}/{n}")
        };
        let children = if depth > 1 && files > 0 {
            build_subdirs(&p, &child_rel, depth - 1, budget)
        } else {
            vec![]
        };
        out.push(SubDir {
            name: n,
            path: child_rel,
            files,
            bytes,
            children,
        });
    }
    out
}
