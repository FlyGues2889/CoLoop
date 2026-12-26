/* listen 兼容门面：替代各处直接 import { listen } from "@tauri-apps/api/event"。
   旧写法 `const unlisten = await listen(name, handler)` 依赖返回 Promise；
   这里包装 service.onEvent，resolve 成取消订阅函数。 */

import { onEvent } from "./service.js";

export function listen(name, handler) {
  const unlisten = onEvent(name, handler);
  return Promise.resolve(unlisten);
}

/* 前端不向壳发事件；旧代码未使用 Tauri 事件 emit，保留空操作占位以兼容潜在改写。 */
export function emit() {
  return Promise.resolve(null);
}
