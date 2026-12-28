/* Agent 接入检查点纯逻辑：状态色 / 图标 / 修复动作归一化。
   不依赖 Vue、不 import 组件，可被 node --test 直接 import。
   数据结构来自 list_agents 新增的 checkpoints 字段（契约第 9 节）：
   [{ id, label, status: pass|fail|unknown, detail, fix: { label, action } }] */

/** 检查点状态 → M3E 状态胶囊色调 */
export const CHECKPOINT_TONE = {
  pass: "ok",
  fail: "bad",
  unknown: "neutral",
};

/** 检查点状态 → 图标 */
export function checkpointIcon(status) {
  if (status === "pass") return "check_circle";
  if (status === "fail") return "cancel";
  return "help";
}

/** 检查点状态 → 兜底文案（detail 为空时展示） */
export function checkpointStatusText(status) {
  if (status === "pass") return "已通过";
  if (status === "fail") return "未通过";
  return "暂无记录";
}

/** 可触发修复动作的 action 集合；install / none 不展示按钮 */
export const FIXABLE_ACTIONS = new Set(["rescan", "check", "models", "task"]);

/**
 * 归一化修复动作。
 * @param {object} checkpoint 检查点对象
 * @returns {{ label: string, action: string } | null} 无可用修复动作时返回 null
 */
export function checkpointFix(checkpoint) {
  const fix = checkpoint?.fix || {};
  const action = String(fix.action || "none");
  if (!FIXABLE_ACTIONS.has(action)) return null;
  return { label: fix.label || "修复", action };
}

/** 归一化后端返回的检查点列表：缺字段补默认值，非法状态归为 unknown */
export function normalizeCheckpoints(raw) {
  if (!Array.isArray(raw)) return [];
  return raw.map((cp) => {
    const status = ["pass", "fail", "unknown"].includes(cp?.status) ? cp.status : "unknown";
    return {
      id: String(cp?.id || ""),
      label: String(cp?.label || ""),
      status,
      detail: String(cp?.detail || ""),
      fix: cp?.fix || { label: "", action: "none" },
    };
  });
}
