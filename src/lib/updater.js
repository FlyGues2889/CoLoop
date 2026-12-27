/* 应用内自更新：查 GitHub Release、下载新版单文件 exe、替换并重启。
   更新命令在 Tauri 壳原生层（不进本地服务 WS），进度事件也走壳的原生
   事件通道监听，因此这里直接用 @tauri-apps/api/event 的 listen，不用
   events.js 门面。浏览器环境没有可替换的自身，调用前先看 available()。 */
import { reactive } from "vue";
import { invoke } from "./tauri.js";
import { isTauri } from "./platform.js";
import { listen } from "@tauri-apps/api/event";

/* 启动静默检查结果放模块级状态，供设置页「关于」直接接手显示「立即更新」；
   设置页切走标签会整体卸载，状态若留在组件里，启动查到的「有新版」就丢了。 */
export const appUpdate = reactive({
  /** 启动静默检查进行中 */
  checking: false,
  /** 最近一次检查结果（启动或设置页手动检查写入）；未查过或失败时为 null */
  info: null,
});

export function available() {
  return isTauri();
}

export function checkUpdate() {
  return invoke("check_update");
}

/** 下载并校验，成功返回临时文件路径 */
export function downloadUpdate(url, expectedSha256) {
  return invoke("download_update", { url, expectedSha256 });
}

/** 取消正在进行的下载；下载命令会以「已取消下载」失败返回 */
export function cancelDownload() {
  return invoke("cancel_update_download");
}

export function replaceAndRestart() {
  return invoke("replace_and_restart");
}

/** 下载进度（0-100），返回取消监听的函数 */
export function onUpdateProgress(cb) {
  return listen("update-download-progress", (event) => cb(event.payload));
}

/** 启动时调用一次；离线、限流等失败静默处理（设置页手动检查会给出错误提示） */
export async function checkUpdateOnStartup() {
  if (!available() || appUpdate.checking) return;
  appUpdate.checking = true;
  try {
    appUpdate.info = await checkUpdate();
  } catch (_) {
  } finally {
    appUpdate.checking = false;
  }
}
