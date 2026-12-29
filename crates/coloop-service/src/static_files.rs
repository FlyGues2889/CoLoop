//! 前端静态资源解析与回退：目录探测、MIME、路径穿越防护、SPA 回退。
//!
//! 说明：本 crate 不做编译期嵌入（rust-embed）。干净 worktree 里没有 `dist/`，
//! 编译期嵌入会导致构建失败；因此静态资源在运行时按目录探测加载：
//! 显式 [`ServerConfig::dist_dir`] → 环境变量 `COLOOP_DIST_DIR` → 可执行文件同级
//! `dist`。三者都不存在时，`/` 返回中文说明页。

use std::path::{Path, PathBuf};

use crate::config::ServerConfig;

/// 静态文件单文件上限（2MB），超出按不存在处理。
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// 静态资源请求结果。
pub enum StaticResult {
    /// 命中具体文件。
    File { body: Vec<u8>, content_type: String },
    /// SPA 回退到 `index.html`。
    Fallback { body: Vec<u8>, content_type: String },
    /// 前端未构建，返回说明页。
    Notice { body: Vec<u8> },
    /// 路径非法或越界。
    Rejected,
}

/// 解析前端静态资源目录（不存在返回 `None`）。
pub fn resolve_dist(config: &ServerConfig) -> Option<PathBuf> {
    if let Some(dir) = &config.dist_dir
        && dir.is_dir()
    {
        return Some(dir.clone());
    }
    if let Ok(dir) = std::env::var("COLOOP_DIST_DIR") {
        let dir = PathBuf::from(dir);
        if dir.is_dir() {
            return Some(dir);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let candidate = exe.parent().map(|p| p.join("dist"));
        if let Some(candidate) = candidate
            && candidate.is_dir()
        {
            return Some(candidate);
        }
    }
    None
}

/// 按 URL 路径在 `dist` 目录内查找静态资源。
pub fn serve(dist: Option<&Path>, url_path: &str) -> StaticResult {
    let Some(dist) = dist else {
        return StaticResult::Notice {
            body: notice_page(),
        };
    };

    let segments = match normalize_path(url_path) {
        Some(segments) => segments,
        None => return StaticResult::Rejected,
    };

    let index_path = dist.join("index.html");
    let mut requested = dist.to_path_buf();
    for seg in &segments {
        requested = requested.join(seg);
    }

    // 具体文件命中。
    if !segments.is_empty() && requested.is_file() {
        return match read_file(&requested) {
            Some((body, content_type)) => StaticResult::File { body, content_type },
            None => StaticResult::Rejected,
        };
    }

    // SPA 回退到 index.html。
    if index_path.is_file() {
        return match read_file(&index_path) {
            Some((body, _)) => StaticResult::Fallback {
                body,
                content_type: "text/html; charset=utf-8".to_string(),
            },
            None => StaticResult::Rejected,
        };
    }

    StaticResult::Notice {
        body: notice_page(),
    }
}

/// 规范化 URL 路径；遇到 `..` / 绝对路径 / 反斜杠越界返回 `None`。
fn normalize_path(url_path: &str) -> Option<Vec<String>> {
    let path = url_path.split('#').next().unwrap_or("");
    let path = path.split('?').next().unwrap_or("");
    let cleaned = path.replace('\\', "/");
    let mut segments = Vec::new();
    for seg in cleaned.split('/') {
        match seg {
            "" | "." => continue,
            ".." => return None,
            other => segments.push(other.to_string()),
        }
    }
    Some(segments)
}

fn read_file(path: &Path) -> Option<(Vec<u8>, String)> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let body = std::fs::read(path).ok()?;
    let content_type = content_type(path);
    Some((body, content_type))
}

/// 按扩展名返回 MIME 类型。
fn content_type(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "map" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// 前端未构建时的说明页。
fn notice_page() -> Vec<u8> {
    let html = concat!(
        "<!doctype html>\n",
        "<html lang=\"zh-CN\">\n",
        "<head><meta charset=\"utf-8\"><title>CoLoop</title></head>\n",
        "<body>\n",
        "<h1>CoLoop</h1>\n",
        "<p>前端未构建，请先在仓库根目录执行 <code>pnpm build</code>。</p>\n",
        "</body>\n",
        "</html>\n"
    );
    html.as_bytes().to_vec()
}
