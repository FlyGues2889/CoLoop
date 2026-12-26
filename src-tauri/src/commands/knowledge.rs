//! 知识库、项目记忆与知识候选命令。

use crate::*;
// ---------------- 知识 ----------------

/// 共享 MCP / Skill 列表：默认返回启动时后台探测的缓存，force = true 时重新扫描本机所有 Agent 平台
#[tauri::command]
pub(crate) async fn integrations_shared(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<integrations::SharedIntegrations, String> {
    if !force.unwrap_or(false) {
        if let Ok(guard) = state.integrations.lock() {
            if let Some(hit) = guard.clone() {
                return Ok(hit);
            }
        }
    }
    let scanned = tauri::async_runtime::spawn_blocking(integrations::detect_shared)
        .await
        .map_err(|e| format!("探测本机 Agent 平台失败：{e}"))?;
    if let Ok(mut guard) = state.integrations.lock() {
        *guard = Some(scanned.clone());
    }
    Ok(scanned)
}

#[tauri::command]
pub(crate) fn knowledge_list(root: String) -> Vec<KnowledgeItem> {
    knowledge::load_knowledge(&clean_dir(&root))
}
#[tauri::command]
pub(crate) fn knowledge_upsert(root: String, item: KnowledgeItem) -> Result<Vec<KnowledgeItem>, String> {
    knowledge::upsert_item(&clean_dir(&root), &item)
}

#[tauri::command]
pub(crate) fn knowledge_delete(root: String, id: String) -> Result<Vec<KnowledgeItem>, String> {
    knowledge::delete_item(&clean_dir(&root), &id)
}

// ---------------- 项目记忆 ----------------

/// 读取项目记忆：新建任务时回填 Agent / 模型 / 思考强度 / 板块 / 权限超时等上次的选择
#[tauri::command]
pub(crate) fn memory_get(root: String) -> ProjectMemory {
    memory::load_memory(&clean_dir(&root))
}

/// 局部更新项目记忆（缺省字段不改，空串表示清空），返回最新记忆
#[tauri::command]
pub(crate) fn memory_save(root: String, patch: MemoryPatch) -> Result<ProjectMemory, String> {
    memory::apply_patch(&clean_dir(&root), &patch)
}

/// 在任务内确认知识候选：以规范（norm）或共识（consensus）写入知识库，并清空候选
#[tauri::command]
pub(crate) fn task_knowledge_confirm(
    app: AppHandle,
    root: String,
    id: String,
    kind: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let emit_id = id.clone();
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let cand = t
        .knowledge_candidate
        .clone()
        .ok_or_else(|| "该任务没有待确认的知识候选".to_string())?;
    let kind = kind
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| {
            if cand.kind.trim().is_empty() {
                "norm".to_string()
            } else {
                cand.kind.clone()
            }
        });
    let sector_id = t
        .sectors
        .first()
        .cloned()
        .or_else(|| t.sector.clone())
        .filter(|s| !s.trim().is_empty());
    knowledge::confirm_from_task_sector(&root_p, &t.id, &cand.text, &kind, sector_id)?;
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.knowledge_candidate = None;
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    emit_task_changed(&app, &emit_root, "task_updated", Some(&emit_id));
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 在任务内忽略知识候选
#[tauri::command]
pub(crate) fn task_knowledge_dismiss(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let emit_id = id.clone();
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.knowledge_candidate = None;
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    emit_task_changed(&app, &emit_root, "task_updated", Some(&emit_id));
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

