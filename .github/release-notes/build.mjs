/**
 * build.mjs —— 生成 Release 正文（零依赖，Node 22）。
 *
 * 环境变量：
 *   TAG       发布 tag（如 v0.4.0），必填
 *   EXE_PATH  本地 exe 路径（有则计算其 SHA256）；与 SHA256 二选一
 *   SHA256    直接给定 SHA256 十六进制；与 EXE_PATH 二选一
 *
 * 正文：首行 `sha256: <hex>`（供应用内更新做完整性校验），随后是 CHANGELOG 中对应版本段落。
 * CHANGELOG 标题兼容 `## v0.4.0` 与 `## 0.4.0`，tag 带不带 v 前缀都能匹配。
 */
import { readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";

const tag = process.env.TAG;
if (!tag) {
  console.error("TAG is required");
  process.exit(1);
}

let sha = process.env.SHA256 || "";
const exePath = process.env.EXE_PATH;
if (!sha && exePath) {
  sha = createHash("sha256").update(readFileSync(exePath)).digest("hex");
}
if (!sha) {
  console.error("缺少 SHA256：请提供 SHA256 环境变量或 EXE_PATH 指向已构建的 exe");
  process.exit(1);
}

// 去掉 tag 前缀的 v 后再匹配标题，兼容 `## v0.4.0` 与 `## 0.4.0`
const version = tag.replace(/^v/, "");
const md = readFileSync("CHANGELOG.md", "utf8").replace(/\r\n/g, "\n");
const lines = md.split("\n");
const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const head = new RegExp(`^##\\s+v?${escaped}(?=\\s|$)`);
const start = lines.findIndex((line) => head.test(line));
if (start < 0) {
  console.error(`CHANGELOG.md has no section for ${tag}`);
  process.exit(1);
}
let end = lines.findIndex((line, index) => index > start && /^##\s/.test(line));
if (end < 0) end = lines.length;
const section = lines.slice(start, end).join("\n").trim();
if (!section) {
  console.error(`empty section for ${tag}`);
  process.exit(1);
}

const intro = readFileSync(".github/release-notes/intro.md", "utf8").replace(/\r\n/g, "\n");
let body = intro.replace("{{SECTION}}", section);
body = `sha256: ${sha}\n\n${body}`;

writeFileSync("release-notes.md", body, "utf8");
console.log(`body=${body.length} section=${section.length} sha=${sha.slice(0, 12)}`);
