import { describe, test, expect, vi, afterEach } from "vitest";
import { nextTick, ref } from "vue";
import { mount } from "@vue/test-utils";
import TaskReviewPanel from "../../src/components/tasks/TaskReviewPanel.vue";
import { TASK_PAGE } from "../../src/components/tasks/taskContext.js";

const Stub = { template: "<div></div>" };

function makeCtx(over = {}) {
  return {
    sel: ref({ id: 1, title: "审查任务" }),
    scope: ref("turn"),
    turn: ref(null),
    files: ref([]),
    diff: ref(""),
    loading: ref(false),
    error: ref(""),
    selectedPath: ref(""),
    leftMode: ref("list"),
    treeEntries: ref([]),
    treePath: ref(""),
    treeTruncated: ref(false),
    treeLoading: ref(false),
    treeFile: ref(null),
    terminalAlive: ref(false),
    loadReview: vi.fn(),
    selectFile: vi.fn(),
    loadTree: vi.fn(),
    openTreeEntry: vi.fn(),
    openTerminal: vi.fn(),
    openPr: vi.fn(),
    turnsOf: () => ({ turns: [] }),
    loadTurns: vi.fn(),
    ...over,
  };
}

function mountPanel(ctx) {
  return mount(TaskReviewPanel, {
    attachTo: document.body,
    global: {
      provide: { [TASK_PAGE]: ctx },
      stubs: { TaskReviewFiles: Stub, DiffViewer: Stub, TaskTerminalDrawer: Stub, TaskPrDialog: Stub },
    },
  });
}

async function flush() {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
  await nextTick();
}

describe("TaskReviewPanel", () => {
  afterEach(() => { document.body.innerHTML = ""; });

  test("无检查点错误时显示空态「还没有审查记录」", async () => {
    const ctx = makeCtx({ error: ref("还没有回合检查点") });
    mountPanel(ctx);
    await flush();
    expect(document.querySelector(".empty-title").textContent).toBe("还没有审查记录");
  });

  test("无文件、无差异、无预览时显示空态「还没有审查记录」", async () => {
    mountPanel(makeCtx());
    await flush();
    expect(document.querySelector(".empty-title").textContent).toBe("还没有审查记录");
  });
});
