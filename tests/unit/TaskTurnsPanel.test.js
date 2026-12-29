import { describe, test, expect, vi, afterEach } from "vitest";
import { nextTick, ref } from "vue";
import { mount } from "@vue/test-utils";
import TaskTurnsPanel from "../../src/components/tasks/TaskTurnsPanel.vue";
import { TASK_PAGE } from "../../src/components/tasks/taskContext.js";

const Stub = { template: "<div></div>" };

function makeCtx(over = {}) {
  const sel = ref({
    id: 1,
    title: "回合任务",
    status: "completed",
    settlement: { state: "complete", done: 2, failed: 0, interrupted: 0, uncertain: 0, pending: 0 },
  });
  return {
    sel,
    detailTab: ref("turns"),
    taskTitle: (t) => t?.title || "",
    ago: () => "刚刚",
    fullTime: () => "2026-01-01 10:00",
    baseName: (p) => String(p).split("/").pop(),
    turnsById: ref({}),
    journalOf: () => ({ events: [], outbox: [], turn_ended_at: 0, finalized_at: 0, loading: false, loaded: true, error: "" }),
    revertingOf: () => 0,
    expandedOf: () => 0,
    diffOf: () => ({ loading: false, diff: "", error: "" }),
    loadTurns: vi.fn(),
    loadJournal: vi.fn(),
    toggleDiff: vi.fn(),
    revertAsk: ref(null),
    askRevert: vi.fn(),
    cancelRevert: vi.fn(),
    confirmRevert: vi.fn(),
    ...over,
  };
}

function mountPanel(ctx) {
  return mount(TaskTurnsPanel, {
    attachTo: document.body,
    global: {
      provide: { [TASK_PAGE]: ctx },
      stubs: { DiffViewer: Stub },
    },
  });
}

async function flush() {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
  await nextTick();
}

describe("TaskTurnsPanel", () => {
  afterEach(() => { document.body.innerHTML = ""; });

  test("有结算状态时展示收尾结算行与结算 chip", async () => {
    mountPanel(makeCtx());
    await flush();
    const headings = [...document.querySelectorAll(".turns-panel .fl-title, .turns-panel .material-symbols-rounded")];
    expect(document.body.textContent).toContain("收尾结算");
    expect(document.querySelector(".settlement-chip")).toBeTruthy();
  });

  test("无检查点时显示空态「首轮执行结束后会自动保存。」", async () => {
    mountPanel(makeCtx());
    await flush();
    expect(document.body.textContent).toContain("首轮执行结束后会自动保存。");
  });

  test("无运行记录时显示空态「还没有运行记录：派发或继续会话后会写入事件日志。」", async () => {
    mountPanel(makeCtx());
    await flush();
    expect(document.body.textContent).toContain("还没有运行记录：派发或继续会话后会写入事件日志。");
  });
});
