/**
 * check-release.mjs —— release workflow 构建前的发布门禁校验（零依赖，Node 22）。
 *
 * 用法：
 *   node scripts/check-release.mjs <v0.4.0>   位置参数传 tag
 *   TAG=v0.4.0 node scripts/check-release.mjs  或用环境变量 TAG
 *
 * 校验项：
 *   1. tag 符合 `v<semver>` 写法；
 *   2. tag 对应 semver 与 package.json / src-tauri/Cargo.toml / src-tauri/tauri.conf.json
 *      / src-tauri/Cargo.lock（coloop 包）四处版本全部一致；
 *   3. CHANGELOG.md 存在该 tag 对应段落（标题兼容 `## v0.4.0` 与 `## 0.4.0`），且段落非空。
 *
 * 任一项失败：打印清晰原因，非 0 退出。
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = fileURLToPath(new URL(".", import.meta.url));
const ROOT = join(__dirname, "..");

const PACKAGE_JSON = join(ROOT, "package.json");
const CARGO_TOML = join(ROOT, "src-tauri", "Cargo.toml");
const TAURI_CONF = join(ROOT, "src-tauri", "tauri.conf.json");
const CARGO_LOCK = join(ROOT, "src-tauri", "Cargo.lock");
const CHANGELOG = join(ROOT, "CHANGELOG.md");

const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)$/;

function fail(msg) {
  console.error(`check-release: ${msg}`);
  process.exit(1);
}

function resolveTag(argv) {
  const positional = argv.slice(2).find((a) => !a.startsWith("--"));
  const tag = positional || process.env.TAG;
  if (!tag) fail("缺少 tag（位置参数或环境变量 TAG）");
  return tag;
}

function readCargoTomlVersion(text) {
  const lines = text.split(/\r?\n/);
  let inPackage = false;
  for (const line of lines) {
    if (/^\s*\[package\]\s*$/.test(line)) {
      inPackage = true;
      continue;
    }
    if (inPackage && /^\s*\[[^\]]+\]/.test(line)) break;
    if (inPackage) {
      const m = /^\s*version\s*=\s*"([^"]*)"/.exec(line);
      if (m) return m[1];
    }
  }
  throw new Error("Cargo.toml 中未找到 [package] version");
}

function readCargoLockVersion(text) {
  const m = /\[\[package\]\]\r?\nname = "coloop"\r?\nversion = "([^"]*)"/.exec(text);
  if (!m) throw new Error("Cargo.lock 中未找到 name = \"coloop\" 的 package");
  return m[1];
}

function readCurrentVersions() {
  const pkg = JSON.parse(readFileSync(PACKAGE_JSON, "utf8"));
  const toml = readFileSync(CARGO_TOML, "utf8");
  const conf = JSON.parse(readFileSync(TAURI_CONF, "utf8"));
  const lock = readFileSync(CARGO_LOCK, "utf8");
  return [
    { label: "package.json", version: pkg.version },
    { label: "src-tauri/Cargo.toml", version: readCargoTomlVersion(toml) },
    { label: "src-tauri/tauri.conf.json", version: conf.version },
    { label: "src-tauri/Cargo.lock", version: readCargoLockVersion(lock) },
  ];
}

function changelogSection(version) {
  const md = readFileSync(CHANGELOG, "utf8").replace(/\r\n/g, "\n");
  const lines = md.split("\n");
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const head = new RegExp(`^##\\s+v?${escaped}(?=\\s|$)`);
  const start = lines.findIndex((line) => head.test(line));
  if (start < 0) {
    return { ok: false, reason: `CHANGELOG.md 没有 ${version} 对应段落（标题兼容 ## v${version} / ## ${version}）` };
  }
  let end = lines.findIndex((line, index) => index > start && /^##\s/.test(line));
  if (end < 0) end = lines.length;
  const section = lines.slice(start, end).join("\n").trim();
  if (!section) return { ok: false, reason: `CHANGELOG.md 中 ${version} 段落为空` };
  return { ok: true, section };
}

function main() {
  const tag = resolveTag(process.argv);
  const tagMatch = /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)$/.exec(tag);
  if (!tagMatch) {
    fail(`tag ${tag} 不符合 v<semver> 写法（示例：v0.4.0）`);
  }
  const version = tagMatch[1];
  if (!SEMVER_RE.test(version)) fail(`tag ${tag} 不是合法 semver`);

  let current;
  try {
    current = readCurrentVersions();
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }

  const mismatches = current.filter((entry) => entry.version !== version);
  if (mismatches.length > 0) {
    for (const entry of mismatches) {
      console.error(`${entry.label}: 当前 ${entry.version ?? "（缺失）"}，期望 ${version}`);
    }
    fail(`tag ${tag} 与仓库版本不一致（${mismatches.length} 处）`);
  }

  let notes;
  try {
    notes = changelogSection(version);
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }
  if (!notes.ok) fail(notes.reason);

  console.log(`check-release 通过：tag ${tag}，四处版本一致，CHANGELOG 段落 ${notes.section.length} 字符`);
}

main();
