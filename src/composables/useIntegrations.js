import { reactive } from "vue";
import { invoke } from "@tauri-apps/api/core";

/* 本机所有 Agent 平台的共享 MCP / Skill 探测状态：
   - 应用启动时后台探测（App.vue 调用 ensureIntegrations），后端同时会在启动阶段扫描并推送 integrations-updated；
   - 知识库页面共享列表与「重新探测」共用同一份响应式状态，避免各页面重复请求。 */
export const integrationsState = reactive({
  data: null,
  loading: false,
  refreshing: false,
  error: "",
});

function normalize(raw) {
  if (!raw || typeof raw !== "object") return null;
  return {
    ...raw,
    platforms: Array.isArray(raw.platforms) ? raw.platforms : [],
    mcps: Array.isArray(raw.mcps) ? raw.mcps : [],
    skills: Array.isArray(raw.skills) ? raw.skills : [],
    warnings: Array.isArray(raw.warnings) ? raw.warnings : [],
  };
}

function errorText(e) {
  if (typeof e === "string") return e;
  return e?.message || String(e || "未知错误");
}

export function applyIntegrations(raw) {
  const data = normalize(raw);
  if (!data) return;
  integrationsState.data = data;
  integrationsState.error = "";
}

let inflight = null;

export function ensureIntegrations({ force = false } = {}) {
  if (!force && integrationsState.data) return Promise.resolve(integrationsState.data);
  if (!force && inflight) return inflight;
  if (force) integrationsState.refreshing = true;
  else integrationsState.loading = true;
  const p = invoke("integrations_shared", { force })
    .then((res) => {
      const data = normalize(res);
      if (!data) throw new Error("探测结果格式无效");
      integrationsState.data = data;
      integrationsState.error = "";
      return data;
    })
    .catch((e) => {
      const msg = errorText(e);
      integrationsState.error = msg;
      throw new Error(msg);
    })
    .finally(() => {
      integrationsState.loading = false;
      integrationsState.refreshing = false;
      if (inflight === p) inflight = null;
    });
  inflight = p;
  return p;
}

export function refreshIntegrations() {
  return ensureIntegrations({ force: true });
}