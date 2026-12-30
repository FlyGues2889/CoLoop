import { describe, test, expect } from "vitest";
import { ref } from "vue";
import { mount } from "@vue/test-utils";
import TaskList from "../../src/components/tasks/TaskList.vue";
import { TASK_PAGE } from "../../src/components/tasks/taskContext.js";

function makeTask(over = {}) {
  return {
    id: 1,
    title: "整理验收标准",
    status: "completed",
    agent: "cli-a",
    goal: "",
    acceptance: [],
    changed_files: [],
    updated_at: 1700000000,
    permission_preset: "auto",
    settlement: { state: "complete", done: 2, failed: 0, interrupted: 0, uncertain: 0, pending: 0 },
    ...over,
  };
}

function makeCtx(over = {}) {
  const tasks = ref([]);
  const shownTasks = ref([]);
  const visible = ref([]);
  const base = {
    tasks,
    shownTasks,
    visible,
    search: ref(""),
    filter: ref("all"),
    selectedId: ref(""),
    hasMoreVisible: ref(false),
    remainingVisible: ref(0),
    CATEGORY_ICONS: {},
    agentName: (a) => (typeof a === "object" ? a?.display || a?.id : a) || "未知",
    ago: () => "刚刚",
    fullTime: () => "2026-01-01 10:00",
    contractOf: () => null,
    goalSummary: (g) => g || "",
    showGoalLine: () => false,
    statusOf: (s) => ({ cls: "neutral", icon: "help", label: s || "" }),
    taskAcceptanceDone: (t) => (t.acceptance || []).filter((a) => a.done).length,
    taskCategory: () => "",
    taskListHiddenTitle: () => "",
    taskTitle: (t) => t.title || `#${t.id}`,
    loadMoreTasks: () => {},
    pickTask: () => {},
    selection: {
      active: false,
      handleClick: () => false,
      contextTarget: () => "single",
      orderedSelectedIds: [],
      isSelected: () => false,
    },
    hub: { taskOf: () => null, singleMenu() {}, batchMenu() {} },
  };
  return { ctx: { ...base, ...over }, refs: { tasks, shownTasks, visible } };
}

function mountList(ctx) {
  return mount(TaskList, { global: { provide: { [TASK_PAGE]: ctx } } });
}

describe("TaskList 信息分层", () => {
  test("归档行：行1 归档图标 + 状态 chip，meta 行带预设徽标，结算 chip 在 sub 行左侧开头", () => {
    const task = makeTask({ archived: true });
    const { ctx, refs } = makeCtx();
    refs.tasks.value = [task];
    refs.shownTasks.value = [task];
    refs.visible.value = [task];
    const wrapper = mountList(ctx);

    const trail = wrapper.find(".trail");
    expect(trail.exists()).toBe(true);
    // 行 1：归档图标 + StatusChip
    expect(trail.find(".tk-archived").exists()).toBe(true);
    expect(trail.find(".tk-archived").text().trim()).toBe("archive");
    expect(trail.find(".status-pill").exists()).toBe(true);

    // meta 行：预设徽标（tk-preset），不含结算 chip
    const metaLine = wrapper.find(".tk-meta-line");
    expect(metaLine.exists()).toBe(true);
    expect(metaLine.find(".tk-preset").exists()).toBe(true);
    expect(metaLine.find(".tk-preset").text()).toContain("自动");
    expect(metaLine.find(".settlement-chip").exists()).toBe(false);

    // sub 行：结算 chip 位于最左侧（.tk-metrics 之前）
    const subLine = wrapper.find(".tk-sub");
    expect(subLine.exists()).toBe(true);
    expect(subLine.find(".settlement-chip").exists()).toBe(true);
    expect(subLine.element.firstElementChild?.classList.contains("settlement-chip")).toBe(true);
  });

  test("未归档任务不渲染归档图标", () => {
    const task = makeTask({ archived: false });
    const { ctx, refs } = makeCtx();
    refs.tasks.value = [task];
    refs.shownTasks.value = [task];
    refs.visible.value = [task];
    const wrapper = mountList(ctx);
    expect(wrapper.find(".tk-archived").exists()).toBe(false);
  });

  test("无任务时渲染空态「暂无任务」", () => {
    const { ctx } = makeCtx();
    const wrapper = mountList(ctx);
    expect(wrapper.find(".empty").exists()).toBe(true);
    expect(wrapper.find(".empty-title").text()).toBe("暂无任务");
  });

  test("有搜索词但无匹配时渲染「没有匹配的任务」", () => {
    const { ctx } = makeCtx({ search: ref("不存在的词") });
    const wrapper = mountList(ctx);
    expect(wrapper.find(".empty-title").text()).toBe("没有匹配的任务");
  });
});
