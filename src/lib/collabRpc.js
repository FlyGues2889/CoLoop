/* 多 Agent 轻量模式 RPC 封装：对比批次 / 候选索引 / 晋升 / 整批终止。
   命令名与共享契约第 5 节对齐；走 tauri.js 门面（本地服务 WS RPC），参数键沿用前端 camelCase 惯例。 */

import { invoke } from "./tauri.js";

const SHORT_TIMEOUT_MS = 30_000;

function withTimeout(promise, ms = SHORT_TIMEOUT_MS, message = "请求超时，请重试") {
  let timer = null;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(message)), ms);
  });
  return Promise.race([Promise.resolve(promise), timeout]).finally(() => {
    if (timer) clearTimeout(timer);
  });
}

/**
 * 创建对比批次：为每位成员生成一个候选任务（独立分支 / worktree，共享任务书 / 板块 / 验收）。
 * @param {string} root 项目根目录
 * @param {object} task 任务书字段（buildDraftTask 归一后的对象）
 * @param {Array} members [{ agent, model, thought_level, thought_config_id }]
 * @param {boolean} dispatch true 并发派发候选，false 仅建草稿
 */
export function collabBatch(root, task, members, dispatch) {
  return withTimeout(invoke("collab_batch", { root, task, members, dispatch }));
}

/** 读取全部对比批次及候选任务（含 settlement / agent / model） */
export function collabIndex(root) {
  return withTimeout(invoke("collab_index", { root }));
}

/** 晋升候选为主任务：其余候选终止并清理 worktree */
export function collabPromote(root, taskId) {
  return withTimeout(invoke("collab_promote", { root, taskId }), SHORT_TIMEOUT_MS, "晋升候选超时，请刷新确认");
}

/** 整批终止：终止未结束候选并清理 worktree */
export function collabBatchCancel(root, batchId) {
  return withTimeout(invoke("collab_batch_cancel", { root, batchId }), SHORT_TIMEOUT_MS, "终止批次超时，请刷新确认");
}
