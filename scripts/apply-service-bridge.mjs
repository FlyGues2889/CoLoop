#!/usr/bin/env node
/* 批量 import 改写：把前端直连 Tauri 原生 API 的导入替换为服务桥兼容门面。
   - `@tauri-apps/api/core` 的 `invoke`       → `src/lib/tauri.js`（invoke 门面）
   - `@tauri-apps/api/event` 的 `listen`/`emit` → `src/lib/events.js`（listen 门面）

   用法（仓库根目录执行）：
     node scripts/apply-service-bridge.mjs
   幂等：重复执行不会重复改写；已是门面导入的文件保持原样。
   排除：`src/lib/service.js` 保留唯一一处直连原生 invoke（取 service_info），不改写；
   `src/lib/tauri.js`、`src/lib/events.js` 自身是门面，也不改写。

   注意：`@tauri-apps/api/window`（窗口控制）与 `@tauri-apps/plugin-opener` 不在本脚本范围。
*/

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, relative, dirname, extname } from "node:path";

const root = process.cwd();
const srcDir = join(root, "src");
const libDir = join(srcDir, "lib");

const EXCLUDE_REL = new Set([
  "src/lib/service.js",
  "src/lib/tauri.js",
  "src/lib/events.js",
]);
const EXTS = new Set([".js", ".vue"]);

const CORE_IMPORT_RE = /import\s*\{([^}]*)\}\s*from\s*["']@tauri-apps\/api\/core["']\s*;?/g;
const EVENT_IMPORT_RE = /import\s*\{([^}]*)\}\s*from\s*["']@tauri-apps\/api\/event["']\s*;?/g;

function walk(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else if (EXTS.has(extname(entry.name))) out.push(full);
  }
  return out;
}

function relToRoot(file) {
  return relative(root, file).split("\\").join("/");
}

function facadeSpecifier(file, api) {
  const facade = api === "core" ? "tauri.js" : "events.js";
  const rel = relative(dirname(file), join(libDir, facade)).split("\\").join("/");
  return rel.startsWith(".") ? rel : `./${rel}`;
}

function rewrite(content, file) {
  let next = content;
  next = next.replace(CORE_IMPORT_RE, (_m, names) => {
    return `import {${names}} from "${facadeSpecifier(file, "core")}";`;
  });
  next = next.replace(EVENT_IMPORT_RE, (_m, names) => {
    return `import {${names}} from "${facadeSpecifier(file, "event")}";`;
  });
  return next;
}

function main() {
  const files = walk(srcDir);
  const changed = [];
  let skippedExcluded = 0;

  for (const file of files) {
    const rel = relToRoot(file);
    if (EXCLUDE_REL.has(rel)) {
      skippedExcluded += 1;
      continue;
    }
    const original = readFileSync(file, "utf8");
    if (!CORE_IMPORT_RE.test(original) && !EVENT_IMPORT_RE.test(original)) {
      CORE_IMPORT_RE.lastIndex = 0;
      EVENT_IMPORT_RE.lastIndex = 0;
      continue;
    }
    CORE_IMPORT_RE.lastIndex = 0;
    EVENT_IMPORT_RE.lastIndex = 0;
    const next = rewrite(original, file);
    if (next === original) continue;
    writeFileSync(file, next, "utf8");
    changed.push(rel);
  }

  /* 残留检查：除排除文件外，不应再有 core / event 原生 API 导入 */
  const residual = [];
  for (const file of files) {
    const rel = relToRoot(file);
    if (EXCLUDE_REL.has(rel)) continue;
    const content = readFileSync(file, "utf8");
    if (/from\s*["']@tauri-apps\/api\/(core|event)["']/.test(content)) {
      residual.push(rel);
    }
  }

  console.log(`改写完成：${changed.length} 个文件`);
  for (const rel of changed) console.log(`  ${rel}`);
  if (skippedExcluded) console.log(`排除文件（保留原生 invoke）：${skippedExcluded} 个`);
  if (residual.length === 0) {
    console.log("残留检查：@tauri-apps/api/core、@tauri-apps/api/event 未改写残留 0 处。");
  } else {
    console.warn(`残留检查：${residual.length} 个文件仍有原生 API 导入：`);
    for (const rel of residual) console.warn(`  ${rel}`);
    process.exitCode = 1;
  }
}

main();
