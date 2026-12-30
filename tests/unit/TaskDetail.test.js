import { describe, test, expect, vi, afterEach } from "vitest";
import { nextTick, ref } from "vue";
import { mount } from "@vue/test-utils";
import TaskDetail from "../../src/components/tasks/TaskDetail.vue";
import { TASK_PAGE } from "../../src/components/tasks/taskContext.js";

const Stub = { template: "<div></div>" };

function baseTask(over = {}) {
  return {
    id: 1,
    title: "详情任务",
    status: "completed",
    agent: "cli-a",
    acceptance: [],
    changed_files: [],
    updated_at: 1700000000,
    ...over,
  };
}

function detailCtx(over = {}) {
  const sel = ref(baseTask(over.sel || {}));
  const noop = () => {};
  const ctx = {
    sel,
    detailTab: ref("reply"),
    detailTabs: ref([
      { value: "reply", label: "回复" },
      { value: "overview", label: "概览" },
      { value: "work", label: "工作" },
      { value: "review", label: "审查" },
      { value: "turns", label: "回合" },
    ]),
    // 数组 / 对象型 ctx
    selReplyEntries: ref([]),
    selRefs: ref([]),
    selReferencedBy: ref([]),
    selWorkRows: ref([]),
    selLiveTimeline: ref([]),
    selLiveEarlierReplies: ref([]),
    selLiveReplySegsDesc: ref([]),
    selResolveConflicts: ref([]),
    selResolveUnresolved: ref([]),
    confirmingKb: ref({}),
    taskSectors: () => [],
    // 基础函数
    statusOf: () => ({ cls: "neutral", icon: "help", label: "completed" }),
    taskTitle: (t) => t?.title || "",
    taskCategory: () => "",
    agentName: () => "未知",
    ago: () => "刚刚",
    fullTime: () => "2026-01-01 10:00",
    baseName: (p) => String(p).split("/").pop(),
    fmtTime: () => "",
    hub: { taskOf: () => null, compactMenu() {}, singleMenu() {}, batchMenu() {} },
    work: { tasks: ref([]), setTaskPermissionPreset: vi.fn(async () => null) },
    proj: { root: "" },
    go: noop,
    openTask: noop,
    openActivity: noop,
    resolverOf: () => null,
    // 模板内以函数形式调用的 ctx（全部占位 noop）
    abortResolve: noop, archiveTasks: noop, askDispatch: noop, askInterject: noop,
    askRedispatch: noop, askResume: noop, cancelTask: noop, canDispatchTask: noop,
    canEditTask: noop, canMarkComplete: noop, canResume: noop, canResumeAgent: () => true, commitTask: noop,
    confirmCandidate: noop, contractOf: noop, copyReplyText: noop, dismissCandidate: noop,
    dispatchActionOf: noop, dispatchBlockReason: noop, markCompleteTask: noop, mergeTask: noop,
    propose: noop, refContent: noop, removeTask: noop, toggleAcceptance: noop,
    isCommitting: noop, isCompleting: noop, isDispatching: noop, isInquiryCategory: noop,
    isMerging: noop, isPrimaryBusy: noop, isRedispatchBusy: noop, isResumeBusy: noop,
    showPrimaryDispatch: noop, taskBusy: noop, sectorApprovalMeta: noop, sectorName: noop,
    resolverLine: noop, kindCls: noop, contractStale: noop, useRedispatchFallback: noop,
    // 其余布尔 / 文案占位
    CATEGORY_ICONS: {},
    LIVE_EVENTS_PREVIEW: false,
    abortingResolve: ref(false),
    archiveBusy: ref(false),
    cancelling: ref(false),
    hasReply: ref(false),
    hasTurns: ref(false),
    liveEventsOpen: ref(false),
    liveReplyOpen: ref(false),
    liveThoughtOpen: ref(false),
    selLive: ref(null),
    selLiveActive: ref(false),
    selLiveTimelineShown: ref(false),
    selLiveElapsed: "",
    selLiveStatus: "",
    selLiveTimelineTotal: 0,
    selFinalReply: "",
    selOutcomeError: "",
    selResult: "",
    selThoughtExpandable: false,
    selThoughtPreview: "",
    selContractClause: "",
    sendingInterject: ref(false),
    startEdit: noop,
    openReplyHistory: noop,
    redispatchFallbackReason: "",
    resumeBlockReason: noop,
    dispatchBusyLabel: "",
    kindLabel: "",
    ...over,
  };
  return ctx;
}

function mountDetail(ctx) {
  return mount(TaskDetail, {
    attachTo: document.body,
    global: {
      provide: { [TASK_PAGE]: ctx },
      stubs: {
        MarkdownView: Stub,
        DetailNotice: Stub,
        TaskSettlementNotice: Stub,
        TaskContextManifest: Stub,
        TaskTurnsPanel: Stub,
        RelayProgressCard: Stub,
        TaskReviewPanel: Stub,
      },
    },
  });
}

async function flush() {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
  await nextTick();
}

describe("TaskDetail", () => {
  afterEach(() => { document.body.innerHTML = ""; });

  test("未选中任务时显示空态「暂无任务」", async () => {
    const ctx = detailCtx();
    ctx.sel = ref(null);
    mountDetail(ctx);
    await flush();
    expect(document.querySelector(".empty-title").textContent).toBe("暂无任务");
  });

  test("选中任务后五个详情面板常驻 DOM", async () => {
    mountDetail(detailCtx());
    await flush();
    const panels = [...document.querySelectorAll("m3e-tab-panel")].map((el) => el.id);
    expect(panels).toEqual(["task-tab-reply", "task-tab-overview", "task-tab-work", "task-tab-review", "task-tab-turns"]);
  });

  test("权限预设弹窗标题位于 #header 的 .dlg-title", async () => {
    mountDetail(detailCtx());
    await flush();
    const title = [...document.querySelectorAll(".dlg-title")].map((el) => el.textContent.trim());
    expect(title).toContain("权限预设");
  });

  test("Agent 不支持恢复历史会话时禁用「继续会话」按钮并显示原因", async () => {
    const ctx = detailCtx({
      sel: ref(baseTask({ status: "review", agent: "antigravity", session_id: "s-1" })),
      canResume: () => true,
      canResumeAgent: () => false,
      resumeBlockReason: () => "Antigravity 不支持恢复历史会话，请改用重新派发",
    });
    mountDetail(ctx);
    await flush();
    const btn = [...document.querySelectorAll("m3e-button")].find((el) =>
      el.textContent.includes("继续会话")
    );
    expect(btn).toBeTruthy();
    expect(btn.hasAttribute("disabled") || btn.disabled).toBe(true);
    expect(btn.getAttribute("title")).toContain("不支持恢复历史会话");
  });

  test("非执行中状态禁用「发送补充信息」按钮", async () => {
    const ctx = detailCtx({
      sel: ref(baseTask({ status: "review", agent: "opencode", session_id: "s-1" })),
    });
    mountDetail(ctx);
    await flush();
    const btn = [...document.querySelectorAll("m3e-button")].find((el) =>
      el.textContent.includes("发送补充信息")
    );
    expect(btn).toBeTruthy();
    expect(btn.hasAttribute("disabled") || btn.disabled).toBe(true);
  });
});
