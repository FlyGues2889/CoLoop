import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";

/* Agent 模型 / 思考强度选项：派发弹窗、新建编辑、继续会话、重新派发与详情信息卡共用 */
export function useAgentModels({ proj, agents }) {
  const agentModels = ref({});
  const modelLoading = ref({});

async function ensureModels(id) {
  if (!id || agentModels.value[id] || modelLoading.value[id]) return;
  modelLoading.value = { ...modelLoading.value, [id]: true };
  try {
    const m = await invoke("agent_models", {
      agent: id,
      refresh: false,
      root: proj.root || null,
    });
    agentModels.value = { ...agentModels.value, [id]: m };
  } catch (e) {
    agentModels.value = {
      ...agentModels.value,
      [id]: { ok: false, options: [], note: String(e) },
    };
  } finally {
    modelLoading.value = { ...modelLoading.value, [id]: false };
  }
}

function modelOptions(id) {
  return agentModels.value[id]?.options || [];
}

/* m3e-option 把 value="" 视为「空选项」，不会在收起的选择框里显示文字；
   平台默认用哨兵值占位，写回任务时再还原为空。 */
const DEFAULT_OPT = "__default__";

function modelSelectOptions(id) {
  return [
    { value: DEFAULT_OPT, label: `平台默认${defaultHint(id)}` },
    ...modelOptions(id).map((o) => ({ value: o.value, label: o.label || o.value })),
  ];
}

function thoughtSelectOptions(id) {
  return [
    { value: DEFAULT_OPT, label: "平台默认" },
    ...thoughtOptions(id).map((o) => ({ value: o.value, label: o.label || o.value })),
  ];
}

function actualValue(v) {
  return v && v !== DEFAULT_OPT ? v : "";
}

/* ---- 思考强度（ACP thought_level / reasoning 配置项） ---- */
function thoughtInfo(id) {
  return agentModels.value[id]?.thought || null;
}

function thoughtOptions(id) {
  return thoughtInfo(id)?.options || [];
}

function defaultHint(id) {
  const a = agents.value.find((x) => x.id === id);
  return a?.model ? `（${a.model}）` : "";
}

  return {
    agentModels,
    modelLoading,
    DEFAULT_OPT,
    ensureModels,
    modelOptions,
    modelSelectOptions,
    thoughtSelectOptions,
    actualValue,
    thoughtInfo,
    thoughtOptions,
    defaultHint,
  };
}
