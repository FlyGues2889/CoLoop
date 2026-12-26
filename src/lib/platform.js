/* 运行环境判断与跨环境外部链接打开。
   - Tauri 壳内：外部链接走 tauri-plugin-opener；
   - 浏览器（含远程访问）：window.open 新开标签页。 */

export function isTauri() {
  if (typeof window === "undefined") return false;
  // Tauri v2 在 webview 内挂 __TAURI_INTERNALS__；旧版本挂 __TAURI__。
  return !!(window.__TAURI_INTERNALS__ || window.__TAURI__);
}

export async function openUrl(url) {
  if (isTauri()) {
    const { openUrl: tauriOpenUrl } = await import("@tauri-apps/plugin-opener");
    await tauriOpenUrl(url);
    return;
  }
  window.open(url, "_blank", "noopener,noreferrer");
}
