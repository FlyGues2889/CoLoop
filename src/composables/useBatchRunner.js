import { reactive, ref, shallowRef } from "vue";

/* 批量执行状态机（每个命令 hub 一份）：
   ask(plan) → 确认弹窗 → confirmRun() → 执行（串行 / 有限并发 / 原生批量） → 进度 → 结果与明细。
   token 失效：切项目 / 切范围 / 卸载时调用 invalidate()，旧回调不再写入状态。 */
export function useBatchRunner({ rootOf = () => "", titleOf = (t) => t?.title || t?.id || "" } = {}) {
  const confirm = shallowRef(null);
  const running = ref(false);
  const progress = shallowRef(null);
  const result = shallowRef(null);
  let token = 0;

  function ask(plan) {
    if (!plan) return;
    confirm.value = plan;
  }

  function cancelAsk() {
    confirm.value = null;
  }

  function clearResult() {
    result.value = null;
    if (!running.value) progress.value = null;
  }

  function invalidate() {
    token += 1;
    confirm.value = null;
    running.value = false;
    progress.value = null;
    result.value = null;
  }

  async function confirmRun() {
    const plan = confirm.value;
    if (!plan || running.value) return;
    confirm.value = null;
    const my = ++token;
    const root = rootOf();
    running.value = true;
    result.value = null;

    /* hub 传入的 runnable 是 { task, hint } 包装项（确认弹窗要展示 hint）；执行层统一解包成任务对象，
       否则 plan.execute / executeAll 拿到的是包装项，t.id 为 undefined，逐条命令会报「缺少参数 id」。 */
    const runnable = (plan.runnable || []).map((x) => (x && typeof x === "object" && x.task ? x.task : x));
    const total = runnable.length;
    const preSkipped = (plan.skipped || []).map((x) => ({
      id: x.task?.id,
      title: titleOf(x.task),
      agent: x.task?.agent || "",
      outcome: "skipped",
      reason: x.reason || "",
    }));
    const settled = [];
    const alive = () => my === token && rootOf() === root;
    const label = plan.progressLabel || plan.title || "";
    progress.value = { op: plan.op, label, done: 0, total, failed: 0 };

    const record = (task, res) => {
      if (!alive()) return;
      const outcome = res?.ok ? "ok" : res?.skipped ? "skipped" : "failed";
      settled.push({
        id: task?.id,
        title: titleOf(task),
        agent: task?.agent || "",
        outcome,
        reason: res?.reason || "",
      });
      progress.value = {
        op: plan.op,
        label,
        done: settled.length,
        total,
        failed: settled.filter((x) => x.outcome === "failed").length,
      };
    };

    try {
      if (typeof plan.executeAll === "function") {
        await plan.executeAll(runnable, record, { root, alive });
      } else {
        const concurrency = Math.max(1, Number(plan.concurrency) || 1);
        let idx = 0;
        const worker = async () => {
          while (alive()) {
            const i = idx++;
            if (i >= runnable.length) break;
            const task = runnable[i];
            let res;
            try {
              res = (await plan.execute(task)) || { ok: true };
            } catch (e) {
              res = { ok: false, reason: String(e?.message || e || "执行失败") };
            }
            record(task, res);
          }
        };
        const n = Math.min(concurrency, runnable.length);
        await Promise.all(Array.from({ length: n }, () => worker()));
      }
    } catch (e) {
      // 兜底：未报告的任务按失败补齐，避免停在“执行中”
      if (alive()) {
        const reported = new Set(settled.map((x) => x.id));
        for (const t of runnable) {
          if (!reported.has(t.id)) record(t, { ok: false, reason: String(e?.message || e || "执行失败") });
        }
      }
    }

    if (!alive()) return;
    running.value = false;

    const okItems = settled.filter((x) => x.outcome === "ok");
    const runSkipped = settled.filter((x) => x.outcome === "skipped");
    const failItems = settled.filter((x) => x.outcome === "failed");
    const counts = {
      ok: okItems.length,
      skipped: preSkipped.length + runSkipped.length,
      failed: failItems.length,
      total: total + preSkipped.length,
    };
    const tone = counts.failed ? (counts.ok ? "warn" : "bad") : "ok";
    const title = typeof plan.summaryTitle === "function"
      ? plan.summaryTitle(counts)
      : [`已处理 ${counts.ok} 个`, counts.skipped ? `跳过 ${counts.skipped} 个` : "", counts.failed ? `失败 ${counts.failed} 个` : ""]
          .filter(Boolean)
          .join("，");
    result.value = {
      op: plan.op,
      arg: plan.arg || "",
      tone,
      title,
      ok: counts.ok,
      skipped: counts.skipped,
      failed: counts.failed,
      total: counts.total,
      items: [...okItems, ...runSkipped, ...preSkipped, ...failItems],
    };
    progress.value = { op: plan.op, label, done: total, total, failed: counts.failed };
  }

  return reactive({
    confirm,
    running,
    progress,
    result,
    ask,
    cancelAsk,
    confirmRun,
    clearResult,
    invalidate,
  });
}