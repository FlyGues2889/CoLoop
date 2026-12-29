import { test, expect } from "./fixtures.js";

/* 应用启动后等待主框架（导航轨道）渲染出来，避开启动门 / 配对 / 失败兜底屏。 */
async function gotoApp(page) {
  await page.goto("/");
  await page.locator("#nav-map").waitFor({ state: "visible", timeout: 15_000 });
}

test.describe("应用外壳冒烟", () => {
  test("首屏渲染标题与主导航", async ({ page }) => {
    await gotoApp(page);
    await expect(page.locator(".tb-name")).toHaveText("CoLoop");
    const navIds = ["map", "tasks", "contracts", "branches", "knowledge", "settings"];
    for (const id of navIds) {
      await expect(page.locator("#nav-" + id)).toBeVisible();
    }
  });

  test("懒加载分页可切换（设置 / 知识库）", async ({ page }) => {
    await gotoApp(page);
    await page.locator("#nav-settings").click();
    await expect(page.locator(".settings-page")).toBeVisible();
    await page.locator("#nav-knowledge").click();
    await expect(page.locator(".stage").first()).toBeVisible();
  });

  test("命令面板：斜杠打开、过滤、回车执行一次导航", async ({ page }) => {
    await gotoApp(page);
    await page.keyboard.press("/");
    const dialog = page.locator('[role="dialog"][aria-label="命令面板"]');
    await expect(dialog).toBeVisible();

    const input = page.locator(".palette-input input").first();
    await input.fill("设置");
    await expect(dialog.getByText("设置", { exact: true }).first()).toBeVisible();

    await page.keyboard.press("Enter");
    await expect(dialog).toBeHidden();
    await expect(page.locator(".settings-page")).toBeVisible();
  });
});

test.describe("任务详情冒烟", () => {
  test("打开 mock 任务，审查 / 回合页签切换且审查为空态", async ({ page }) => {
    await gotoApp(page);
    await page.locator("#nav-tasks").click();

    const row = page.locator(".tk-item", { hasText: "演示任务" }).first();
    await row.waitFor({ state: "visible", timeout: 15_000 });
    await row.click();

    const detail = page.locator(".detail-tabs");
    await detail.waitFor({ state: "visible", timeout: 15_000 });

    await detail.locator('m3e-tab:has-text("审查")').click();
    await expect(page.locator(".review-panel")).toBeVisible();
    await expect(page.locator(".empty-title", { hasText: "还没有审查记录" })).toBeVisible();

    await detail.locator('m3e-tab:has-text("回合")').click();
    await expect(page.locator(".turns-panel")).toBeVisible();
  });
});
