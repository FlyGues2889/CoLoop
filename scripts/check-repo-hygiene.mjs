/**
 * check-repo-hygiene.mjs —— 仓库可移植性 / 隐私治理扫描（零依赖，Node 22）。
 *
 * 用法：
 *   node scripts/check-repo-hygiene.mjs            扫描全部被跟踪文件，命中即按退出码判定
 *   node scripts/check-repo-hygiene.mjs --list     （默认行为）逐行打印命中清单
 *   node scripts/check-repo-hygiene.mjs --json    输出 JSON 清单
 *
 * 扫描口径：
 *   - 仅扫描 `git ls-files` 跟踪的文件；二进制 / 空文件按扩展名与空字节跳过；
 *   - 命中以下任一类即记为一条问题：
 *       a. 本机用户目录：`C:\Users\...` / `C:/Users/...`（大小写不敏感）；
 *       b. 盘符绝对路径：`E:\demo`、`D:/foo` 等（URL scheme、正则字面量、示例占位路径已排除）；
 *       c. 本机用户名：`LviFly`（大小写不敏感）；
 *       d. 凭据 / token：GitHub PAT（ghp_/gho_/ghu_/ghs_/ghr_/github_pat_）、
 *          AWS Access Key（AKIA…）、PEM 私钥头。
 *
 * 判定规则：
 *   - 非 Rust 文件命中 → 阻塞，退出码 1；
 *   - `.rs` 文件命中 → 归入「留给 Rust Agent」清单，仅告警、不判失败
 *     （Rust 侧由专门 Agent 治理；可用环境变量 COLOOP_HYGIENE_FAIL_ON_RUST=1 改为阻塞）。
 */
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = fileURLToPath(new URL(".", import.meta.url));
const ROOT = join(__dirname, "..");

const args = process.argv.slice(2);
const asJson = args.includes("--json");
const asList = args.includes("--list"); // 显式列出清单（默认行为）
const failOnRust = process.env.COLOOP_HYGIENE_FAIL_ON_RUST === "1";

/* ---- 豁免：路径片段（POSIX 风格，相对仓库根） ----
 * 第三方打包库自带正则、许可证 URL 与命名空间声明，不属于本仓库治理范围；
 * 锁文件由依赖管理器生成，可能含注册表 URL，不视为个人路径。 */
const ALLOWLIST_FRAGMENTS = [
  "src/lib/vendor/",
  "pnpm-lock.yaml",
  "Cargo.lock",
  "scripts/check-repo-hygiene.mjs",
];

/* ---- 逐行扫描的文本扩展名；图标 / 字体 / 图片等二进制不在其中 ---- */
const TEXT_EXT = new Set([
  ".md", ".js", ".mjs", ".ts", ".vue", ".css", ".json",
  ".toml", ".yml", ".yaml", ".py", ".html", ".svg", ".rs", ".sh",
]);

/* ---- 规则定义 ---- */
const CREDENTIAL_RULES = [
  { id: "github-token", label: "GitHub token", re: /\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9_]{20,}\b/g },
  { id: "github-pat", label: "GitHub fine-grained PAT", re: /\bgithub_pat_[A-Za-z0-9_]{20,}\b/g },
  { id: "aws-access-key", label: "AWS Access Key", re: /\bAKIA[0-9A-Z]{16}\b/g },
  { id: "private-key", label: "PEM 私钥", re: /-----BEGIN (?:RSA |OPENSSH |EC |DSA |PGP )?PRIVATE KEY-----/g },
];

const PLAIN_RULES = [
  { id: "user-home", label: "本机用户目录", re: /C:[\\/]Users[\\/]/ig },
  { id: "username", label: "本机用户名 LviFly", re: /LviFly/ig },
  ...CREDENTIAL_RULES,
];

/* 盘符绝对路径：先排除 URL scheme（http://、ws://、xmlns 等），再匹配单盘符 + 分隔符 */
const SCHEME_URL_RE = /[a-zA-Z][a-zA-Z0-9+.-]*:\/\/[^\s"'`)|<>]+/g;
const DRIVE_PATH_RE = /(?<![A-Za-z0-9+.-])[A-Za-z]:[\\/](?![\\/])[^\s"'`|*<>]+/g;
/* 示例占位路径（如 `C:/path/to/agent-acp.exe`）不是真实本机路径，豁免 */
const PLACEHOLDER_RE = /(^|[\\/])(path|example|placeholder)([\\/]|$)/i;

function listTrackedFiles() {
  const out = execFileSync(
    "git",
    ["-c", "core.quotePath=false", "ls-files", "-z"],
    { cwd: ROOT, encoding: "buffer" }
  );
  return out.toString("utf8").split("\0").filter(Boolean);
}

function isBinary(buf) {
  // 空字节判定二进制；woff2/ttf/png/ico 等即使进了扩展名集合也由此拦截
  return buf.includes(0);
}

function matchDrivePaths(line) {
  // 先剥掉 URL scheme 及其后续地址，避免把 http://host 误判为盘符路径
  const stripped = line.replace(SCHEME_URL_RE, "");
  const hits = [];
  for (const m of stripped.matchAll(DRIVE_PATH_RE)) {
    const text = m[0];
    if (PLACEHOLDER_RE.test(text)) continue;
    hits.push(text);
  }
  return hits;
}

function scanFile(relPath) {
  const abs = join(ROOT, relPath);
  let buf;
  try {
    buf = readFileSync(abs);
  } catch {
    return [];
  }
  if (buf.length === 0 || isBinary(buf)) return [];

  const text = buf.toString("utf8");
  const lines = text.split(/\r?\n/);
  const hits = [];

  lines.forEach((line, idx) => {
    const lineNo = idx + 1;
    for (const rule of PLAIN_RULES) {
      for (const m of line.matchAll(rule.re)) {
        hits.push({ rule: rule.id, label: rule.label, line: lineNo, match: m[0] });
      }
    }
    for (const p of matchDrivePaths(line)) {
      hits.push({ rule: "drive-path", label: "盘符绝对路径", line: lineNo, match: p });
    }
  });

  return hits;
}

const blocking = []; // 非 Rust 命中（阻塞）
const rustPending = []; // Rust 命中（留给 Rust Agent）

for (const rel of listTrackedFiles()) {
  const posix = rel.replace(/\\/g, "/");
  if (ALLOWLIST_FRAGMENTS.some((f) => posix.includes(f))) continue;
  // *.example 是配置模板，示例里允许出现示意盘符路径，不视为本机路径
  if (posix.endsWith(".example")) continue;
  const ext = posix.slice(posix.lastIndexOf("."));
  if (!TEXT_EXT.has(ext)) continue;

  const hits = scanFile(rel);
  if (hits.length === 0) continue;

  const entry = { file: posix, hits };
  if (posix.endsWith(".rs")) {
    rustPending.push(entry);
  } else {
    blocking.push(entry);
  }
}

function summarize(entry) {
  return entry.hits
    .map((h) => `  ${entry.file}:${h.line}: [${h.rule}] ${h.label} → ${h.match.slice(0, 80)}`)
    .join("\n");
}

if (asJson) {
  console.log(JSON.stringify({ blocking, rustPending }, null, 2));
} else {
  if (blocking.length === 0 && rustPending.length === 0) {
    console.log("仓库卫生检查通过：未发现本机路径 / 用户名 / 凭据形态。");
  } else {
    if (blocking.length > 0) {
      console.log(`## 阻塞项（非 Rust 文件，需清零）：${blocking.length} 个文件`);
      for (const e of blocking) console.log(summarize(e));
    }
    if (rustPending.length > 0) {
      console.log(`\n## 留给 Rust Agent（.rs 文件，暂不阻塞）：${rustPending.length} 个文件`);
      for (const e of rustPending) console.log(summarize(e));
      console.log("\n注：Rust 侧个人路径由专门 Agent 治理；COLOOP_HYGIENE_FAIL_ON_RUST=1 可改为阻塞。");
    }
  }
}

const hasBlocking = blocking.length > 0;
const hasRust = rustPending.length > 0;
if (hasBlocking || (failOnRust && hasRust)) process.exit(1);
process.exit(0);
