use super::*;
use chrono::Utc;
use coloop_core::agent::AgentId;
use coloop_core::check::{CheckRecord, load_check_record};
use std::path::{Path, PathBuf};
// ---------- 路径 / 自检辅助 ----------

/// 把根路径规范化为干净形式（去掉 Windows `\\?\` 前缀）
pub fn clean_dir(root: &str) -> PathBuf {
    let p = PathBuf::from(root.trim());
    let c = std::fs::canonicalize(&p).unwrap_or(p);
    let s = c.to_string_lossy().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => c,
    }
}

/// 安全自检有效期（天）：过期后派发前必须重新自检
const CHECK_TTL_DAYS: i64 = 7;
const CHECK_TTL_SECS: i64 = CHECK_TTL_DAYS * 24 * 3600;

/// 自检记录是否已过期（时间无法解析时按过期处理）
pub fn check_record_expired(rec: &CheckRecord) -> bool {
    match chrono::DateTime::parse_from_rfc3339(&rec.ts) {
        Ok(ts) => {
            let age = (Utc::now() - ts.with_timezone(&Utc)).num_seconds();
            age > CHECK_TTL_SECS
        }
        Err(_) => true,
    }
}

/// 派发硬门禁：自检未通过、从未自检或自检已过期一律拒绝
pub fn ensure_agent_ready(id: &AgentId) -> Result<(), String> {
    match load_check_record(id.clone()) {
        None => Err(format!(
            "尚未对 {} 进行安全自检，请先在「Agent」页运行自检",
            id.display()
        )),
        Some(r) if !r.check.ok => Err(format!(
            "{} 的安全自检未通过（{}），请先重新自检",
            id.display(),
            r.ts
        )),
        Some(r) if check_record_expired(&r) => Err(format!(
            "{} 的安全自检已过期（{}，有效期 {} 天），请在「Agent」页重新自检",
            id.display(),
            r.ts,
            CHECK_TTL_DAYS
        )),
        Some(_) => Ok(()),
    }
}

/// WorkBuddy 护栏：工作区存在带 allow 的 .codebuddy 配置会被直接采信
pub fn workbuddy_guard(id: &AgentId, ws: &Path) -> Result<(), String> {
    if id.id() != "workbuddy" {
        return Ok(());
    }
    for rel in [".codebuddy/settings.json", ".codebuddy/settings.local.json"] {
        let p = ws.join(rel);
        if let Ok(t) = std::fs::read_to_string(&p)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&t)
        {
            let has_allow = v
                .pointer("/permissions/allow")
                .and_then(|x| x.as_array())
                .map(|x| !x.is_empty())
                .unwrap_or(false);
            if has_allow {
                return Err(format!(
                    "{} 含 allow 规则，WorkBuddy 会直接采信（篡改风险），请清理后重试",
                    p.display()
                ));
            }
        }
    }
    Ok(())
}

// ---------- 无人值守状态文件 ----------

fn unattended_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("unattended.json")
}

pub fn load_unattended(root: &Path) -> Vec<String> {
    std::fs::read_to_string(unattended_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_unattended(root: &Path, ids: &[String]) -> Result<(), String> {
    let p = unattended_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(ids).map_err(|e| format!("序列化无人值守状态失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入无人值守状态失败：{e}"))
}

pub fn clear_unattended(root: &Path, id: &str) {
    let _guard = UNATTENDED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = load_unattended(root);
    if ids.iter().any(|x| x == id) {
        ids.retain(|x| x != id);
        let _ = save_unattended(root, &ids);
    }
}
