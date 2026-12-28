import { ref, computed, inject, onMounted, onUnmounted, nextTick } from "vue";
import { invoke } from "../lib/tauri.js";
import {
  PALETTE_VIEWS,
  filterCommands,
  groupCommands,
  moveIndex,
} from "../lib/commandPalette.js";
import { fetchCliStatus } from "./useInvokeCache.js";
import { exportDiagnostics } from "./useDiagnostics.js";
import { showError, showSnackbar, showWarning } from "./useSnackbar.js";

/* 全局 `/` 命令面板：命令清单由应用层注入的导航 / 项目上下文构建，
   匹配 / 分组 / 序号在 lib/commandPalette.js（纯逻辑）。
   触发：焦点不在输入框 / 文本域 / contenteditable 时键入 `/` 打开；Esc 关闭；回车或点击直接执行。 */
export function useCommandPalette() {
  const go = inject("go", () => {});
  const openNewTask = inject("openNewTask", () => {});
  const openActivity = inject("openActivity", () => {});
  const proj = inject("project", {
    root: "",
    projects: [],
    switchTo: async () => {},
    refresh: async () => {},
  });

  const open = ref(false);
  const query = ref("");
  const selectedIndex = ref(0);

  /* ---------- 命令清单 ---------- */
  const commands = computed(() => {
    const list = [
      {
        id: "task_new",
        group: "action",
        label: "新建任务",
        icon: "add",
        hint: "",
        keywords: "task new 任务 新建 创建",
        action: { type: "task_new" },
      },
      {
        id: "agent_check",
        group: "action",
        label: "运行 Agent 自检",
        icon: "fact_check",
        hint: "",
        keywords: "agent check 自检 探测 安全",
        action: { type: "agent_check" },
      },
      {
        id: "refresh",
        group: "action",
        label: "刷新当前项目",
        icon: "refresh",
        hint: "",
        keywords: "refresh 刷新 重载",
        action: { type: "refresh" },
      },
      {
        id: "diagnostics_export",
        group: "action",
        label: "导出诊断包",
        icon: "bug_report",
        hint: "",
        keywords: "diagnostics 诊断 日志 报告 导出",
        action: { type: "diagnostics_export" },
      },
      ...PALETTE_VIEWS.map((v) => ({
        id: `view:${v.id}`,
        group: "view",
        label: v.label,
        icon: v.icon,
        hint: "",
        keywords: v.keywords,
        action: { type: "view", id: v.id },
      })),
      ...(proj.projects || []).map((p) => ({
        id: `project:${p.root}`,
        group: "project",
        label: p.name,
        icon: "folder",
        hint: p.root,
        keywords: `${p.name} ${p.root} 项目`,
        action: { type: "project", root: p.root },
      })),
    ];
    return list;
  });

  const filtered = computed(() => filterCommands(commands.value, query.value));
  const groups = computed(() => groupCommands(filtered.value));

  /* ---------- 交互状态 ---------- */
  function resetSelection() {
    selectedIndex.value = 0;
  }

  function openPalette() {
    query.value = "";
    resetSelection();
    open.value = true;
  }

  function close() {
    open.value = false;
  }

  function onQueryInput(value) {
    query.value = value;
    resetSelection();
  }

  function move(delta) {
    selectedIndex.value = moveIndex(filtered.value.length, selectedIndex.value, delta);
  }

  async function runGlobalCheck() {
    let list = [];
    try {
      list = await fetchCliStatus({ force: false });
    } catch (_) {
      list = [];
    }
    const installed = (list || []).filter((a) => a.exists);
    if (!installed.length) {
      showWarning("没有可自检的 Agent");
      return;
    }
    let ok = 0;
    for (const a of installed) {
      try {
        const res = await invoke("run_check", { agent: a.id, root: proj.root || null });
        if (res?.ok) ok += 1;
      } catch (_) {
        /* 单个 Agent 自检失败不中断其余 */
      }
    }
    showSnackbar(`自检完成：${ok}/${installed.length} 个 Agent 可控`);
  }

  function runCommand(cmd) {
    const act = cmd?.action;
    if (!act) return;
    switch (act.type) {
      case "task_new":
        openNewTask();
        break;
      case "agent_check":
        runGlobalCheck();
        break;
      case "refresh":
        proj.refresh().catch(() => {});
        showSnackbar("已刷新当前项目");
        break;
      case "diagnostics_export":
        exportDiagnostics(proj.root);
        break;
      case "view":
        if (act.id === "activity") openActivity();
        else go(act.id);
        break;
      case "project":
        proj.switchTo(act.root);
        break;
      default:
        showError("未知命令");
    }
  }

  /* 回车：直接执行当前选中命令并关闭面板 */
  function enter() {
    if (!filtered.value.length) return;
    const cmd = filtered.value[selectedIndex.value];
    if (!cmd) return;
    close();
    runCommand(cmd);
  }

  /* 点击：直接执行该命令并关闭面板 */
  function pick(cmd) {
    if (!cmd) return;
    close();
    runCommand(cmd);
  }

  /* ---------- 全局键盘监听 ---------- */
  function isEditableTarget(t) {
    if (!t || !t.tagName) return false;
    if (["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName)) return true;
    if (t.isContentEditable) return true;
    return !!(t.closest && t.closest('input, textarea, [contenteditable="true"]'));
  }

  function onGlobalKey(e) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (!open.value) {
      /* composedPath 首项是 shadow DOM 里的真实焦点元素（m3e-text-field / m3e-search-bar 的内部 input），
         只看 e.target 会被重定向成宿主标签名，导致在输入框里打「/」误触发面板 */
      const target = (typeof e.composedPath === "function" ? e.composedPath()[0] : null) || e.target;
      if (e.key === "/" && !isEditableTarget(target)) {
        e.preventDefault();
        openPalette();
      }
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      move(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      move(-1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      enter();
    }
  }

  onMounted(() => {
    document.addEventListener("keydown", onGlobalKey, true);
  });
  onUnmounted(() => {
    document.removeEventListener("keydown", onGlobalKey, true);
  });

  return {
    open,
    query,
    selectedIndex,
    filtered,
    groups,
    openPalette,
    close,
    onQueryInput,
    move,
    enter,
    pick,
    runCommand,
  };
}
