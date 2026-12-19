import { ref, onScopeDispose } from "vue";

/* 全局共享时钟：相对时间（XX 前）自己往前走，不依赖页面刷新。
   粒度 10 秒：分钟 / 小时 / 天级别的跳变都能及时反映，全应用只有一个定时器。 */
export const nowMs = ref(Date.now());

let timer = null;
let users = 0;

export function useNow(intervalMs = 10000) {
  users += 1;
  if (!timer) {
    timer = setInterval(() => {
      nowMs.value = Date.now();
    }, intervalMs);
  }
  onScopeDispose(() => {
    users = Math.max(0, users - 1);
    if (users === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  });
  return nowMs;
}

/* 数据刚刷新时立刻对齐一次，避免新数据还显示旧的相对时间 */
export function syncNow() {
  nowMs.value = Date.now();
}

/* ts 为秒级时间戳；读 nowMs.value 才会跟着时钟重算 */
export function ago(ts) {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  if (isNaN(d.getTime())) return "";
  const diff = Math.max(0, Math.floor((nowMs.value - d.getTime()) / 1000));
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  if (diff < 86400 * 30) return `${Math.floor(diff / 86400)} 天前`;
  return d.toLocaleDateString("zh-CN");
}

/* 绝对时间：作为相对时间的悬停说明 */
export function fullTime(ts) {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  if (isNaN(d.getTime())) return "";
  return d.toLocaleString("zh-CN", { hour12: false });
}
