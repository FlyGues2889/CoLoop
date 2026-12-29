/**
 * verify-release-assets.mjs —— draft release 发布前回读校验（零依赖，Node 22）。
 *
 * 环境变量：
 *   TAG               发布 tag（如 v0.4.0），必填
 *   GITHUB_TOKEN      具备 contents 读写权限的 token（GitHub Actions 注入 GITHUB_TOKEN）
 *   GITHUB_REPOSITORY OWNER/REPO（GitHub Actions 自动注入）
 *   EXE_PATH          本地已暂存的 exe 路径，必填
 *   SHA256            可选；缺省从本地 exe 计算
 *
 * 回读 `/repos/{repo}/releases/tags/{tag}` 并断言：
 *   1. release 存在，且不是 prerelease（draft 状态允许，发布前仍是 draft）；
 *   2. 资产名恰好为 `CoLoop-<版本>-windows-x64.exe` 与 `CoLoop-<版本>-windows-x64.exe.sha256`；
 *   3. 重新下载 exe 计算 SHA256，与本地一致；`.sha256` 资产内哈希与之一致；
 *   4. release body 首行 `sha256: <hex>` 与本地 exe 哈希一致。
 *
 * 任一断言失败：打印清晰原因，非 0 退出。
 */
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";

const tag = process.env.TAG;
const token = process.env.GITHUB_TOKEN;
const repo = process.env.GITHUB_REPOSITORY;
const exePath = process.env.EXE_PATH;

function fail(msg) {
  console.error(`verify-release-assets: ${msg}`);
  process.exit(1);
}

if (!tag) fail("缺少 TAG");
if (!token) fail("缺少 GITHUB_TOKEN");
if (!repo) fail("缺少 GITHUB_REPOSITORY");
if (!exePath) fail("缺少 EXE_PATH");

const version = tag.replace(/^v/, "");
const exeName = `CoLoop-${version}-windows-x64.exe`;
const shaName = `${exeName}.sha256`;

const localSha =
  process.env.SHA256 ||
  createHash("sha256").update(readFileSync(exePath)).digest("hex");

const api = `https://api.github.com/repos/${repo}/releases/tags/${encodeURIComponent(tag)}`;
const headers = {
  Authorization: `Bearer ${token}`,
  Accept: "application/vnd.github+json",
  "User-Agent": "coloop-release-verify",
};

async function getJson(url) {
  const resp = await fetch(url, { headers });
  if (!resp.ok) {
    const text = await resp.text().catch(() => "");
    fail(`GET ${url} 返回 ${resp.status}：${text.slice(0, 200)}`);
  }
  return resp.json();
}

async function downloadSha(url) {
  const resp = await fetch(url, { headers });
  if (!resp.ok) fail(`下载资产 ${url} 返回 ${resp.status}`);
  const buf = Buffer.from(await resp.arrayBuffer());
  return createHash("sha256").update(buf).digest("hex");
}

function extractHex(text) {
  const m = /([0-9a-f]{64})/i.exec(text);
  return m ? m[1].toLowerCase() : null;
}

async function main() {
  const release = await getJson(api);

  if (release.prerelease === true) fail(`${tag} 被标记为 prerelease，拒绝发布`);
  if (release.draft !== true) {
    // 校验阶段要求仍是 draft；若已是正式发布，说明被其他流程改动，按失败处理避免重复发布
    fail(`${tag} 当前不是 draft（draft=${release.draft}），终止以防重复发布`);
  }

  const assets = Array.isArray(release.assets) ? release.assets : [];
  const names = assets.map((a) => a.name).sort();
  const expected = [exeName, shaName].sort();
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    fail(`资产名不符：期望 ${expected.join(", ")}，实际 ${names.join(", ")}`);
  }

  const byName = Object.fromEntries(assets.map((a) => [a.name, a]));

  const remoteExeSha = await downloadSha(byName[exeName].browser_download_url);
  if (remoteExeSha.toLowerCase() !== localSha.toLowerCase()) {
    fail(`exe 摘要不一致：本地 ${localSha}，下载资产 ${remoteExeSha}`);
  }

  const shaResp = await fetch(byName[shaName].browser_download_url, { headers });
  if (!shaResp.ok) fail(`下载 .sha256 资产返回 ${shaResp.status}`);
  const shaFileText = await shaResp.text();
  const shaFileHex = extractHex(shaFileText);
  if (!shaFileHex) fail(`.sha256 资产中未找到 64 位十六进制哈希：${shaFileText.slice(0, 120)}`);
  if (shaFileHex !== localSha.toLowerCase()) {
    fail(`.sha256 哈希不一致：资产 ${shaFileHex}，本地 ${localSha}`);
  }

  const body = release.body || "";
  const firstLine = body.split("\n").find((l) => l.trim().length > 0) || "";
  const bodyHex = extractHex(firstLine);
  if (!bodyHex) fail(`release body 首行未找到 sha256：${firstLine.slice(0, 120)}`);
  if (bodyHex !== localSha.toLowerCase()) {
    fail(`body 首行哈希不一致：body ${bodyHex}，本地 ${localSha}`);
  }

  console.log(
    `校验通过：${tag}，资产 ${names.join(", ")}，exe sha256 ${localSha.slice(0, 12)}…`,
  );
}

main().catch((e) => fail(e instanceof Error ? e.message : String(e)));
