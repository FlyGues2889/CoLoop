import { computed, ref } from "vue";

export function useTaskDetailLocal(ctx) {
  const { sel, hub, resolverOf, work } = ctx;

  /* 委派来源：父任务（若仍在列表中可点击跳转） */
  const selParent = computed(() => (sel.value?.parent_id ? resolverOf(sel.value.parent_id) : null));

  /* 引用 / 关联任务精简右键：优先用共享列表里的最新任务，找不到时用条目兜底对象；kind: ref（引用）/ branch（关联） */
  function refTarget(r) {
    return hub.taskOf(r?.id) || r;
  }
  function onRefContext(ev, r, kind) {
    ev.preventDefault();
    ev.stopPropagation();
    if (!r?.id) return;
    hub.compactMenu(ev, kind, refTarget(r));
  }
  function onRefKeydown(ev, r, kind) {
    if (ev.defaultPrevented) return;
    if (ev.key === "ContextMenu" || (ev.shiftKey && ev.key === "F10")) {
      ev.preventDefault();
      ev.stopPropagation();
      onRefContext(ev, r, kind);
    }
  }
  function onResolverContext(ev) {
    ev.preventDefault();
    ev.stopPropagation();
    const id = sel.value?.resolved_by;
    if (!id) return;
    hub.compactMenu(ev, "branch", resolverOf(id) || { id, title: "" });
  }
  function onResolverKeydown(ev) {
    if (ev.defaultPrevented) return;
    if (ev.key === "ContextMenu" || (ev.shiftKey && ev.key === "F10")) {
      ev.preventDefault();
      ev.stopPropagation();
      onResolverContext(ev);
    }
  }

  /* 验收审查状态：按验收标准逐条打勾 / AI 核验结果汇总成徽标 */
  const acceptanceStatus = computed(() => {
    const t = sel.value;
    const items = t?.acceptance || [];
    const total = items.length;
    const done = items.filter((a) => a.done).length;
    if (total && done === total) {
      return { tone: "ok", icon: "check_circle", label: "验收通过", detail: `${done}/${total} 条通过` };
    }
    const reviewed = items.some((a) => !!a.note) || /AI 已逐条验证验收标准/.test(t?.note || "");
    if (done > 0 || reviewed) {
      return { tone: "bad", icon: "error", label: "验收未通过", detail: `${done}/${total} 条通过` };
    }
    if (/AI 验收验证未完成/.test(t?.note || "")) {
      return { tone: "warn", icon: "pending_actions", label: "验收未完成", detail: `${done}/${total} 条通过` };
    }
    if (["review", "merged", "completed", "failed", "terminated"].includes(t?.status)) {
      return { tone: "bad", icon: "error", label: "验收未通过", detail: `${done}/${total} 条通过` };
    }
    return { tone: "neutral", icon: "pending_actions", label: "待验收", detail: `${done}/${total} 条通过` };
  });

  /* 权限预设：概览行点击弹窗切换 */
  const presetDialogOpen = ref(false);
  const presetBusy = ref(false);
  function openPresetDialog() {
    presetDialogOpen.value = true;
  }
  async function choosePreset(preset) {
    if (!sel.value || presetBusy.value) return;
    presetBusy.value = true;
    try {
      const updated = await work.setTaskPermissionPreset(sel.value.id, preset);
      if (updated) {
        const idx = work.tasks.value.findIndex((t) => t.id === sel.value.id);
        if (idx >= 0) work.tasks.value[idx] = { ...work.tasks.value[idx], ...updated };
      }
      presetDialogOpen.value = false;
    } finally {
      presetBusy.value = false;
    }
  }

  return {
    selParent,
    refTarget,
    onRefContext,
    onRefKeydown,
    onResolverContext,
    onResolverKeydown,
    acceptanceStatus,
    presetDialogOpen,
    presetBusy,
    openPresetDialog,
    choosePreset,
  };
}
