import { ref } from "vue";
import { showError, showSnackbar } from "./useSnackbar.js";
import { invokeRpc } from "../lib/rpc.js";

/* 回合检查点 + 运行记录：按任务 id 缓存检查点列表、按回合 diff 与事件日志；
   回退成功后用后端返回的最新任务与检查点直接更新页面状态（不再等下一次全量刷新）。 */

const EMPTY_TURNS = Object.freeze({
  loading: false,
  loaded: false,
  error: "",
  turns: [],
  session_desynced: false,
  reverted_turn: 0,
  reverted_at: 0,
});

const EMPTY_JOURNAL = Object.freeze({
  loading: false,
  loaded: false,
  error: "",
  events: [],
  outbox: [],
  turn_ended_at: 0,
  finalized_at: 0,
  pending: 0,
  failed: 0,
});

export function useTaskTurns({ root, tasks, setTasks }) {
  const turnsById = ref({});
  const diffsById = ref({});
  const journalById = ref({});
  /* 正在回退的任务：taskId -> 目标回合号 */
  const reverting = ref({});
  /* 待确认的回退：{ taskId, turn } | null */
  const revertAsk = ref(null);
  /* 当前展开差异的回合：taskId -> turn */
  const expanded = ref({});

  const rootOf = () => (typeof root === "function" ? root() : root?.value ?? "");
  const tasksOf = () => (typeof tasks === "function" ? tasks() : tasks?.value ?? []);

  function turnsOf(id) {
    return turnsById.value[id]?.turns || [];
  }
  function turnsLoading(id) {
    return !!turnsById.value[id]?.loading;
  }
  function journalOf(id) {
    return journalById.value[id] || EMPTY_JOURNAL;
  }
  function revertingOf(id) {
    return reverting.value[id] || 0;
  }
  function expandedOf(id) {
    return expanded.value[id] || 0;
  }
  function diffOf(id, turn) {
    return diffsById.value[`${id}:${turn}`] || null;
  }

  async function loadTurns(id, { force = false } = {}) {
    const r = rootOf();
    if (!r || !id) return;
    const cur = turnsById.value[id];
    if (!force && (cur?.loading || cur?.loaded)) return;
    turnsById.value = { ...turnsById.value, [id]: { ...(cur || EMPTY_TURNS), loading: true, error: "" } };
    try {
      const res = await invokeRpc("task_checkpoints", { root: r, id });
      turnsById.value = {
        ...turnsById.value,
        [id]: { ...EMPTY_TURNS, ...(res || {}), loading: false, loaded: true },
      };
    } catch (e) {
      turnsById.value = {
        ...turnsById.value,
        [id]: { ...(turnsById.value[id] || EMPTY_TURNS), loading: false, error: String(e || e?.message || "") },
      };
    }
  }

  async function loadJournal(id, { force = false } = {}) {
    const r = rootOf();
    if (!r || !id) return;
    const cur = journalById.value[id];
    if (!force && (cur?.loading || cur?.loaded)) return;
    journalById.value = { ...journalById.value, [id]: { ...(cur || EMPTY_JOURNAL), loading: true, error: "" } };
    try {
      const res = await invokeRpc("task_journal", { root: r, id, limit: 100 });
      journalById.value = {
        ...journalById.value,
        [id]: { ...EMPTY_JOURNAL, ...(res || {}), loading: false, loaded: true },
      };
    } catch (e) {
      journalById.value = {
        ...journalById.value,
        [id]: { ...(journalById.value[id] || EMPTY_JOURNAL), loading: false, error: String(e || e?.message || "") },
      };
    }
  }

  async function loadDiff(id, turn) {
    const key = `${id}:${turn}`;
    const cur = diffsById.value[key];
    if (cur?.loading || cur?.diff) return;
    diffsById.value = { ...diffsById.value, [key]: { loading: true, diff: "", error: "" } };
    try {
      const diff = await invokeRpc("task_checkpoint_diff", { root: rootOf(), id, turn });
      diffsById.value = { ...diffsById.value, [key]: { loading: false, diff: String(diff || ""), error: "" } };
    } catch (e) {
      diffsById.value = { ...diffsById.value, [key]: { loading: false, diff: "", error: String(e || e?.message || "") } };
      showError(e);
    }
  }

  /* 展开 / 收起某回合的 diff；首次展开时按需加载 */
  function toggleDiff(id, turn) {
    if ((expanded.value[id] || 0) === turn) {
      const next = { ...expanded.value };
      delete next[id];
      expanded.value = next;
      return;
    }
    expanded.value = { ...expanded.value, [id]: turn };
    void loadDiff(id, turn);
  }

  function askRevert(id, turn) {
    if (reverting.value[id] || !id || !turn) return;
    revertAsk.value = { taskId: id, turn };
  }

  function cancelRevert() {
    const ask = revertAsk.value;
    if (ask && reverting.value[ask.taskId]) return;
    revertAsk.value = null;
  }

  async function confirmRevert() {
    const ask = revertAsk.value;
    if (!ask) return;
    const { taskId, turn } = ask;
    if (reverting.value[taskId]) return;
    reverting.value = { ...reverting.value, [taskId]: turn };
    try {
      const res = await invokeRpc("task_checkpoint_revert", { root: rootOf(), id: taskId, turn });
      if (res?.task) {
        setTasks(tasksOf().map((x) => (x.id === taskId ? { ...x, ...res.task } : x)));
      }
      turnsById.value = {
        ...turnsById.value,
        [taskId]: { ...EMPTY_TURNS, ...(res?.checkpoints || {}), loading: false, loaded: true },
      };
      // 被删除的回合 diff 缓存一并失效
      const keptDiffs = {};
      for (const [k, v] of Object.entries(diffsById.value)) {
        if (!k.startsWith(`${taskId}:`)) keptDiffs[k] = v;
      }
      diffsById.value = keptDiffs;
      const nextExpanded = { ...expanded.value };
      delete nextExpanded[taskId];
      expanded.value = nextExpanded;
      revertAsk.value = null;
      showSnackbar(
        `已回退到第 ${turn} 回合的文件状态。任务分支没动；下次继续会话会开启新会话并带上交接说明`
      );
      void loadJournal(taskId, { force: true });
    } catch (e) {
      showError(e);
    } finally {
      const next = { ...reverting.value };
      delete next[taskId];
      reverting.value = next;
    }
  }

  function resetTurns() {
    turnsById.value = {};
    diffsById.value = {};
    journalById.value = {};
    reverting.value = {};
    revertAsk.value = null;
    expanded.value = {};
  }

  return {
    turnsById,
    journalById,
    turnsOf,
    turnsLoading,
    journalOf,
    revertingOf,
    expandedOf,
    diffOf,
    loadTurns,
    loadJournal,
    loadDiff,
    toggleDiff,
    revertAsk,
    askRevert,
    cancelRevert,
    confirmRevert,
    resetTurns,
  };
}