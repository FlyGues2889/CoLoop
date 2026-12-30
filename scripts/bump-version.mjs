/**
 * bump-version.mjs —— 同步版本号到四处（零依赖，Node 22）。
 *
 * 用法：
 *   node scripts/bump-version.mjs <x.y.z>      把版本号写到下列四处
 *   node scripts/bump-version.mjs --check <x.y.z> 校验四处是否一致，不一致非 0 退出并打印差异
 *
 * 同步位置：
 *   1. package.json（顶层 version）
 *   2. src-tauri/Cargo.toml（[package] version，不碰依赖版本）
 *   3. src-tauri/tauri.conf.json（顶层 version）
 *   4. src-tauri/Cargo.lock（仅 name = "coloop" 这个 package 的 version，不碰依赖版本）
 *
 * 口径：保留各文件原有缩进 / 换行风格；semver 校验；重复执行不产生 diff（幂等）。
 * 注意：本脚本不改 package.json 的 dependencies / devDependencies。
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = fileURLToPath(new URL(".", import.meta.url));
const ROOT = join(__dirname, "..");

const PACKAGE_JSON = join(ROOT, "package.json");
const CARGO_TOML = join(ROOT, "src-tauri", "Cargo.toml");
const TAURI_CONF = join(ROOT, "src-tauri", "tauri.conf.json");
const CARGO_LOCK = join(ROOT, "src-tauri", "Cargo.lock");

const SEMVER_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

function fail(msg) {
  console.error(`bump-version: ${msg}`);
  process.exit(1);
}

function parseArgs(argv) {
  const args = argv.slice(2);
  let check = false;
  let version = null;
  for (let i = 0; i < args.length; i += 1) {
    if (args[i] === "--check") {
      check = true;
    } else if (args[i].startsWith("--")) {
      fail(`未知参数 ${args[i]}`);
    } else if (version === null) {
      version = args[i];
    } else {
      fail(`多余参数 ${args[i]}`);
    }
  }
  if (!version) fail("缺少版本号，用法：node scripts/bump-version.mjs <x.y.z>");
  if (!SEMVER_RE.test(version)) fail(`版本号 ${version} 不是合法 semver`);
  return { check, version };
}

/** 读取四处当前版本，返回 { label, version }[]；读不到或解析失败抛错。 */
function readCurrentVersions() {
  // 1. package.json
  const pkg = JSON.parse(readFileSync(PACKAGE_JSON, "utf8"));
  const packageJson = pkg.version;

  // 2. src-tauri/Cargo.toml：只取 [package] 段的 version，依赖表里的 version 不动
  const toml = readFileSync(CARGO_TOML, "utf8");
  const tomlLines = toml.split(/\r?\n/);
  let inPackage = false;
  let cargoToml = null;
  for (const line of tomlLines) {
    if (/^\s*\[package\]\s*$/.test(line)) {
      inPackage = true;
      continue;
    }
    if (inPackage && /^\s*\[[^\]]+\]/.test(line)) break;
    if (inPackage) {
      const m = /^\s*version\s*=\s*"([^"]*)"/.exec(line);
      if (m) {
        cargoToml = m[1];
        break;
      }
    }
  }
  if (cargoToml === null) throw new Error("Cargo.toml 中未找到 [package] version");

  // 3. tauri.conf.json
  const conf = JSON.parse(readFileSync(TAURI_CONF, "utf8"));
  const tauriConf = conf.version;

  // 4. Cargo.lock：仅 name = "coloop" 这个 package 的版本（兼容 LF / CRLF）
  const lock = readFileSync(CARGO_LOCK, "utf8");
  const lockRe = /\[\[package\]\]\r?\nname = "coloop"\r?\nversion = "([^"]*)"/;
  const lockMatch = lockRe.exec(lock);
  if (!lockMatch) throw new Error("Cargo.lock 中未找到 name = \"coloop\" 的 package");
  const cargoLock = lockMatch[1];

  return [
    { label: "package.json", version: packageJson },
    { label: "src-tauri/Cargo.toml", version: cargoToml },
    { label: "src-tauri/tauri.conf.json", version: tauriConf },
    { label: "src-tauri/Cargo.lock", version: cargoLock },
  ];
}

function writeVersion(version) {
  // 1. package.json：JSON 重写，保持 2 空格缩进与末尾换行
  const pkg = JSON.parse(readFileSync(PACKAGE_JSON, "utf8"));
  pkg.version = version;
  writeFileSync(PACKAGE_JSON, `${JSON.stringify(pkg, null, 2)}\n`, "utf8");

  // 2. Cargo.toml：替换 [package] 段第一个 version，保留原有键序与缩进
  const toml = readFileSync(CARGO_TOML, "utf8");
  const tomlLines = toml.split(/\r?\n/);
  let inPackage = false;
  let replaced = false;
  for (let i = 0; i < tomlLines.length; i += 1) {
    const line = tomlLines[i];
    if (/^\s*\[package\]\s*$/.test(line)) {
      inPackage = true;
      continue;
    }
    if (inPackage && /^\s*\[[^\]]+\]/.test(line)) break;
    if (inPackage && /^\s*version\s*=\s*"[^"]*"/.test(line)) {
      tomlLines[i] = line.replace(/version\s*=\s*"[^"]*"/, `version = "${version}"`);
      replaced = true;
      break;
    }
  }
  if (!replaced) throw new Error("Cargo.toml 中未找到 [package] version");
  writeFileSync(CARGO_TOML, tomlLines.join("\n"), "utf8");

  // 3. tauri.conf.json：JSON 重写，保持 2 空格缩进与末尾换行
  const conf = JSON.parse(readFileSync(TAURI_CONF, "utf8"));
  conf.version = version;
  writeFileSync(TAURI_CONF, `${JSON.stringify(conf, null, 2)}\n`, "utf8");

  // 4. Cargo.lock：只替换 coloop 包版本，其余依赖版本原样保留（兼容 LF / CRLF）
  const lock = readFileSync(CARGO_LOCK, "utf8");
  const nextLock = lock.replace(
    /(\[\[package\]\]\r?\nname = "coloop"\r?\nversion = ")[^"]*(")/,
    `$1${version}$2`,
  );
  if (nextLock === lock) throw new Error("Cargo.lock 中 coloop 版本未被替换");
  writeFileSync(CARGO_LOCK, nextLock, "utf8");
}

function main() {
  const { check, version } = parseArgs(process.argv);

  let current;
  try {
    current = readCurrentVersions();
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }

  const mismatches = current.filter((entry) => entry.version !== version);

  if (check) {
    if (mismatches.length > 0) {
      for (const entry of mismatches) {
        console.error(`${entry.label}: 当前 ${entry.version ?? "（缺失）"}，期望 ${version}`);
      }
      fail(`版本不一致（${mismatches.length} 处）`);
    }
    console.log(`版本一致：${version}（${current.length} 处）`);
    return;
  }

  if (mismatches.length === 0) {
    console.log(`四处已是 ${version}，无需改动`);
    return;
  }

  try {
    writeVersion(version);
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }

  const after = readCurrentVersions();
  const still = after.filter((entry) => entry.version !== version);
  if (still.length > 0) {
    fail(`写入后仍不一致：${still.map((e) => `${e.label}=${e.version}`).join(", ")}`);
  }
  console.log(`版本已同步到 ${version}（${after.length} 处）`);
}

main();
