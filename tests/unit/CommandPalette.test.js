import { describe, test, expect, vi, beforeEach, afterEach } from "vitest";
import { nextTick } from "vue";
import { mount } from "@vue/test-utils";
import CommandPalette from "../../src/components/CommandPalette.vue";

function mountPalette(provide = {}) {
  const go = vi.fn();
  const openNewTask = vi.fn();
  const openActivity = vi.fn();
  const wrapper = mount(CommandPalette, {
    global: {
      provide: {
        go,
        openNewTask,
        openActivity,
        project: { root: "", projects: [], refresh: async () => {}, switchTo: async () => {} },
        ...provide,
      },
    },
  });
  return { wrapper, go, openNewTask, openActivity };
}

function key(type, target) {
  const ev = new KeyboardEvent("keydown", { key: type, bubbles: true });
  (target || document).dispatchEvent(ev);
}

const labels = () => [...document.querySelectorAll(".palette-label")].map((el) => el.textContent.trim());

describe("CommandPalette", () => {
  beforeEach(() => {
    const theme = document.createElement("div");
    theme.id = "theme";
    document.body.appendChild(theme);
  });

  afterEach(() => {
    document.getElementById("theme")?.remove();
  });

  test("按 / 打开面板，面板投递到 #theme", async () => {
    mountPalette();
    expect(document.querySelector("#theme .palette-scrim")).toBeFalsy();
    key("/");
    await nextTick();
    expect(document.querySelector("#theme .palette-scrim")).toBeTruthy();
    expect(document.querySelector("#theme .palette-panel")).toBeTruthy();
  });

  test("初始命令列表包含页面导航命令", async () => {
    mountPalette();
    key("/");
    await nextTick();
    expect(labels()).toEqual(expect.arrayContaining(["地图", "任务", "设置"]));
  });

  test("输入关键词过滤命令", async () => {
    mountPalette();
    key("/");
    await nextTick();
    const input = document.querySelector(".palette-input");
    input.value = "地图";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await nextTick();
    expect(labels()).toEqual(["地图"]);
  });

  test("方向键移动选中，回车执行选中命令并关闭", async () => {
    const { go } = mountPalette();
    key("/");
    await nextTick();
    // 下移到第二条命令
    key("ArrowDown");
    await nextTick();
    const items = [...document.querySelectorAll("m3e-list-item")];
    expect(items[1].getAttribute("aria-selected")).toBe("true");

    // 过滤到单条导航命令后回车，触发对应导航并关闭面板
    const input = document.querySelector(".palette-input");
    input.value = "地图";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await nextTick();
    key("Enter");
    await nextTick();
    expect(go).toHaveBeenCalledWith("map");
    expect(document.querySelector("#theme .palette-scrim")).toBeFalsy();
  });

  test("Esc 关闭面板", async () => {
    mountPalette();
    key("/");
    await nextTick();
    expect(document.querySelector("#theme .palette-scrim")).toBeTruthy();
    key("Escape");
    await nextTick();
    expect(document.querySelector("#theme .palette-scrim")).toBeFalsy();
  });

  test("在输入框内打 / 不触发面板", async () => {
    mountPalette();
    const input = document.createElement("input");
    input.type = "text";
    document.body.appendChild(input);
    key("/", input);
    await nextTick();
    expect(document.querySelector("#theme .palette-scrim")).toBeFalsy();
    input.remove();
  });
});
