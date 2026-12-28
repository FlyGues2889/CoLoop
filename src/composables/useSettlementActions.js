import { ref } from "vue";
import { showError, showSnackbar } from "./useSnackbar.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";

/* 收尾结算操作：重试安全集合内的 failed 步骤、人工确认外部副作用已生效。
   成功后把后端返回的最新 settlement 回写到列表任务，再安静同步一次项目。 */
export function useSettlementActions({ proj, tasks, setTasks, sync }) {
  /* 按任务 id 记录的操作中状态：{ [id]: "retry" | "confirm" } */
  const acting = ref({});

  function mark(id, kind, on) {
    if (!id) return;
    if (on) {
      acting.value = { ...acting.value, [id]: kind };
    } else if (acting.value[id] === kind) {
      const next = { ...acting.value };
      delete next[id];
      acting.value = next;
    }
  }

  function applySettlement(id, settlement) {
    if (!Array.isArray(tasks.value)) return;
    setTasks(
      tasks.value.map((t) => (t.id === id ? { ...t, settlement: settlement || null } : t))
    );
  }

  async function retryOutbox(task) {
    if (!task || acting.value[task.id] === "retry") return;
    mark(task.id, "retry", true);
    try {
      const res = await invokeSafe(
        "task_outbox_retry",
        { root: proj.root, id: task.id },
        TASK_PREP_TIMEOUT_MS,
        "重试收尾步骤超时，请重试"
      );
      applySettlement(task.id, res?.settlement);
      showSnackbar(res?.retried?.length ? `已重试 ${res.retried.length} 个收尾步骤` : "没有可重试的失败步骤");
      if (sync) await sync(proj.root);
    } catch (e) {
      showError(e);
    } finally {
      mark(task.id, "retry", false);
    }
  }

  async function confirmResult(task, note = "") {
    if (!task || acting.value[task.id] === "confirm") return;
    mark(task.id, "confirm", true);
    try {
      const res = await invokeSafe(
        "task_result_confirm",
        { root: proj.root, id: task.id, note: note || null },
        TASK_PREP_TIMEOUT_MS,
        "确认结果超时，请重试"
      );
      applySettlement(task.id, res?.settlement);
      showSnackbar("已确认结果，任务标记为完成收尾");
      if (sync) await sync(proj.root);
    } catch (e) {
      showError(e);
    } finally {
      mark(task.id, "confirm", false);
    }
  }

  function isActing(id, kind) {
    return acting.value[id] === kind;
  }

  return {
    acting,
    retryOutbox,
    confirmResult,
    isActing,
  };
}
