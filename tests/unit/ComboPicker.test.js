import { describe, test, expect, vi, beforeEach, afterEach } from "vitest";
import { nextTick } from "vue";
import { mount } from "@vue/test-utils";
import ComboPicker from "../../src/components/combos/ComboPicker.vue";

vi.mock("../../src/lib/tauri.js", () => ({ invoke: vi.fn() }));
import { invoke } from "../../src/lib/tauri.js";

const agents = [{ id: "cli-a", display: "CLI A", exists: true, ok: true, expired: false }];

function mountPicker(over = {}) {
  return mount(ComboPicker, {
    attachTo: document.body,
    props: {
      root: "/proj",
      agents,
      form: { agent: "cli-a", model: "", thoughtLevel: "" },
      pickAgent: vi.fn(),
      setModel: vi.fn(),
      setThought: vi.fn(),
      modelOptions: () => [],
      thoughtOptions: () => [],
      ...over,
    },
  });
}

const options = () => [...document.querySelectorAll("m3e-option")].map((el) => el.textContent.trim());

async function flush() {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
  await nextTick();
}

describe("ComboPicker", () => {
  beforeEach(() => invoke.mockReset());
  afterEach(() => { document.body.innerHTML = ""; });

  test("无组合时下拉显示「暂无组合」", async () => {
    invoke.mockResolvedValue([]);
    mountPicker();
    await flush();
    expect(invoke).toHaveBeenCalledWith("combo_list", { root: "/proj" });
    expect(options()).toEqual(["暂无组合"]);
  });

  test("有组合未选时显示「未保存的配置」与已存组合名", async () => {
    invoke.mockResolvedValue([{ id: "c1", name: "日常组合", members: [{ agent: "cli-a" }] }]);
    mountPicker();
    await flush();
    expect(options()).toEqual(["未保存的配置", "日常组合"]);
  });

  test("保存新组合调用 combo_save", async () => {
    invoke.mockResolvedValue([{ id: "c1", name: "旧组合", members: [{ agent: "cli-old" }] }]);
    const wrapper = mountPicker();
    await flush();

    // 打开保存面板
    const saveBtn = [...document.querySelectorAll("m3e-button")].find((b) => b.textContent.includes("保存为组合"));
    saveBtn.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await flush();

    const nameInput = document.querySelector(".combo-name");
    nameInput.value = "新组合";
    nameInput.dispatchEvent(new Event("input", { bubbles: true }));
    await flush();

    const confirmBtn = [...document.querySelectorAll("m3e-button")].find((b) => b.textContent.includes("保存") && !b.textContent.includes("保存为"));
    confirmBtn.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await flush();

    expect(invoke).toHaveBeenCalledWith(
      "combo_save",
      expect.objectContaining({ root: "/proj", combo: expect.objectContaining({ name: "新组合" }) })
    );
    wrapper.unmount();
  });

  test("选中已存组合后删除调用 combo_delete", async () => {
    invoke.mockResolvedValue([{ id: "c1", name: "日常组合", members: [{ agent: "cli-a" }] }]);
    const wrapper = mountPicker();
    await flush();

    // 选中 c1
    const dropdown = document.querySelector("m3e-dropdown");
    dropdown.value = "c1";
    dropdown.dispatchEvent(new Event("change", { bubbles: true }));
    await flush();

    const deleteBtn = [...document.querySelectorAll("m3e-button")].find((b) => b.textContent.includes("删除"));
    expect(deleteBtn).toBeTruthy();
    deleteBtn.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await flush();

    expect(invoke).toHaveBeenCalledWith("combo_delete", { root: "/proj", id: "c1" });
    wrapper.unmount();
  });
});
