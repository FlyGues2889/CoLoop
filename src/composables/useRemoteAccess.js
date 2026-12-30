import { ref, computed, onScopeDispose } from "vue";
import { invokeRpc } from "../lib/rpc.js";
import { showSnackbar, showError } from "./useSnackbar.js";
import { copyWithToast } from "./useCli.js";

/* 远程接入设置（方案 5.4 / 5C）：监听配置、配对码、已配对设备。
   后端命令已在 coloop-service 落地并纳入 RPC 契约；
   这里集中管理状态与调用，错误在卡片内联展示。 */

const DEFAULT_PORT = 45871;

export const REMOTE_MODES = [
  { value: "loopback", label: "仅本机（127.0.0.1）" },
  { value: "lan", label: "局域网（0.0.0.0）" },
  { value: "specific", label: "指定网卡 IP" },
];

const MODE_LABEL = {
  loopback: "仅本机",
  lan: "局域网",
  specific: "指定网卡 IP",
};

function fmtTime(ts) {
  if (!ts) return "—";
  const d = new Date(ts);
  if (isNaN(d.getTime())) return "—";
  return d.toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

function fmtRemaining(ms) {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const m = Math.floor(s / 60);
  const sec = String(s % 60).padStart(2, "0");
  return `${m}:${sec}`;
}

export function useRemoteAccess() {
  /* ---------- 监听配置（后端返回的当前生效值） ---------- */
  const config = ref({
    enabled: false,
    mode: "loopback",
    ip: "",
    port: DEFAULT_PORT,
    activeBind: "",
    activeMode: "loopback",
    lanIps: [],
    urls: [],
  });

  /* 表单草稿：保存并应用后才回写 config */
  const formEnabled = ref(false);
  const formMode = ref("loopback");
  const formIp = ref("");
  const formPort = ref(DEFAULT_PORT);

  const loading = ref(true);
  const loaded = ref(false);
  const saving = ref(false);
  const cardError = ref("");

  const remoteActive = computed(() => config.value.activeMode !== "loopback");

  /* ---------- 配对码 ---------- */
  const pair = ref(null); // { code, expiresAt, urls }
  const pairLoading = ref(false);
  const nowMs = ref(Date.now());
  let pairTimer = null;

  const pairExpired = computed(() =>
    pair.value ? nowMs.value >= pair.value.expiresAt : false
  );
  const pairRemaining = computed(() =>
    pair.value ? fmtRemaining(pair.value.expiresAt - nowMs.value) : ""
  );
  const pairCodeDisplay = computed(() => {
    if (!pair.value?.code) return "";
    return String(pair.value.code).replace(/^(\d{3})(\d{3})$/, "$1 $2");
  });

  /* ---------- 已配对设备 ---------- */
  const devices = ref([]);
  const devicesLoading = ref(false);
  const revokingId = ref("");

  function applyConfig(cfg) {
    const c = cfg || {};
    config.value = {
      enabled: !!c.enabled,
      mode: c.mode || "loopback",
      ip: c.ip || "",
      port: Number(c.port) || DEFAULT_PORT,
      activeBind: c.activeBind || "",
      activeMode: c.activeMode || "loopback",
      lanIps: Array.isArray(c.lanIps) ? c.lanIps : [],
      urls: Array.isArray(c.urls) ? c.urls : [],
    };
    formEnabled.value = config.value.enabled;
    formMode.value = config.value.mode;
    formIp.value = config.value.ip;
    formPort.value = config.value.port;
  }

  async function load() {
    loading.value = true;
    cardError.value = "";
    try {
      const cfg = await invokeRpc("service_remote_get");
      applyConfig(cfg);
      await loadDevices();
    } catch (e) {
      cardError.value = errorText(e);
    } finally {
      loading.value = false;
      loaded.value = true;
    }
  }

  async function save() {
    cardError.value = "";
    const disabling = !formEnabled.value;
    let portNum = Number(formPort.value);
    if (!Number.isFinite(portNum) || portNum < 1 || portNum > 65535) {
      if (disabling) {
        portNum = Number(config.value.port) || DEFAULT_PORT;
      } else {
        cardError.value = "端口需在 1–65535 之间";
        return false;
      }
    }
    let ip = "";
    if (disabling) {
      ip = formIp.value || config.value.ip || "";
    } else if (formMode.value === "specific") {
      ip = formIp.value;
      if (!ip && config.value.lanIps.length) ip = config.value.lanIps[0].ip;
      if (!ip) {
        cardError.value = "请选择要监听的网卡 IP";
        return false;
      }
    }
    saving.value = true;
    try {
      const cfg = await invokeRpc("service_remote_set", {
        enabled: formEnabled.value,
        mode: formMode.value,
        ip,
        port: portNum,
      });
      applyConfig(cfg);
      showSnackbar("已保存并应用");
      return true;
    } catch (e) {
      cardError.value = errorText(e);
      showError(e);
      return false;
    } finally {
      saving.value = false;
    }
  }

  async function toggleEnabled(next) {
    const checked = !!next;
    formEnabled.value = checked;
    if (!checked && config.value.enabled) {
      const ok = await save();
      if (!ok) formEnabled.value = true;
    }
  }

  /* ---------- 配对码 ---------- */
  function startPairTimer() {
    stopPairTimer();
    pairTimer = setInterval(() => {
      nowMs.value = Date.now();
    }, 1000);
  }

  function stopPairTimer() {
    if (pairTimer) {
      clearInterval(pairTimer);
      pairTimer = null;
    }
  }

  async function startPair() {
    cardError.value = "";
    pairLoading.value = true;
    try {
      const res = await invokeRpc("service_pair_start");
      pair.value = {
        code: res.code || "",
        expiresAt: Number(res.expiresAt) || 0,
        urls: Array.isArray(res.urls) ? res.urls : [],
      };
      nowMs.value = Date.now();
      startPairTimer();
    } catch (e) {
      cardError.value = errorText(e);
      showError(e);
    } finally {
      pairLoading.value = false;
    }
  }

  /* ---------- 已配对设备 ---------- */
  async function loadDevices() {
    devicesLoading.value = true;
    try {
      const list = await invokeRpc("service_devices");
      devices.value = Array.isArray(list) ? list : [];
    } catch (e) {
      if (!cardError.value) cardError.value = errorText(e);
    } finally {
      devicesLoading.value = false;
    }
  }

  async function revokeDevice(device) {
    if (!device?.id || revokingId.value) return;
    revokingId.value = device.id;
    try {
      await invokeRpc("service_device_revoke", { id: device.id });
      devices.value = devices.value.filter((d) => d.id !== device.id);
      showSnackbar(`已移除设备：${device.name || device.id}`);
    } catch (e) {
      cardError.value = errorText(e);
      showError(e);
    } finally {
      revokingId.value = "";
    }
  }

  async function copyText(text) {
    await copyWithToast(text, "已复制访问地址");
  }

  function errorText(e) {
    if (e == null) return "未知错误";
    if (typeof e === "string") return e;
    if (typeof e === "object" && typeof e.message === "string") return e.message;
    try {
      return JSON.stringify(e);
    } catch (_) {
      return String(e);
    }
  }

  onScopeDispose(() => {
    stopPairTimer();
  });

  return {
    /* 配置 */
    config,
    formEnabled,
    formMode,
    formIp,
    formPort,
    loading,
    loaded,
    saving,
    cardError,
    remoteActive,
    remoteModeLabel: MODE_LABEL,
    /* 配对码 */
    pair,
    pairLoading,
    pairExpired,
    pairRemaining,
    pairCodeDisplay,
    /* 设备 */
    devices,
    devicesLoading,
    revokingId,
    /* 动作 */
    load,
    save,
    toggleEnabled,
    startPair,
    loadDevices,
    revokeDevice,
    copyText,
    fmtTime,
  };
}
