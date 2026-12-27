/* invoke 兼容门面：替代各处直接 import { invoke } from "@tauri-apps/api/core"。
   - 壳命令白名单（文件对话框、窗口显隐、服务信息）在 Tauri 环境走原生 invoke；
   - 其余业务命令走本地服务 WS RPC（service.call）；
   - 浏览器环境：壳命令给出明确错误或空操作，业务命令同样走服务桥。 */

import { invoke as nativeInvoke } from "@tauri-apps/api/core";
import { isTauri } from "./platform.js";
import { call as serviceCall } from "./service.js";

/* 仍由 Tauri 壳直接提供的命令，不进本地服务 RPC 路由表。 */
export const SHELL_COMMANDS = new Set([
  "service_info",
  "pick_cli_file",
  "pick_project_folder",
  "app_ready",
  "check_update",
  "download_update",
  "cancel_update_download",
  "replace_and_restart",
]);

/* 浏览器环境下不可用的壳命令及其提示；app_ready 为空操作。 */
const BROWSER_SHELL_ERRORS = {
  pick_cli_file: "当前环境不支持选择 CLI 文件",
  pick_project_folder: "当前环境不支持选择文件夹",
  service_info: "当前环境无法读取本地服务信息",
  check_update: "当前环境不支持检查更新",
  download_update: "当前环境不支持下载更新",
  cancel_update_download: "当前环境不支持取消更新",
  replace_and_restart: "当前环境不支持更新替换",
};

export function invoke(method, args = {}) {
  if (isTauri() && SHELL_COMMANDS.has(method)) {
    return nativeInvoke(method, args);
  }
  if (!isTauri()) {
    if (method === "app_ready") return Promise.resolve(null);
    const message = BROWSER_SHELL_ERRORS[method];
    if (message) return Promise.reject(new Error(message));
  }
  return serviceCall(method, args);
}
