import { computed } from "vue";

export function useBranchChanges(props, emit) {
  const isCurrent = computed(() => !!props.branch?.current);
  const changes = computed(() => props.state?.changes || []);
  const stashes = computed(() => props.state?.stashes || []);

  function isUntracked(c) {
    const s = String(c?.status || "").toUpperCase();
    return !!(c?.untracked || s === "U" || s === "??" || s === "?");
  }

  const staged = computed(() => changes.value.filter((c) => c.staged === true));
  const untracked = computed(() => changes.value.filter((c) => c.staged === false && isUntracked(c)));
  const unstaged = computed(() => changes.value.filter((c) => c.staged === false && !isUntracked(c)));
  const grouped = computed(() => props.extended && changes.value.some((c) => c.staged !== null));

  const sections = computed(() => {
    if (!isCurrent.value) return [];
    if (grouped.value) {
      return [
        { id: "staged", label: "暂存的更改", kind: "staged", icon: "inventory_2", items: staged.value },
        { id: "unstaged", label: "更改", kind: "unstaged", icon: "edit_note", items: unstaged.value },
        { id: "untracked", label: "未跟踪", kind: "untracked", icon: "fiber_new", items: untracked.value },
      ].filter((s) => s.items.length);
    }
    if (!changes.value.length) return [];
    return [{ id: "all", label: "未提交的更改", kind: "flat", icon: "description", items: changes.value }];
  });

  const dirtyCount = computed(() => props.state?.dirty_total ?? changes.value.length);
  const stagedCount = computed(() => staged.value.length);
  const canCommit = computed(
    () => props.extended && isCurrent.value && !!props.commitMessage.trim() && stagedCount.value > 0 && !props.busy?.commit
  );

  const branchFilesList = computed(() => {
    const raw = props.refInfo?.files?.length ? props.refInfo.files : props.branchFiles || [];
    return raw
      .map((f) => (typeof f === "string" ? { path: f, status: "", sector: "" } : f))
      .filter((f) => f && f.path);
  });

  const baseLabel = computed(() => props.refInfo?.aheadBase || props.mainBranch || "main");
  const diffTitle = computed(() => props.selectedChange?.path || "");

  function statusKey(status) {
    const s = String(status || "").toUpperCase();
    if (s === "??" || s === "U" || s === "?") return "untracked";
    if (s.startsWith("A")) return "add";
    if (s.startsWith("D")) return "del";
    if (s.startsWith("R") || s.startsWith("C")) return "ren";
    return "mod";
  }

  function statusLetter(status, untrackedFlag = false) {
    const s = String(status || "").toUpperCase();
    if (untrackedFlag || s === "??" || s === "?") return "U";
    if (!s || s === "U") return "M";
    return s.slice(0, 1);
  }

  function changeKey(c) {
    return `${c.staged ? 1 : 0}|${c.path}`;
  }

  function isPathBusy(c) {
    return !!props.busy?.paths?.[changeKey(c)];
  }

  function isSelected(c) {
    const sel = props.selectedChange;
    return !!sel && sel.path === c.path && !!sel.staged === !!c.staged;
  }

  function tryCommit() {
    if (canCommit.value) emit("commit");
  }

  function onMessageInput(e) {
    emit("commit-message", e?.target?.value ?? "");
  }

  function onStashInput(e) {
    emit("stash-note", e?.target?.value ?? "");
  }

  function rowClick(c) {
    if (!props.extended) return;
    emit("file-click", c);
  }

  function isStashBusy(s) {
    return !!props.busy?.stashes?.[s.ref];
  }

  return {
    isCurrent,
    changes,
    stashes,
    staged,
    untracked,
    unstaged,
    grouped,
    sections,
    dirtyCount,
    stagedCount,
    canCommit,
    branchFilesList,
    baseLabel,
    diffTitle,
    statusKey,
    statusLetter,
    changeKey,
    isPathBusy,
    isSelected,
    tryCommit,
    onMessageInput,
    onStashInput,
    rowClick,
    isStashBusy,
  };
}
