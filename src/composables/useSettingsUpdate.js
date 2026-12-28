import { ref, computed, watch } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import {
  appUpdate,
  available as updateAvailable,
  checkUpdate,
  downloadUpdate,
  cancelDownload,
  replaceAndRestart,
  onUpdateProgress,
} from "../lib/updater.js";
import { showError, showSnackbar } from "./useSnackbar.js";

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

/* 设置页「关于」分组：应用更新检查 / 下载 / 重启安装的状态与动作。
 * 阶段机：idle | checking | latest | available | downloading | preparing | error。 */
export function useSettingsUpdate() {
  const isDesktop = updateAvailable();
  const updateStage = ref("idle");
  const updateInfo = ref(appUpdate.info);
  const updateError = ref("");
  const updatePercent = ref(null);
  /* 本机版本：首次进入「关于」时从壳取，检查更新之前也能显示「当前版本 vX」，不出现空版本号 */
  const localVersion = ref("");
  if (isDesktop) {
    getVersion()
      .then((v) => {
        if (v) localVersion.value = String(v);
      })
      .catch(() => {});
  }
  const currentVersion = computed(() => updateInfo.value?.currentVersion || localVersion.value);
  let downloadToken = 0;
  let stopProgress = null;

  function stopUpdateProgress() {
    if (stopProgress) {
      stopProgress();
      stopProgress = null;
    }
  }

  const updateStatusText = computed(() => {
    switch (updateStage.value) {
      case "checking":
        return "正在检查…";
      case "latest":
        return `已是最新（v${currentVersion.value}）`;
      case "available":
        return `发现新版本 v${updateInfo.value?.latestVersion ?? ""}`;
      case "downloading":
        return updatePercent.value != null ? `正在下载 ${updatePercent.value}%` : "正在下载…";
      case "preparing":
        return "已下载，即将重启安装…";
      case "error":
        return updateError.value || "检查更新失败";
      default: {
        if (updateInfo.value?.hasUpdate) return `发现新版本 v${updateInfo.value?.latestVersion ?? ""}`;
        return currentVersion.value ? `当前版本 v${currentVersion.value}` : "尚未检查更新";
      }
    }
  });

  const canInstallUpdate = computed(
    () => updateStage.value === "available" && !!updateInfo.value?.hasUpdate
  );

  async function checkUpdateNow() {
    updateStage.value = "checking";
    updateError.value = "";
    try {
      const info = await checkUpdate();
      updateInfo.value = info;
      appUpdate.info = info;
      updateStage.value = info.hasUpdate ? "available" : "latest";
      if (!info.hasUpdate) showSnackbar(`已是最新版本 v${info.currentVersion}`);
    } catch (e) {
      updateError.value = errorText(e);
      updateStage.value = "error";
      showError(e);
    }
  }

  async function startUpdate() {
    const info = updateInfo.value;
    if (!info) return;
    updateStage.value = "downloading";
    updatePercent.value = null;
    updateError.value = "";
    const token = ++downloadToken;
    stopUpdateProgress();
    try {
      stopProgress = await onUpdateProgress((p) => {
        if (token !== downloadToken) return;
        const percent = Math.min(100, Math.max(0, Math.round(p)));
        if (updatePercent.value != null && percent < updatePercent.value) return;
        updatePercent.value = percent;
      });
      await downloadUpdate(info.downloadUrl, info.expectedSha256);
      if (token !== downloadToken) return;
      stopUpdateProgress();
      updateStage.value = "preparing";
      await replaceAndRestart();
    } catch (e) {
      stopUpdateProgress();
      if (token !== downloadToken) return;
      const msg = errorText(e);
      updateError.value = msg;
      updateStage.value = msg === "已取消下载" ? "available" : "error";
      if (msg !== "已取消下载") showError(e);
    }
  }

  async function cancelUpdateDownload() {
    try {
      await cancelDownload();
    } catch (_) {
      /* 取消失败就让下载继续跑完 */
    }
  }

  function onUpdateButtonClick() {
    if (canInstallUpdate.value) {
      startUpdate();
    } else {
      checkUpdateNow();
    }
  }

  /* 设置页先于启动检查打开时，结果回来再补显示（用户没在手动检查/下载中才接管） */
  watch(
    () => appUpdate.info,
    (info) => {
      if (!info || updateStage.value !== "idle") return;
      updateInfo.value = info;
      if (info.hasUpdate) updateStage.value = "available";
    }
  );

  /* 离开设置页时摘掉进度监听（下载本身在后端继续，回到页面时按状态续显示） */
  function detachUpdateProgress() {
    stopUpdateProgress();
    downloadToken++; // 让在途回调失效
  }

  return {
    isDesktop,
    currentVersion,
    updateStage,
    updateInfo,
    updateError,
    updatePercent,
    updateStatusText,
    canInstallUpdate,
    checkUpdateNow,
    startUpdate,
    cancelUpdateDownload,
    onUpdateButtonClick,
    detachUpdateProgress,
  };
}
