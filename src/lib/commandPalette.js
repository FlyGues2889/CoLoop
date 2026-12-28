/* 全局命令面板纯逻辑：命令匹配 / 分组 / 序号。
   不依赖 Vue、不 import 组件，可被 node --test 直接 import。

   回车 / 点击直接执行选中命令（两步回车已移除，由 CommandPalette 面板负责执行时机）。 */

/** 命令分组顺序与标题 */
export const PALETTE_GROUPS = {
  action: "操作",
  view: "页面",
  project: "项目",
};

/** 分组在面板中的展示顺序 */
export const PALETTE_GROUP_ORDER = ["action", "view", "project"];

/** 页面切换命令对应的视图 id（与 App.vue 的 tab 列表一致） */
export const PALETTE_VIEWS = [
  { id: "map", label: "地图", icon: "map", keywords: "map 地图 板块" },
  { id: "tasks", label: "任务", icon: "checklist", keywords: "tasks 任务 列表" },
  { id: "contracts", label: "协作组", icon: "handshake", keywords: "contracts 协作组 契约" },
  { id: "branches", label: "分支", icon: "call_split", keywords: "branches 分支" },
  { id: "knowledge", label: "知识库", icon: "library_books", keywords: "knowledge 知识库 知识" },
  { id: "agents", label: "Agent", icon: "smart_toy", keywords: "agent agents 智能体 自检" },
  { id: "settings", label: "设置", icon: "settings", keywords: "settings 设置 偏好" },
  { id: "activity", label: "活动", icon: "history", keywords: "activity 活动 历史 审计" },
];

/** 归一化查询词：去空白、转小写，便于大小写 / 空格不敏感匹配 */
export function normalizeQuery(q) {
  return String(q == null ? "" : q).trim().toLowerCase();
}

/** 命令是否命中查询词（标签、提示、关键词任一包含即命中） */
export function commandMatches(cmd, q) {
  const query = normalizeQuery(q);
  if (!query) return true;
  const haystack = [cmd.label, cmd.hint || "", cmd.keywords || ""]
    .join(" ")
    .toLowerCase();
  return query.split(/\s+/).every((w) => w && haystack.includes(w));
}

/** 按查询词过滤命令，保留原始顺序 */
export function filterCommands(commands, q) {
  return (commands || []).filter((cmd) => commandMatches(cmd, q));
}

/**
 * 分组命令：返回 [{ group, title, commands, startIndex }]，startIndex 为该组首项
 * 在扁平列表中的序号（0 起），供键盘上下移动与高亮定位使用。
 */
export function groupCommands(commands) {
  const byGroup = new Map();
  for (const cmd of commands || []) {
    const list = byGroup.get(cmd.group) || [];
    list.push(cmd);
    byGroup.set(cmd.group, list);
  }
  const groups = [];
  let index = 0;
  for (const group of PALETTE_GROUP_ORDER) {
    const list = byGroup.get(group);
    if (!list || !list.length) continue;
    groups.push({ group, title: PALETTE_GROUPS[group], commands: list, startIndex: index });
    index += list.length;
  }
  /* 兜底：未列入固定顺序的分组排在最后 */
  for (const [group, list] of byGroup) {
    if (PALETTE_GROUP_ORDER.includes(group)) continue;
    groups.push({ group, title: PALETTE_GROUPS[group] || group, commands: list, startIndex: index });
    index += list.length;
  }
  return groups;
}

/** 上下移动选择：在 0..count-1 内循环；count 为 0 时返回 -1 */
export function moveIndex(count, index, delta) {
  const n = Number(count) || 0;
  if (n <= 0) return -1;
  const next = (((Number(index) || 0) + delta) % n + n) % n;
  return next;
}
