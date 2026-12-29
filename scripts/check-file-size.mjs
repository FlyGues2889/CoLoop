/**
 * check-file-size.mjs —— 源码单文件行数门禁（零依赖，Node 22）。
 *
 * 用法：
 *   node scripts/check-file-size.mjs            扫描源码，超限文件列入清单，默认超限退出码 1
 *   node scripts/check-file-size.mjs --list     （默认行为）逐文件打印行数
 *   node scripts/check-file-size.mjs --json     输出 JSON 清单
 *
 * 扫描范围（仅 `git ls-files` 跟踪文件）：
 *   - Rust：crates 下全部 .rs、src-tauri/src 下全部 .rs、src-tauri/build.rs
 *   - 前端：src 下全部 .js/.vue/.css/.mjs、scripts 下 .mjs
 *   - 测试：tests 下全部 .js/.mjs/.ts
 *
 * 豁免规则：
 *   - 生成物：文件头 10 行内含「自动生成 / generated」标记，或显式白名单内的文件；
 *   - 测试 fixture：路径含 `/fixtures/`；
 *   - 第三方打包库：src/lib/vendor/；
 *   - 构建产物 / 依赖目录：node_modules/、dist/、target/；锁文件不参与扫描。
 */
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = fileURLToPath(new URL(".", import.meta.url));
const ROOT = join(__dirname, "..");

const MAX_LINES = 800; // 单文件物理行数硬门禁

const args = process.argv.slice(2);
const asJson = args.includes("--json");
const asList = args.includes("--list"); // 显式列出清单（默认行为）

/* ---- 参与扫描的扩展名与目录前缀 ---- */
const RUST_EXT = new Set([".rs"]);
const FRONTEND_EXT = new Set([".js", ".vue", ".css", ".mjs"]);
const TEST_EXT = new Set([".js", ".mjs", ".ts"]);

/* ---- 豁免路径片段（POSIX 风格，相对仓库根） ---- */
const EXEMPT_FRAGMENTS = [
  "src/lib/vendor/", // 第三方打包库
  "/fixtures/",      // 测试固定 fixture
  "node_modules/",
  "dist/",
  "target/",
];

/* 显式生成物白名单（即使文件头标记缺失也豁免） */
const EXEMPT_FILES = new Set([
  "src/lib/rpcContract.generated.js",
  "crates/coloop-service/src/routes_table.rs",
]);

/* 生成物头标记：前 10 行内出现即视为自动生成 */
const GENERATED_RE = /自动生成|generated/i;

function listTrackedFiles() {
  const out = execFileSync(
    "git",
    ["-c", "core.quotePath=false", "ls-files", "-z"],
    { cwd: ROOT, encoding: "buffer" }
  );
  return out.toString("utf8").split("\0").filter(Boolean);
}

function inScope(rel) {
  const posix = rel.replace(/\\/g, "/");
  const ext = posix.slice(posix.lastIndexOf("."));

  if (posix.startsWith("crates/") || posix.startsWith("src-tauri/")) {
    return RUST_EXT.has(ext);
  }
  if (posix.startsWith("src/")) {
    return FRONTEND_EXT.has(ext);
  }
  if (posix.startsWith("scripts/")) {
    return ext === ".mjs";
  }
  if (posix.startsWith("tests/")) {
    return TEST_EXT.has(ext);
  }
  return false;
}

function isExempt(rel, headText) {
  const posix = rel.replace(/\\/g, "/");
  if (EXEMPT_FILES.has(posix)) return true;
  if (EXEMPT_FRAGMENTS.some((f) => posix.includes(f))) return true;
  return GENERATED_RE.test(headText);
}

function physicalLineCount(text) {
  const lines = text.split(/\r?\n/);
  return text.endsWith("\n") ? lines.length - 1 : lines.length;
}

const overLimit = [];
const scanned = [];

for (const rel of listTrackedFiles()) {
  const posix = rel.replace(/\\/g, "/");
  if (!inScope(posix)) continue;

  let text;
  try {
    text = readFileSync(join(ROOT, rel), "utf8");
  } catch {
    continue;
  }

  const head = text.split(/\r?\n/).slice(0, 10).join("\n");
  if (isExempt(posix, head)) continue;

  const count = physicalLineCount(text);
  scanned.push({ file: posix, lines: count });
  if (count > MAX_LINES) {
    overLimit.push({ file: posix, lines: count });
  }
}

overLimit.sort((a, b) => b.lines - a.lines);

if (asJson) {
  console.log(JSON.stringify({ maxLines: MAX_LINES, scanned: scanned.length, overLimit }, null, 2));
} else {
  if (overLimit.length === 0) {
    console.log(`文件行数检查通过：${scanned.length} 个源码文件均 ≤ ${MAX_LINES} 行。`);
  } else {
    console.log(`## 超限文件（> ${MAX_LINES} 行）：${overLimit.length} 个 / 已扫描 ${scanned.length} 个`);
    for (const e of overLimit) {
      console.log(`  ${e.file}: ${e.lines} 行`);
    }
  }
}

process.exit(overLimit.length > 0 ? 1 : 0);
