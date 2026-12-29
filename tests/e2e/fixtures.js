import { test as base, expect } from "@playwright/test";
import { mockInit } from "./mockService.js";

/* 每个用例注入本地服务 Mock（替换 WebSocket / 令牌），再导航到应用。 */
export const test = base.extend({
  page: async ({ page }, use) => {
    await page.addInitScript(mockInit);
    await use(page);
  },
});

export { expect };
