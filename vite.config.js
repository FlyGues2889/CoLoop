import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [
    vue({
      template: {
        compilerOptions: {
          // @m3e/web 组件是原生自定义元素，交给浏览器升级，不走 Vue 组件解析
          isCustomElement: (tag) => tag.startsWith("m3e-"),
        },
      },
    }),
  ],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },

  build: {
    rollupOptions: {
      output: {
        // 共享第三方运行时与 vendored 重型库拆成独立 chunk，不压进入口 chunk；
        // 各分页视图与终端 / markdown 渲染仍由动态 import 按需拉取。
        manualChunks(id) {
          if (id.includes("vendor/marked.esm.js")) return "marked";
          if (id.includes("vendor/purify.es.mjs")) return "purify";
          if (!id.includes("node_modules")) return;
          if (id.includes("@vue/") || id.includes("/vue/")) return "vendor-vue";
          if (id.includes("@m3e/web")) return "vendor-m3e";
          if (id.includes("@tauri-apps")) return "vendor-tauri";
          return;
        },
      },
    },
  },
}));
