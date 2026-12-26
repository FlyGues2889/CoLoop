/* 权限预设四档：与后端 `coloop_core::policy::PermissionPreset` 一一对应 */

export const PERMISSION_PRESETS = [
  {
    id: "supervised",
    label: "受监督",
    icon: "shield",
    hint: "工作区内读取放行，其余一律询问；高危、跨板块都问",
  },
  {
    id: "accept_edits",
    label: "自动接受修改",
    icon: "edit_document",
    hint: "工作区内普通修改自动放行；命令、网络等仍询问，高危、跨板块仍问",
  },
  {
    id: "auto",
    label: "自动",
    icon: "bolt",
    hint: "读取 / 修改 / 命令 / 网络的非高危请求自动放行；高危、跨板块仍问",
  },
  {
    id: "full",
    label: "完全访问",
    icon: "lock_open",
    hint: "全部自动放行（含高危、跨板块），范围申请直接回复无需申请",
  },
];

const BY_ID = Object.fromEntries(PERMISSION_PRESETS.map((p) => [p.id, p]));

export function presetLabel(id) {
  return BY_ID[id]?.label || "受监督";
}

export function presetHint(id) {
  return BY_ID[id]?.hint || "";
}

export function isKnownPreset(id) {
  return Object.prototype.hasOwnProperty.call(BY_ID, id);
}

/** 非「受监督」才在列表 / 概览里单独打标 */
export function presetHighlighted(id) {
  return isKnownPreset(id) && id !== "supervised";
}
