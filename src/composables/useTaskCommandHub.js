import { unref } from "vue";
import { invokeSafe, TASK_PREP_TIMEOUT_MS } from "./useTaskActions.js";
import { useBatchRunner } from "./useBatchRunner.js";
import { openContextMenu } from "./useContextMenu.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { dispatchActionOf } from "../lib/taskRules.js";
import { PERMISSION_PRESETS, presetLabel, presetHint } from "../lib/presets.js";
import { BATCH_OP_META, TASK_BATCH_OPS, CONTRACT_BATCH_OPS, singleAvailability, batchAvailability, assembleGroups } from "../lib/taskCommands.js";
import { CANCEL_NOTICE } from "../lib/settlement.js";

/* 任务命令中枢（每个列表页一份）：单条 / 批量 / 精简菜单 + 执行资格 + 批量执行计划。
   - 资格判定统一走 taskCommands（与详情页按钮共用 taskRules）
   - 单条动作复用页面已有回调（openTask / editTask / askDispatch / askResume / askRedispatch）
   - 批量：快照重算资格 → merge 前置 branch_merge_plan 预检与门禁确认 → BatchConfirmDialog → useBatchRunner
   - 所有写操作成功后按页面提供的 applyTaskList / applyTaskPatch / onDeleted 回写状态 */
export function useTaskCommandHub(options = {}) {
  const {
    variant = "task",
    root,
    tasks,
    agents = () => [],
    contracts = () => [],
    titleOf = (t) => t?.title || t?.id || "",
    statusOf = () => null,
    actions = null,
    mergeFlow = null,
    isBusy: isBusyOpt = null,
    applyTaskList = () => {},
    applyTaskPatch = () => {},
    setPreset = null,
    openTask = () => {},
    openActivity = () => {},
    editTask = () => {},
    askDispatch = () => {},
    askResume = () => {},
    askRedispatch = () => {},
    enterSelection = () => {},
    deleteSingle = null,
    onDeleted = () => {},
    resumeApplicable = () => false,
    canResume = () => false,
    canResumeAgent = () => false,
    resumeBlockReason = () => "",
    canRedispatch = () => false,
    useRedispatchFallback = () => false,
    canEdit = null,
    redispatchDirect = null,
    archiveTasks = null,
    deleteTasksRaw = null,
    copyText = defaultCopy,
  } = options;

  const read = (v) => (typeof v === "function" ? v() : unref(v));
  const rootOf = () => String(read(root) || "");
  const tasksOf = () => read(tasks) || [];
  const agentsOf = () => read(agents) || [];
  const contractsOf = () => read(contracts) || [];
  const runner = useBatchRunner({ rootOf, titleOf });

  function taskOf(id) {
    if (id == null) return null;
    return tasksOf().find((t) => t.id === id) || null;
  }

  function isBusy(id) {
    if (isBusyOpt) return !!isBusyOpt(id);
    return !!actions?.taskBusy?.(id);
  }

  function ruleCtx() {
    return {
      agents: agentsOf(),
      contracts: contractsOf(),
      isBusy,
      canEdit,
      resumeApplicable,
      canResume,
      canResumeAgent,
      resumeBlockReason,
      canRedispatch,
      useRedispatchFallback,
    };
  }

  async function defaultCopy(text, label) {
    const val = String(text ?? "");
    if (!val) return;
    try {
      if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(val);
      else throw new Error("clipboard unavailable");
      showSnackbar(`已复制${label || ""}`);
    } catch (_) {
      showError("复制失败，请手动复制");
    }
  }

  async function runPresetRaw(id, preset) {
    if (!setPreset) {
      showError("当前页面不支持设置权限预设");
      return null;
    }
    const updated = await setPreset(id, preset);
    if (updated) {
      applyTaskPatch(id, updated);
      showSnackbar(`已设置权限预设：${presetLabel(preset)}`);
    }
    return updated || null;
  }

  function presetChildrenSingle(t) {
    const busy = isBusy(t.id);
    const cur = t.permission_preset || "supervised";
    return PERMISSION_PRESETS.map((p) => {
      const same = cur === p.id;
      const disabled = busy || same;
      return {
        key: `preset-${p.id}`,
        icon: p.icon,
        label: same ? `${p.label}（当前）` : p.label,
        hint: disabled ? (same ? "已是当前预设" : "任务正在处理中") : presetHint(p.id),
        disabled,
        onSelect: disabled ? undefined : () => { runPresetRaw(t.id, p.id); },
      };
    });
  }

  function mi(key, icon, label, onSelect, av, extra = {}) {
    const disabled = av ? !av.ok : false;
    return {
      key,
      icon,
      label,
      disabled,
      hint: disabled ? av?.reason || extra.hint || "" : extra.hint || "",
      danger: !!extra.danger,
      dividerBefore: !!extra.dividerBefore,
      children: extra.children && extra.children.length ? extra.children : undefined,
      onSelect: disabled ? undefined : onSelect,
    };
  }

  /* ---------- 单条操作 ---------- */

  async function runOpArchive(t, archived) {
    if (!t) return;
    try {
      if (archiveTasks) {
        const ok = await archiveTasks([t.id], archived);
        if (ok === false) return;
      } else {
        const list = await invokeSafe("task_archive", { root: rootOf(), ids: [t.id], archived }, TASK_PREP_TIMEOUT_MS, "归档请求超时，请重试");
        applyTaskList(list);
        showSnackbar(archived ? "已归档 1 个任务" : "已取消归档 1 个任务");
      }
    } catch (e) {
      showError(e);
    }
  }

  async function runOpCommit(t) {
    if (!t || !actions?.commit) return;
    const ok = await actions.commit(taskOf(t.id) || t);
    if (ok === false) showError("提交失败");
  }

  async function runOpComplete(t) {
    if (!t || !actions?.markComplete) return;
    const ok = await actions.markComplete(taskOf(t.id) || t);
    if (ok === false) showError("标记完成失败");
  }

  async function runOpCancel(t) {
    if (!t || !actions?.cancel) return;
    const ok = await actions.cancel(taskOf(t.id) || t);
    if (ok === false) showError("取消请求失败");
  }

  async function runSingleRedispatch(t) {
    if (!t) return;
    const fresh = taskOf(t.id) || t;
    if (redispatchDirect) { await redispatchDirect(fresh); return; }
    if (actions?.startRedispatch) {
      const ok = await actions.startRedispatch(fresh, "", { agent: fresh.agent || "" });
      if (ok === false) showError("重新派发失败");
    }
  }

  async function runSingleMerge(t) {
    if (!t) return;
    const fresh = taskOf(t.id) || t;
    if (mergeFlow?.merge) { await mergeFlow.merge(fresh); return; }
    if (actions?.merge) await actions.merge(fresh, null, {});
  }

  function askDelete(t) {
    if (!t) return;
    if (deleteSingle) { deleteSingle(taskOf(t.id) || t); return; }
    runBatch("delete", [t]);
  }

  function singleItems(t) {
    if (!t) return [];
    const av = singleAvailability(variant, t, ruleCtx());
    const groups = [];

    if (variant === "contract") {
      groups.push([
        mi("open", "open_in_new", "打开到任务页", () => openTask(t)),
      ]);
      groups.push([
        mi("edit", "edit", "编辑子任务", () => editTask(t), av.edit),
        mi("dispatch", "send", "派发", () => askDispatch(t), av.dispatch),
        av.redispatch.show ? mi("redispatch", "restart_alt", "重新派发", () => runSingleRedispatch(t), av.redispatch) : null,
      ]);
      groups.push([
        av.merge.show ? mi("merge", "merge", "合并", () => runSingleMerge(t), av.merge) : null,
        av.commit.show ? mi("commit", "commit", "提交", () => runOpCommit(t), av.commit) : null,
        av.complete.show ? mi("complete", "task_alt", "标记完成", () => runOpComplete(t), av.complete) : null,
      ]);
      groups.push([
        mi("preset", "verified_user", "权限预设", null, av.preset, { children: presetChildrenSingle(t) }),
        av.archive.show ? mi("archive", "archive", "归档", () => runOpArchive(t, true), av.archive) : null,
        av.unarchive.show ? mi("unarchive", "unarchive", "取消归档", () => runOpArchive(t, false), av.unarchive) : null,
      ]);
      groups.push([
        mi("copyId", "content_copy", "复制编号", () => copyText(t.id, "编号")),
        mi("copyTitle", "content_copy", "复制标题", () => copyText(titleOf(t), "标题")),
      ]);
      groups.push([mi("delete", "delete", "删除", () => askDelete(t), av.delete, { danger: true })]);
      return assembleGroups(groups);
    }

    const dAct = dispatchActionOf(t);
    groups.push([
      mi("open", "open_in_new", "打开详情", () => openTask(t)),
      mi("edit", "edit", "编辑", () => editTask(t), av.edit),
    ]);
    groups.push([
      mi("dispatch", dAct.icon, dAct.label, () => askDispatch(t), av.dispatch),
      av.resume.show ? mi("resume", "resume", "继续会话…", () => askResume(t), av.resume) : null,
      av.redispatch.show ? mi("redispatch", "restart_alt", "重新派发…", () => askRedispatch(t), av.redispatch) : null,
    ]);
    groups.push([
      av.cancel.show ? mi("cancel", "stop_circle", "取消执行", () => runOpCancel(t), av.cancel) : null,
      av.merge.show ? mi("merge", "merge", "合并到主分支", () => runSingleMerge(t), av.merge) : null,
      av.commit.show ? mi("commit", "commit", "提交", () => runOpCommit(t), av.commit) : null,
      av.complete.show ? mi("complete", "task_alt", "标记完成", () => runOpComplete(t), av.complete) : null,
    ]);
    groups.push([
      mi("preset", "verified_user", "权限预设", null, av.preset, { children: presetChildrenSingle(t) }),
      av.archive.show ? mi("archive", "archive", "归档", () => runOpArchive(t, true), av.archive) : null,
      av.unarchive.show ? mi("unarchive", "unarchive", "取消归档", () => runOpArchive(t, false), av.unarchive) : null,
      mi("activity", "history", "查看活动", () => openActivity(t), av.activity),
    ]);
    groups.push([
      mi("copyId", "content_copy", "复制编号", () => copyText(t.id, "编号")),
      mi("copyTitle", "content_copy", "复制标题", () => copyText(titleOf(t), "标题")),
      av.copyBranch.show ? mi("copyBranch", "content_copy", "复制分支名", () => copyText(t.branch, "分支名")) : null,
    ]);
    groups.push([mi("multi", "checklist", "多选…", () => enterSelection(t))]);
    groups.push([mi("delete", "delete", "删除", () => askDelete(t), av.delete, { danger: true })]);
    return assembleGroups(groups);
  }

  /* ---------- 批量菜单 ---------- */

  function batchItems(targets) {
    const list = (targets || []).filter(Boolean);
    const ctx = ruleCtx();
    const countOk = (op, arg = "") => list.filter((t) => batchAvailability(variant, op, t, ctx, arg).ok).length;

    function bmi(op, arg = "") {
      const meta = BATCH_OP_META[op];
      const n = countOk(op, arg);
      const disabled = n === 0;
      return {
        key: op,
        icon: meta.icon,
        label: meta.label,
        disabled,
        hint: disabled ? "所选任务均不满足执行条件" : `可执行 ${n} 个`,
        danger: !!meta.danger,
        onSelect: disabled ? undefined : () => { runBatch(op, list, arg); },
      };
    }

    const header = { key: "__header", label: `已选 ${list.length} 项`, disabled: true, header: true };
    const order = variant === "contract" ? CONTRACT_BATCH_OPS : TASK_BATCH_OPS;
    const g1 = [];
    for (const k of ["dispatch", "redispatch", "cancel", "merge", "commit", "complete"]) {
      if (order.includes(k)) g1.push(bmi(k));
    }
    const presetKids = PERMISSION_PRESETS.map((p) => {
      const n = countOk("preset", p.id);
      const disabled = n === 0;
      return {
        key: `preset-${p.id}`,
        icon: p.icon,
        label: p.label,
        hint: disabled ? "所选任务已是该预设" : presetHint(p.id),
        disabled,
        onSelect: disabled ? undefined : () => { runBatch("preset", list, p.id); },
      };
    });
    const presetAllDisabled = presetKids.every((c) => c.disabled);
    const presetItem = {
      key: "preset",
      icon: "verified_user",
      label: "权限预设",
      hint: presetAllDisabled ? "所选任务的权限预设已一致" : "",
      disabled: presetAllDisabled,
      children: presetKids,
    };
    const g2 = [presetItem, bmi("archive"), bmi("unarchive")];
    const g3 = [{
      key: "copyId",
      icon: "content_copy",
      label: "复制编号",
      hint: "多行分隔",
      onSelect: () => copyText(list.map((t) => t.id).join("\n"), "编号"),
    }];
    const g4 = [bmi("delete")];
    const body = assembleGroups([g1, g2, g3, g4]);
    return [header, ...body];
  }

  /* ---------- 精简菜单（只读/混合位置共用同一份定义） ---------- */

  function compactItems(kind, t) {
    if (!t) return [];
    const av = singleAvailability(variant, t, ruleCtx());
    const groups = [];

    if (kind === "running") {
      groups.push([mi("open", "open_in_new", "打开任务", () => openTask(t))]);
      groups.push([
        mi("activity", "history", "查看活动", () => openActivity(t), av.activity),
        av.cancel.show ? mi("cancel", "stop_circle", "取消执行", () => runOpCancel(t), av.cancel) : null,
      ]);
      groups.push([mi("copyId", "content_copy", "复制编号", () => copyText(t.id, "编号"))]);
      return assembleGroups(groups);
    }

    // ref / branch：打开任务、主派发动作、取消执行、合并、提交、标记完成、归档、复制编号（ref 另有复制标题）
    const dAct = dispatchActionOf(t);
    groups.push([mi("open", "open_in_new", "打开任务", () => openTask(t))]);
    if (av.dispatch.show) {
      groups.push([mi("dispatch", dAct.icon, dAct.label, () => askDispatch(t), av.dispatch)]);
    }
    const mid = [];
    if (av.cancel.show) mid.push(mi("cancel", "stop_circle", "取消执行", () => runOpCancel(t), av.cancel));
    if (av.merge.show) mid.push(mi("merge", "merge", "合并到主分支", () => runSingleMerge(t), av.merge));
    if (av.commit.show) mid.push(mi("commit", "commit", "提交", () => runOpCommit(t), av.commit));
    if (av.complete.show) mid.push(mi("complete", "task_alt", "标记完成", () => runOpComplete(t), av.complete));
    if (mid.length) groups.push(mid);
    const arch = [];
    if (av.archive.show) arch.push(mi("archive", "archive", "归档", () => runOpArchive(t, true), av.archive));
    if (av.unarchive.show) arch.push(mi("unarchive", "unarchive", "取消归档", () => runOpArchive(t, false), av.unarchive));
    if (arch.length) groups.push(arch);
    const copy = [mi("copyId", "content_copy", "复制编号", () => copyText(t.id, "编号"))];
    if (kind === "ref") copy.push(mi("copyTitle", "content_copy", "复制标题", () => copyText(titleOf(t), "标题")));
    groups.push(copy);
    return assembleGroups(groups);
  }

  function singleMenu(eventOrEl, t) {
    openContextMenu(eventOrEl, singleItems(t));
  }

  function batchMenu(eventOrEl, targets) {
    openContextMenu(eventOrEl, batchItems(targets));
  }

  function compactMenu(eventOrEl, kind, t) {
    openContextMenu(eventOrEl, compactItems(kind, t));
  }

  /* ---------- 批量执行 ---------- */

  async function mergePrecheck(t, root) {
    try {
      const plan = await invokeSafe("branch_merge_plan", { root, branch: t.branch }, TASK_PREP_TIMEOUT_MS, "合并预检超时，请重试");
      if ((plan?.conflicts || []).length || plan?.conflict_message) {
        const files = plan?.conflicts || [];
        return {
          skip: true,
          reason: `存在冲突：${plan?.conflict_message || "合并预检未通过"}${files.length ? `（${files.slice(0, 4).join("、")}${files.length > 4 ? ` 等 ${files.length} 个文件` : ""}）` : ""}`,
        };
      }
      if ((plan?.overlap || []).length) {
        const files = plan.overlap || [];
        return {
          skip: true,
          reason: `主工作区未提交改动与分支重叠：${files.slice(0, 4).join("、")}${files.length > 4 ? ` 等 ${files.length} 个文件` : ""}`,
        };
      }
      return { skip: false };
    } catch (e) {
      return { skip: true, reason: String(e?.message || e || "合并预检失败") };
    }
  }

  async function gateConfigured(root) {
    try {
      const c = await invokeSafe("gate_config_get", { root }, 15000, "读取测试门禁配置超时");
      return !!(String(c?.test_command || "").trim() || String(c?.lint_command || "").trim());
    } catch (_) {
      return false;
    }
  }

  function batchHint(op, t, arg) {
    if (op === "preset") {
      return `当前：${presetLabel(t.permission_preset || "supervised")} → ${presetLabel(arg)}`;
    }
    const label = statusOf(t)?.label || t.status || "";
    return `${t.agent || "—"}${label ? ` · ${label}` : ""}`;
  }

  function buildPlan({ op, arg, runnable, skipped, warnings, gateUnconfigured, root }) {
    const meta = BATCH_OP_META[op] || { batchTitle: "批量操作", progress: "处理", icon: "bolt", confirmLabel: "确认" };
    const execCount = runnable.length;
    const summary = execCount
      ? `将执行 ${execCount} 个${skipped.length ? `，跳过 ${skipped.length} 个` : ""}`
      : `没有可执行的任务${skipped.length ? `，将跳过 ${skipped.length} 个` : ""}`;
    const desc = op === "delete"
      ? "删除后不可恢复：已归档任务将被彻底删除；未归档任务将从任务列表中移除。"
      : op === "cancel"
        ? CANCEL_NOTICE
        : op === "merge"
          ? "按队列逐个合并到主分支；冲突或与主工作区未提交改动重叠的任务会自动跳过。"
          : op === "dispatch" || op === "redispatch"
            ? "逐个按各任务当前应执行的派发动作执行（评估 / 批准开工 / 派发 / 重新派发）；不满足条件的自动跳过。"
            : "";
    const plan = {
      op,
      arg: arg || "",
      title: meta.batchTitle,
      confirmLabel: meta.confirmLabel,
      icon: meta.icon,
      danger: !!meta.danger,
      desc,
      summary,
      warnings: warnings || [],
      runnable,
      skipped,
      progressLabel: meta.progress,
      summaryTitle: (c) => {
        const parts = [];
        if (c.ok) parts.push(`已${meta.progress} ${c.ok} 个`);
        if (c.skipped) parts.push(`跳过 ${c.skipped} 个`);
        if (c.failed) parts.push(`失败 ${c.failed} 个`);
        return parts.length ? parts.join("，") : `${meta.batchTitle}完成`;
      },
    };

    if (op === "archive" || op === "unarchive") {
      const archived = op === "archive";
      plan.executeAll = async (list, report) => {
        try {
          if (archiveTasks) {
            const ok = await archiveTasks(list.map((t) => t.id), archived);
            list.forEach((t) => report(t, ok === false ? { ok: false, reason: "归档失败" } : { ok: true }));
          } else {
            const res = await invokeSafe("task_archive", { root, ids: list.map((t) => t.id), archived }, TASK_PREP_TIMEOUT_MS, "归档请求超时，请重试");
            applyTaskList(res);
            list.forEach((t) => report(t, { ok: true }));
          }
        } catch (e) {
          const reason = String(e?.message || e || "操作失败");
          list.forEach((t) => report(t, { ok: false, reason }));
        }
      };
      return plan;
    }

    if (op === "delete") {
      plan.executeAll = async (list, report) => {
        if (deleteTasksRaw) {
          try {
            const failures = (await deleteTasksRaw(list)) || [];
            const failMap = new Map(failures.map((f) => [f.task?.id || f.id, f.reason || "删除失败"]));
            list.forEach((t) => report(t, failMap.has(t.id) ? { ok: false, reason: failMap.get(t.id) } : { ok: true }));
          } catch (e) {
            const reason = String(e?.message || e || "删除失败");
            list.forEach((t) => report(t, { ok: false, reason }));
          }
          return;
        }
        const archivedList = list.filter((t) => t.archived);
        const activeList = list.filter((t) => !t.archived);
        if (archivedList.length) {
          try {
            const res = await invokeSafe("task_delete_many", { root, ids: archivedList.map((t) => t.id) }, TASK_PREP_TIMEOUT_MS, "删除请求超时，请重试");
            applyTaskList(res);
            archivedList.forEach((t) => { report(t, { ok: true }); onDeleted(t); });
          } catch (e) {
            const reason = String(e?.message || e || "删除失败");
            archivedList.forEach((t) => report(t, { ok: false, reason }));
          }
        }
        for (const t of activeList) {
          try {
            const res = await invokeSafe("task_delete", { root, id: t.id }, TASK_PREP_TIMEOUT_MS, "删除请求超时，请重试");
            applyTaskList(res);
            report(t, { ok: true });
            onDeleted(t);
          } catch (e) {
            report(t, { ok: false, reason: String(e?.message || e || "删除失败") });
          }
        }
      };
      return plan;
    }

    if (op === "preset") {
      plan.concurrency = 3;
      plan.execute = async (t) => {
        const fresh = taskOf(t.id) || t;
        const updated = await runPresetRaw(fresh.id, arg);
        return updated ? { ok: true } : { ok: false, reason: "设置失败" };
      };
      return plan;
    }

    if (op === "dispatch") {
      plan.concurrency = 3;
      plan.execute = async (t) => {
        const fresh = taskOf(t.id) || t;
        if (!actions?.confirmDispatch) return { ok: false, reason: "当前页面不支持派发" };
        const ok = await actions.confirmDispatch(fresh);
        return ok === false ? { ok: false, reason: "派发未成功" } : { ok: true };
      };
      return plan;
    }

    if (op === "redispatch") {
      plan.concurrency = 3;
      plan.execute = async (t) => {
        const fresh = taskOf(t.id) || t;
        let ok = true;
        if (redispatchDirect) ok = await redispatchDirect(fresh);
        else if (actions?.startRedispatch) ok = await actions.startRedispatch(fresh, "", { agent: fresh.agent || "" });
        else return { ok: false, reason: "当前页面不支持重新派发" };
        return ok === false ? { ok: false, reason: "重新派发失败" } : { ok: true };
      };
      return plan;
    }

    if (op === "cancel") {
      plan.execute = async (t) => {
        if (!actions?.cancel) return { ok: false, reason: "当前页面不支持取消执行" };
        const ok = await actions.cancel(taskOf(t.id) || t);
        return ok === false ? { ok: false, reason: "取消请求失败" } : { ok: true };
      };
      return plan;
    }

    if (op === "merge") {
      plan.execute = async (t) => {
        if (!actions?.merge) return { ok: false, reason: "当前页面不支持合并" };
        const fresh = taskOf(t.id) || t;
        const opt = gateUnconfigured ? { allow_unconfigured_gate: true } : null;
        const ok = await actions.merge(fresh, opt, {});
        return ok ? { ok: true } : { ok: false, reason: "合并失败" };
      };
      return plan;
    }

    if (op === "commit") {
      plan.execute = async (t) => {
        if (!actions?.commit) return { ok: false, reason: "当前页面不支持提交" };
        const ok = await actions.commit(taskOf(t.id) || t);
        return ok === false ? { ok: false, reason: "提交失败" } : { ok: true };
      };
      return plan;
    }

    if (op === "complete") {
      plan.execute = async (t) => {
        if (!actions?.markComplete) return { ok: false, reason: "当前页面不支持标记完成" };
        const ok = await actions.markComplete(taskOf(t.id) || t);
        return ok === false ? { ok: false, reason: "标记完成失败" } : { ok: true };
      };
      return plan;
    }

    plan.executeAll = async (list, report) => {
      const reason = "不支持的操作";
      list.forEach((t) => report(t, { ok: false, reason }));
    };
    return plan;
  }

  async function runBatch(op, targets, arg = "") {
    const list = (Array.isArray(targets) ? targets : [targets]).filter(Boolean);
    if (!list.length || runner.running) return;
    const root = rootOf();
    const ctx = ruleCtx();
    const runnable = [];
    const skipped = [];
    for (const t of list) {
      const av = batchAvailability(variant, op, t, ctx, arg);
      if (av.ok) runnable.push({ task: t, hint: batchHint(op, t, arg) });
      else skipped.push({ task: t, reason: av.reason });
    }
    const warnings = [];
    let gateUnconfigured = false;
    if (op === "merge" && runnable.length) {
      gateUnconfigured = !(await gateConfigured(root));
      if (gateUnconfigured) warnings.push("未配置测试门禁（test_command / lint_command）：确认后将按「未配置门禁」继续合并。");
      const kept = [];
      for (const r of runnable) {
        const pre = await mergePrecheck(r.task, root);
        if (pre.skip) skipped.push({ task: r.task, reason: pre.reason });
        else kept.push(r);
      }
      runnable.length = 0;
      runnable.push(...kept);
    }
    const plan = buildPlan({ op, arg, runnable, skipped, warnings, gateUnconfigured, root });
    runner.ask(plan);
  }

  function invalidate() {
    runner.invalidate();
  }

  return {
    variant,
    runner,
    rootOf,
    taskOf,
    titleOf,
    singleItems,
    batchItems,
    compactItems,
    singleMenu,
    batchMenu,
    compactMenu,
    runBatch,
    runOpArchive,
    runOpCommit,
    runOpComplete,
    runOpCancel,
    runSingleMerge,
    runSingleRedispatch,
    invalidate,
  };
}