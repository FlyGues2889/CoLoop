import { ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";

/* 项目记忆：`.project-os/memory.json`，跟着项目走（随 Git 版本化）。
   记住上次的选择——默认 Agent、各 Agent 的模型与思考强度、权限确认超时、
   板块决定方式（只记到 chip，不记具体板块）、无人值守开关、分支页筛选——
   新建任务和打开页面时直接回填，不必重选。
   后端字段是 snake_case，这里按原样读写，不做驼峰转换。 */

export const DEFAULT_ASK_TIMEOUT_SECS = 120;

export function emptyMemory() {
  return {
    version: 1,
    default_agent: null,
    agents: {},
    ask_timeout_secs: null,
    sector_mode: null,
    unattended: null,
    default_permission_preset: null,
    branch_filter: null,
    last_category: null,
    updated_at: 0,
  };
}

function rootOf(getRoot) {
  if (typeof getRoot === "function") return getRoot();
  if (getRoot && typeof getRoot === "object" && "value" in getRoot) return getRoot.value;
  return getRoot || "";
}

export function useProjectMemory(getRoot) {
  const memory = ref(emptyMemory());
  const loaded = ref(false);
  let token = 0;

  async function load(root) {
    const mine = ++token;
    loaded.value = false;
    if (!root) {
      memory.value = emptyMemory();
      return;
    }
    try {
      const m = await invoke("memory_get", { root });
      if (mine !== token) return; // 期间切了项目：旧结果作废
      memory.value = { ...emptyMemory(), ...(m || {}) };
    } catch (_) {
      if (mine === token) memory.value = emptyMemory();
    } finally {
      if (mine === token) loaded.value = true;
    }
  }

  /* 局部写入：只带要改的字段，缺省字段保持不变；失败只记日志，不打断界面操作 */
  async function save(patch) {
    const root = rootOf(getRoot);
    if (!root || !patch) return null;
    try {
      const m = await invoke("memory_save", { root, patch });
      if (rootOf(getRoot) === root) memory.value = { ...emptyMemory(), ...(m || {}) };
      return m || null;
    } catch (e) {
      console.warn("保存项目记忆失败：", e);
      return null;
    }
  }

  /* 某个 Agent 上次选的模型与思考强度 */
  function agentPref(agentId) {
    return (memory.value.agents || {})[agentId] || {};
  }

  watch(() => rootOf(getRoot), (r) => load(r), { immediate: true });

  return { memory, loaded, load, save, agentPref };
}
