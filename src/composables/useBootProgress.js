import { reactive } from "vue";
import { listen } from "@tauri-apps/api/event";

/* 首次启动进度：全局加载器展示的文案来自实际执行中的步骤。
   - 前端在每个真实 await 的步骤边界调用 setBootProgress；
   - 后端在 project_open 等耗时操作的真实阶段通过 `boot-progress` 事件推送；
   加载器只做展示，不预设流程或伪造进度。 */
export const bootProgress = reactive({ text: "正在启动 CoLoop…" });

export function setBootProgress(text) {
  if (typeof text === "string" && text.trim()) bootProgress.text = text.trim();
}

/** 订阅后端启动阶段事件；返回 unlisten 函数 */
export async function listenBootProgress() {
  return listen("boot-progress", (event) => {
    const text = event?.payload?.text;
    if (text) setBootProgress(text);
  });
}
