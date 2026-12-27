/* 任务命令注册表：单条 / 批量 / 精简菜单与执行资格共用一份规则。
   任务页、协作组、板块详情、任务详情引用/关联、项目地图执行中任务、分支页历史条目共用。 */
import {
  canDispatchTask,
  canMarkComplete,
  dispatchBlockReason,
} from "./taskRules.js";
import { presetLabel } from "./presets.js";

/* 批量操作元信息：进度文案、确认弹窗标题与按钮 */
export const BATCH_OP_META = {
  dispatch: { label: "派发所选", batchTitle: "批量派发", progress: "派发", icon: "send", confirmLabel: "确认派发" },
  redispatch: { label: "重新派发所选", batchTitle: "批量重新派发", progress: "重新派发", icon: "restart_alt", confirmLabel: "确认重新派发" },
  cancel: { label: "取消执行", batchTitle: "批量取消执行", progress: "取消执行", icon: "stop_circle", confirmLabel: "确认取消" },
  merge: { label: "合并到主分支", batchTitle: "批量合并", progress: "合并", icon: "merge", confirmLabel: "确认合并" },
  commit: { label: "提交", batchTitle: "批量提交", progress: "提交", icon: "commit", confirmLabel: "确认提交" },
  complete: { label: "标记完成", batchTitle: "批量标记完成", progress: "标记完成", icon: "task_alt", confirmLabel: "确认标记完成" },
  preset: { label: "权限预设", batchTitle: "批量设置权限预设", progress: "设置权限预设", icon: "verified_user", confirmLabel: "确认设置" },
  archive: { label: "归档", batchTitle: "批量归档", progress: "归档", icon: "archive", confirmLabel: "确认归档" },
  unarchive: { label: "取消归档", batchTitle: "批量取消归档", progress: "取消归档", icon: "unarchive", confirmLabel: "确认取消归档" },
  delete: { label: "删除", batchTitle: "批量删除", progress: "删除", icon: "delete", confirmLabel: "确认删除", danger: true },
};

/* 各形态批量菜单主体操作顺序（复制编号与删除在 hub 里单独追加） */
export const TASK_BATCH_OPS = ["dispatch", "cancel", "merge", "commit", "complete", "preset", "archive", "unarchive"];
export const CONTRACT_BATCH_OPS = ["dispatch", "redispatch", "merge", "commit", "complete", "preset", "archive", "unarchive"];

function defaultCanEdit(t, busy) {
  if (!t || busy) return false;
  if (t.status === "running") return false;
  return !["merged", "completed"].includes(t.status);
}

function put(a, key, show, ok = true, reason = "") {
  a[key] = { show: !!show, ok: !!ok, reason: ok ? "" : reason || "" };
}

/* 单条操作适用性：{ show（菜单是否出现）, ok（当前能否执行）, reason（不能执行的原因） }
   variant: "task"（任务页 / 板块详情）| "contract"（协作组子任务） */
export function singleAvailability(variant, t, ctx = {}) {
  const agents = ctx.agents || [];
  const contracts = ctx.contracts || [];
  const busy = !!ctx.isBusy?.(t.id);
  const a = {};

  if (variant === "contract") {
    const canEdit = ctx.canEdit ? !!ctx.canEdit(t) : defaultCanEdit(t, busy);
    put(a, "edit", true, canEdit && !busy, canEdit ? "任务正在处理中" : "当前状态不可编辑子任务");
    const dReason = dispatchBlockReason(t, { agents, contracts, busy: false });
    const dOk = canDispatchTask(t, { agents, busy: false }) && !dReason;
    put(a, "dispatch", t.status === "draft", dOk && !busy, dOk ? "任务正在处理中" : dReason || "当前状态不可派发");
    put(a, "redispatch", ["failed", "terminated"].includes(t.status), !busy, "任务正在处理中");
    put(a, "merge", t.status === "review", !busy, "任务正在处理中");
    put(a, "commit", t.status === "review" && !!t.branch, !busy, "任务正在处理中");
    put(a, "complete", canMarkComplete(t.status), !busy, "任务正在处理中");
    put(a, "preset", true, true);
    put(a, "archive", !t.archived, !busy && t.status !== "running", t.status === "running" ? "执行中的任务不能归档" : "任务正在处理中");
    put(a, "unarchive", !!t.archived, !busy, "任务正在处理中");
    put(a, "delete", true, !busy, "任务正在处理中");
    return a;
  }

  put(a, "open", true);
  const canEdit = ctx.canEdit ? !!ctx.canEdit(t) : defaultCanEdit(t, busy);
  put(a, "edit", true, canEdit, busy ? "任务正在处理中" : t.status === "running" ? "执行中的任务不能编辑" : "当前状态不可编辑");
  const canD = canDispatchTask(t, { agents, busy });
  const block = dispatchBlockReason(t, { agents, contracts, busy });
  put(a, "dispatch", !["merged", "completed"].includes(t.status), canD && !block, block || (canD ? "" : "当前状态不可派发"));
  const resumeShow = ctx.resumeApplicable ? !!ctx.resumeApplicable(t) : false;
  const rOk = !!ctx.canResume?.(t) && !!ctx.canResumeAgent?.(t);
  put(a, "resume", resumeShow, rOk, ctx.resumeBlockReason?.(t) || (busy ? "任务正在处理中" : "当前不可继续会话"));
  const reShow = ctx.useRedispatchFallback ? !!ctx.useRedispatchFallback(t) : false;
  put(a, "redispatch", reShow, reShow && !!ctx.canRedispatch?.(t), busy ? "任务正在处理中" : "当前不可重新派发");
  put(a, "cancel", t.status === "running", t.status === "running");
  put(a, "merge", t.status === "review" && !!t.branch, !busy, "任务正在处理中");
  put(a, "commit", t.status === "review" && !!t.branch, !busy, "任务正在处理中");
  put(a, "complete", canMarkComplete(t.status), !busy, "任务正在处理中");
  put(a, "preset", true, true);
  put(a, "archive", !t.archived, t.status !== "running" && !busy, t.status === "running" ? "执行中的任务不能归档" : "任务正在处理中");
  put(a, "unarchive", !!t.archived, !busy, "任务正在处理中");
  put(a, "activity", true, !!t.session_id, "该任务没有会话记录");
  put(a, "copyId", true, true);
  put(a, "copyTitle", true, true);
  put(a, "copyBranch", !!t.branch, true);
  put(a, "multi", true, true);
  put(a, "delete", true, !busy, "任务正在处理中");
  return a;
}

/* 批量：每条任务对某个操作的资格 { ok, reason }。
   arg 仅用于 preset（目标预设 id，与当前一致时跳过）。 */
export function batchAvailability(variant, op, t, ctx = {}, arg = "") {
  const agents = ctx.agents || [];
  const contracts = ctx.contracts || [];
  const busy = !!ctx.isBusy?.(t.id);
  const yes = () => ({ ok: true, reason: "" });
  const no = (reason) => ({ ok: false, reason: reason || "不满足执行条件" });

  switch (op) {
    case "dispatch": {
      if (variant === "contract") {
        if (t.status !== "draft") return no("只有草稿子任务可以派发");
        if (busy) return no("子任务正在处理中");
        const why = dispatchBlockReason(t, { agents, contracts, busy: false });
        if (!canDispatchTask(t, { agents, busy: false }) || why) return no(why || "当前状态不可派发");
        return yes();
      }
      if (busy) return no("任务正在处理中");
      const why = dispatchBlockReason(t, { agents, contracts, busy });
      if (!canDispatchTask(t, { agents, busy }) || why) return no(why || "当前状态不可派发");
      return yes();
    }
    case "redispatch": {
      if (!["failed", "terminated"].includes(t.status)) return no("只有失败或已终止的子任务可以重新派发");
      if (busy) return no("子任务正在处理中");
      return yes();
    }
    case "cancel":
      return t.status === "running" ? yes() : no("只有执行中的任务可以取消");
    case "merge":
      if (t.status !== "review") return no("只有待审查的任务可以合并");
      if (!t.branch) return no("任务没有分支");
      if (busy) return no("任务正在处理中");
      return yes();
    case "commit":
      if (t.status !== "review") return no("只有待审查的任务可以提交");
      if (!t.branch) return no("任务没有分支");
      if (busy) return no("任务正在处理中");
      return yes();
    case "complete":
      if (!canMarkComplete(t.status)) return no("当前状态不需要手动标记完成");
      if (busy) return no("任务正在处理中");
      return yes();
    case "preset":
      if (arg && (t.permission_preset || "supervised") === arg) return no(`已是「${presetLabel(arg)}」预设`);
      return yes();
    case "archive":
      if (t.archived) return no("任务已归档");
      if (t.status === "running") return no("执行中的任务不能归档");
      if (busy) return no("任务正在处理中");
      return yes();
    case "unarchive":
      if (!t.archived) return no("任务未归档");
      if (busy) return no("任务正在处理中");
      return yes();
    case "delete":
      if (busy) return no("任务正在处理中");
      return yes();
    default:
      return no("不支持的操作");
  }
}

/* 组装菜单分组：滤掉空组，非首组第一项带分隔线 */
export function assembleGroups(groups) {
  const out = [];
  for (const g of groups) {
    const list = (g || []).filter(Boolean);
    if (!list.length) continue;
    list.forEach((it, i) => {
      out.push({ ...it, dividerBefore: out.length > 0 && i === 0 ? true : !!it.dividerBefore });
    });
  }
  return out;
}