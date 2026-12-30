/**
 * verify-release-assets.mjs —— draft release 发布前回读校验（零依赖，Node 22）。
 *
 * 环境变量：
 *   TAG               发布 tag（如 v0.4.0），必填
 *   GITHUB_TOKEN      具备 contents 读写权限的 token（GitHub Actions 注入 GITHUB_TOKEN）
 *   GITHUB_REPOSITORY OWNER/REPO（GitHub Actions 自动注入）
 *   EXE_PATH          本地已暂存的 exe 路径，必填
 *   RELEASE_ID        可选；指定时直接按 `/repos/{repo}/releases/{id}` 回读（draft release 必须用 id 或列表查询，/releases/tags 对 draft 固定 404）
 *   SHA256            可选；缺省从本地 exe 计算
 *   GITHUB_API_BASE   可选；默认 https://api.github.com（测试用）
 *
 * 回读 draft release 并断言：
 *   1. release 存在、tag_name 匹配，且 draft=true、prerelease=false；
 *   2. 资产名恰好为 `CoLoop-<版本>-windows-x64.exe` 与 `CoLoop-<版本>-windows-x64.exe.sha256`；
 *   3. 经 GitHub API `asset.url`（`Accept: application/octet-stream`）下载 exe 计算 SHA256，与本地一致；
 *      `.sha256` 资产内哈希与之一致；
 *   4. release body 首行 `sha256: <hex>` 与本地 exe 哈希一致。
 *
 * 任一断言失败：打印清晰原因，非 0 退出。
 */
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { pathToFileURL } from "node:url";

export function extractHex(text) {
  const m = /([0-9a-f]{64})/i.exec(text || "");
  return m ? m[1].toLowerCase() : null;
}

export async function verifyReleaseAssets(env = process.env) {
  const tag = env.TAG;
  const token = env.GITHUB_TOKEN;
  const repo = env.GITHUB_REPOSITORY;
  const exePath = env.EXE_PATH;
  const releaseId = (env.RELEASE_ID || "").trim();
  const apiBase = (env.GITHUB_API_BASE || "https://api.github.com").replace(/\/+$/, "");

  if (!tag) throw new Error("缺少 TAG");
  if (!token) throw new Error("缺少 GITHUB_TOKEN");
  if (!repo) throw new Error("缺少 GITHUB_REPOSITORY");
  if (!exePath) throw new Error("缺少 EXE_PATH");

  const version = tag.replace(/^v/, "");
  const exeName = `CoLoop-${version}-windows-x64.exe`;
  const shaName = `${exeName}.sha256`;

  const localSha = (
    env.SHA256 || createHash("sha256").update(readFileSync(exePath)).digest("hex")
  ).toLowerCase();

  const jsonHeaders = {
    Authorization: `Bearer ${token}`,
    Accept: "application/vnd.github+json",
    "User-Agent": "coloop-release-verify",
  };
  const assetHeaders = {
    Authorization: `Bearer ${token}`,
    Accept: "application/octet-stream",
    "User-Agent": "coloop-release-verify",
  };

  async function getJson(url) {
    const resp = await fetch(url, { headers: jsonHeaders });
    if (!resp.ok) {
      const text = await resp.text().catch(() => "");
      throw new Error(`GET ${url} 返回 ${resp.status}：${text.slice(0, 200)}`);
    }
    return resp.json();
  }

  async function downloadAssetBuffer(asset) {
    const url = asset.url || asset.browser_download_url;
    if (!url) throw new Error(`资产 ${asset.name} 缺少下载地址`);
    const resp = await fetch(url, { headers: assetHeaders, redirect: "follow" });
    if (!resp.ok) throw new Error(`下载资产 ${asset.name} (${url}) 返回 ${resp.status}`);
    return Buffer.from(await resp.arrayBuffer());
  }

  let release;
  if (releaseId) {
    release = await getJson(`${apiBase}/repos/${repo}/releases/${encodeURIComponent(releaseId)}`);
  } else {
    const list = await getJson(`${apiBase}/repos/${repo}/releases?per_page=100`);
    const items = Array.isArray(list) ? list : [];
    release =
      items.find((r) => r.tag_name === tag && r.draft === true) ||
      items.find((r) => r.tag_name === tag);
    if (!release) {
      throw new Error(`在 /repos/${repo}/releases 中未找到 tag=${tag} 的 release`);
    }
  }

  if (release.tag_name !== tag) {
    throw new Error(`release tag 不符：期望 ${tag}，实际 ${release.tag_name}`);
  }
  if (release.prerelease === true) {
    throw new Error(`${tag} 被标记为 prerelease，拒绝发布`);
  }
  if (release.draft !== true) {
    // 校验阶段要求仍是 draft；若已是正式发布，说明被其他流程改动，按失败处理避免重复发布
    throw new Error(`${tag} 当前不是 draft（draft=${release.draft}），终止以防重复发布`);
  }

  const assets = Array.isArray(release.assets) ? release.assets : [];
  const names = assets.map((a) => a.name).sort();
  const expected = [exeName, shaName].sort();
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(`资产名不符：期望 ${expected.join(", ")}，实际 ${names.join(", ")}`);
  }

  const byName = Object.fromEntries(assets.map((a) => [a.name, a]));

  const remoteExeBuf = await downloadAssetBuffer(byName[exeName]);
  const remoteExeSha = createHash("sha256").update(remoteExeBuf).digest("hex").toLowerCase();
  if (remoteExeSha !== localSha) {
    throw new Error(`exe 摘要不一致：本地 ${localSha}，下载资产 ${remoteExeSha}`);
  }

  const shaFileBuf = await downloadAssetBuffer(byName[shaName]);
  const shaFileText = shaFileBuf.toString("utf8");
  const shaFileHex = extractHex(shaFileText);
  if (!shaFileHex) {
    throw new Error(`.sha256 资产中未找到 64 位十六进制哈希：${shaFileText.slice(0, 120)}`);
  }
  if (shaFileHex !== localSha) {
    throw new Error(`.sha256 哈希不一致：资产 ${shaFileHex}，本地 ${localSha}`);
  }

  const body = release.body || "";
  const firstLine = body.split("\n").find((l) => l.trim().length > 0) || "";
  const bodyHex = extractHex(firstLine);
  if (!bodyHex) {
    throw new Error(`release body 首行未找到 sha256：${firstLine.slice(0, 120)}`);
  }
  if (bodyHex !== localSha) {
    throw new Error(`body 首行哈希不一致：body ${bodyHex}，本地 ${localSha}`);
  }

  return {
    id: release.id,
    tag,
    assets: names,
    sha256: localSha,
  };
}

const isCli =
  process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url;

if (isCli) {
  verifyReleaseAssets()
    .then((info) => {
      console.log(
        `校验通过：${info.tag} (id=${info.id})，资产 ${info.assets.join(", ")}，exe sha256 ${info.sha256.slice(0, 12)}…`,
      );
    })
    .catch((e) => {
      console.error(`verify-release-assets: ${e instanceof Error ? e.message : String(e)}`);
      process.exitCode = 1;
    });
}
