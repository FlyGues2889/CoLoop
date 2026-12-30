import { defineConfig } from "vitest/config";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";

const root = resolve(fileURLToPath(new URL(".", import.meta.url)));

/* 独立 Vitest 配置：不复用 vite.config.js（避免与 Tauri server / build 配置互相污染），
   但 Vue 编译的 isCustomElement 规则与 vite.config.js 保持一致：@m3e/web 的 m3e-* 是原生自定义元素。 */
export default defineConfig({
  root,
  publicDir: resolve(root, "public"),
  plugins: [
    vue({
      template: {
        // 单测里不重写模板里的公共资源 URL（/appIcon.svg 等），避免 vitest 把绝对路径当本地文件读取
        transformAssetUrls: false,
        compilerOptions: {
          isCustomElement: (tag) => tag.startsWith("m3e-"),
        },
      },
    }),
  ],
  test: {
    environment: "happy-dom",
    setupFiles: ["./vitest.setup.js"],
    // Windows / CI 下单 worker 串行，避免并发 fork 启动超时；isolate 保持开启以隔离各测试文件的 vi.mock 与模块缓存
    // （防止经 src/lib/rpc.js 间接导入的 src/lib/tauri.js 等被上一文件 mock 实例污染）
    pool: "forks",
    maxWorkers: 1,
    minWorkers: 1,
    isolate: true,
    include: [
      "tests/frontend/**/*.test.mjs",
      "tests/unit/**/*.test.{js,mjs}",
    ],
    coverage: {
      provider: "v8",
      // 只统计业务源码；vendor 第三方副本、样式、测试本身不纳入
      include: ["src/**/*.{js,vue}"],
      exclude: ["src/lib/vendor/**", "src/**/*.css"],
      // 门槛按当前基线（v8 全量：语句 10.31 / 分支 9.24 / 函数 7.95 / 行 10.84）取整下调；后续不得低于该值
      thresholds: {
        lines: 10,
        functions: 7,
        statements: 10,
        branches: 9,
      },
    },
  },
});
