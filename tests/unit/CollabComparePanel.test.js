import { describe, test, expect, vi, beforeEach, afterEach } from "vitest";
import { nextTick } from "vue";
import { mount } from "@vue/test-utils";
import CollabComparePanel from "../../src/components/tasks/CollabComparePanel.vue";
import { TASK_PAGE } from "../../src/components/tasks/taskContext.js";

/* 面板数据/异步动作由 useCollabPanel 持有；单测在这一层打桩，聚焦组件自身的展示与弹窗。 */
const { panelState } = vi.hoisted(() => ({
  panelState: {
    batches: [],
    hasBatches: false,
    loading: false,
    load() {},
    promote() {},
    cancelBatch() {},
    isBusy() { return false; },
  },
}));
vi.mock("../../src/composables/useCollabPanel.js", () => ({ useCollabPanel: () => panelState }));

function makeCtx(over = {}) {
  return {
    proj: { root: "/proj" },
    tasks: { value: [] },
    agentName: (a) => a || "未知",
    statusOf: () => ({ cls: "neutral", icon: "help", label: "completed" }),
    fmtTime: () => "2026-01-01 10:00",
    taskTitle: (t) => t?.title || (t ? `#${t.id}` : ""),
    openTask: vi.fn(),
    work: { refreshTasks: vi.fn() },
    ...over,
  };
}

function mountPanel(ctx) {
  return mount(CollabComparePanel, {
    attachTo: document.body,
    global: { provide: { [TASK_PAGE]: ctx } },
  });
}

async function flush() {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
  await nextTick();
}

describe("CollabComparePanel", () => {
  beforeEach(() => {
    const empty = [];
    empty.value = empty; // 兼容组件内 panel.batches.value 的读取
    panelState.batches = empty;
    panelState.hasBatches = false;
    panelState.loading = false;
  });
  afterEach(() => { document.body.innerHTML = ""; });

  test("无批次时显示空态「还没有对比批次」", async () => {
    mountPanel(makeCtx());
    await flush();
    expect(document.querySelector(".empty-title").textContent).toBe("还没有对比批次");
  });

  test("批次无标题时兜底显示「批次 N · n 个候选」", async () => {
    const arr = [
      {
        batchId: "b1",
        createdAt: 1700000000,
        tasks: [{ id: 901, title: "候选 A", agent: "cli-a" }, { id: 902, title: "候选 B", agent: "cli-a" }],
      },
    ];
    arr.value = arr; // 兼容组件内 panel.batches.value 的读取
    panelState.batches = arr;
    panelState.hasBatches = true;
    mountPanel(makeCtx());
    await flush();
    const title = document.querySelector(".batch-list .fl-title");
    expect(title.textContent.trim()).toBe("批次 1 · 2 个候选");
  });

  test("采用确认弹窗标题位于 #header 的 .dlg-title", async () => {
    mountPanel(makeCtx());
    await flush();
    const titles = [...document.querySelectorAll(".dlg-title")].map((el) => el.textContent.trim());
    expect(titles).toContain("采用该候选为主任务？");
  });
});
