import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { listen } from "../lib/events.js";
import { openUrl } from "../lib/platform.js";
import { invokeRpc } from "../lib/rpc.js";
import { showError } from "./useSnackbar.js";

/* base64 编解码：终端字节流不走 UTF-8 直传，统一 base64 */
function base64Encode(bytes) {
  let bin = "";
  for (const b of bytes) bin += String.fromCharCode(b);
  return btoa(bin);
}

function base64Decode(b64) {
  const clean = String(b64 || "").replace(/\s/g, "");
  if (!clean) return "";
  const bin = atob(clean);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new TextDecoder().decode(bytes);
}

/* 评审体验（项 7）：审查页签的 diff / 文件树 / 内嵌终端 / PR 弹窗状态与操作。
 * 终端会话由后端注册表持有，前端只负责 attach、事件回放、写输入与尺寸同步。 */
export function useTaskReview({ proj, sel }) {
  const scope = ref("all"); // turn | all | worktree
  const turn = ref(null);
  const files = ref([]);
  const diff = ref("");
  const diffBase = ref("");
  const loading = ref(false);
  const error = ref("");
  const selectedPath = ref("");
  const leftMode = ref("files"); // files | tree
  const treePath = ref("");
  const treeEntries = ref([]);
  const treeTruncated = ref(false);
  const treeLoading = ref(false);
  const treeFile = ref(null); // { path, size, binary, truncated, content }

  const terminalOpen = ref(false);
  const terminalId = ref("");
  const terminalAlive = ref(false);
  const terminalCwd = ref("");
  const terminalShell = ref("");
  const sinks = new Set();
  let unlistenOutput = null;
  let unlistenExit = null;

  const prOpen = ref(false);
  const prBusy = ref(false);
  const prError = ref("");
  const pr = ref(null);
  const prTitle = ref("");
  const prBody = ref("");
  const prUrl = ref("");

  /* 有分支 / worktree / 改动文件的任务才展示「审查」页签 */
  const hasReview = computed(() => {
    const t = sel.value;
    if (!t) return false;
    return !!(t.branch || t.worktree || (t.changed_files && t.changed_files.length));
  });

  const selectedFile = computed(() => files.value.find((f) => f.path === selectedPath.value) || null);

  function registerSink(fn) {
    sinks.add(fn);
    return () => sinks.delete(fn);
  }

  let reviewSeq = 0; // 快速切换范围/文件时只采纳最后一次请求的结果，避免过期响应写回或留着旧报错

  async function loadReview() {
    const t = sel.value;
    if (!t) return;
    const seq = ++reviewSeq;
    loading.value = true;
    error.value = "";
    try {
      const res = await invokeRpc("task_review_diff", {
        root: proj.root,
        id: t.id,
        scope: scope.value,
        turn: turn.value ?? null,
        path: selectedPath.value || null,
      });
      if (seq !== reviewSeq) return;
      files.value = res.files || [];
      diff.value = res.diff || "";
      diffBase.value = res.base || "";
      if (!selectedPath.value && files.value.length) {
        selectedPath.value = files.value[0].path;
      }
    } catch (e) {
      if (seq !== reviewSeq) return;
      error.value = String(e);
      files.value = [];
      diff.value = "";
    } finally {
      if (seq === reviewSeq) loading.value = false;
    }
  }

  function selectFile(path) {
    if (selectedPath.value === path) return;
    selectedPath.value = path;
    treeFile.value = null;
    loadReview();
  }

  async function loadTree(path = "") {
    const t = sel.value;
    if (!t) return;
    treeLoading.value = true;
    treeFile.value = null;
    try {
      const res = await invokeRpc("task_review_tree", {
        root: proj.root,
        id: t.id,
        path: path || null,
      });
      treePath.value = res.path || "";
      treeEntries.value = res.entries || [];
      treeTruncated.value = !!res.truncated;
    } catch (e) {
      showError(e);
      treeEntries.value = [];
    } finally {
      treeLoading.value = false;
    }
  }

  async function openTreeEntry(entry) {
    const t = sel.value;
    if (!t) return;
    if (entry.kind === "dir") {
      const rel = treePath.value ? `${treePath.value}/${entry.name}` : entry.name;
      await loadTree(rel);
      return;
    }
    const rel = treePath.value ? `${treePath.value}/${entry.name}` : entry.name;
    try {
      treeFile.value = await invokeRpc("task_review_file", {
        root: proj.root,
        id: t.id,
        path: rel,
      });
      selectedPath.value = rel;
    } catch (e) {
      showError(e);
    }
  }

  // ---------------- 终端 ----------------

  async function attachTerminal() {
    const t = sel.value;
    if (!t) return;
    try {
      const res = await invokeRpc("task_terminal_attach", { root: proj.root, id: t.id });
      if (res.terminal) {
        terminalId.value = res.terminal.terminalId;
        terminalAlive.value = res.terminal.alive;
        terminalCwd.value = res.terminal.cwd || "";
        terminalShell.value = res.terminal.shell || "";
        if (res.terminal.buffer) {
          const text = base64Decode(res.terminal.buffer);
          sinks.forEach((fn) => fn(text));
        }
      } else {
        terminalId.value = "";
        terminalAlive.value = false;
      }
    } catch (e) {
      showError(e);
    }
  }

  async function openTerminal() {
    const t = sel.value;
    if (!t) return;
    try {
      const res = await invokeRpc("task_terminal_open", {
        root: proj.root,
        id: t.id,
        cols: 80,
        rows: 24,
      });
      terminalId.value = res.terminalId;
      terminalAlive.value = true;
      terminalCwd.value = res.cwd || "";
      terminalShell.value = res.shell || "";
    } catch (e) {
      showError(e);
    }
  }

  async function closeTerminal() {
    if (terminalId.value) {
      try {
        await invokeRpc("task_terminal_close", { terminalId: terminalId.value });
      } catch {
        /* 已关闭 */
      }
    }
    terminalId.value = "";
    terminalAlive.value = false;
  }

  async function writeTerminal(data) {
    if (!terminalId.value) return;
    const bytes = new TextEncoder().encode(data);
    await invokeRpc("task_terminal_write", {
      terminalId: terminalId.value,
      data: base64Encode(bytes),
    });
  }

  async function resizeTerminal(cols, rows) {
    if (!terminalId.value) return;
    await invokeRpc("task_terminal_resize", { terminalId: terminalId.value, cols, rows });
  }

  // ---------------- PR ----------------

  async function openPr() {
    const t = sel.value;
    if (!t) return;
    prOpen.value = true;
    prError.value = "";
    prBusy.value = true;
    try {
      pr.value = await invokeRpc("task_pr_prepare", { root: proj.root, id: t.id });
      prTitle.value = pr.value.defaultTitle || "";
      prBody.value = pr.value.defaultBody || "";
    } catch (e) {
      prError.value = String(e);
    } finally {
      prBusy.value = false;
    }
  }

  async function pushOpen() {
    const t = sel.value;
    if (!t || !pr.value) return;
    prBusy.value = true;
    prError.value = "";
    try {
      const res = await invokeRpc("task_pr_push_open", {
        root: proj.root,
        id: t.id,
        title: prTitle.value,
        body: prBody.value,
      });
      if (res.url) {
        prUrl.value = res.url;
        await openUrl(res.url);
      }
    } catch (e) {
      prError.value = String(e);
    } finally {
      prBusy.value = false;
    }
  }

  async function createGh() {
    const t = sel.value;
    if (!t || !pr.value) return;
    prBusy.value = true;
    prError.value = "";
    try {
      const res = await invokeRpc("task_pr_create_gh", {
        root: proj.root,
        id: t.id,
        title: prTitle.value,
        body: prBody.value,
      });
      if (res.url) {
        prUrl.value = res.url;
        await openUrl(res.url);
      }
      prOpen.value = false;
    } catch (e) {
      prError.value = String(e);
    } finally {
      prBusy.value = false;
    }
  }

  function resetReview() {
    files.value = [];
    diff.value = "";
    diffBase.value = "";
    error.value = "";
    selectedPath.value = "";
    treePath.value = "";
    treeEntries.value = [];
    treeFile.value = null;
    treeTruncated.value = false;
    terminalId.value = "";
    terminalAlive.value = false;
    terminalCwd.value = "";
    terminalShell.value = "";
    pr.value = null;
    prError.value = "";
    prUrl.value = "";
  }

  watch(
    () => sel.value?.id,
    () => {
      resetReview();
      loadReview();
      attachTerminal();
    }
  );

  watch(scope, () => {
    selectedPath.value = "";
    loadReview();
  });

  onMounted(async () => {
    unlistenOutput = await listen("task-terminal-output", (e) => {
      const p = e.payload || {};
      if (p.terminalId !== terminalId.value) return;
      sinks.forEach((fn) => fn(base64Decode(p.data || "")));
    });
    unlistenExit = await listen("task-terminal-exit", (e) => {
      const p = e.payload || {};
      if (p.terminalId !== terminalId.value) return;
      terminalAlive.value = false;
    });
  });

  onUnmounted(() => {
    if (unlistenOutput) unlistenOutput();
    if (unlistenExit) unlistenExit();
  });

  return {
    hasReview,
    scope,
    turn,
    files,
    diff,
    diffBase,
    loading,
    error,
    selectedPath,
    selectedFile,
    leftMode,
    treePath,
    treeEntries,
    treeTruncated,
    treeLoading,
    treeFile,
    terminalOpen,
    terminalId,
    terminalAlive,
    terminalCwd,
    terminalShell,
    prOpen,
    prBusy,
    prError,
    pr,
    prTitle,
    prBody,
    prUrl,
    loadReview,
    selectFile,
    loadTree,
    openTreeEntry,
    registerSink,
    attachTerminal,
    openTerminal,
    closeTerminal,
    writeTerminal,
    resizeTerminal,
    openPr,
    pushOpen,
    createGh,
  };
}
