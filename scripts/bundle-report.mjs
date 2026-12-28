/**
 * bundle-report.mjs —— 首屏 / chunk 体积盘点与预算门禁（零依赖，Node 22）。
 *
 * 用法：
 *   node scripts/bundle-report.mjs              打印首屏与全部 chunk 清单，并写入 dist/bundle-manifest.json
 *   node scripts/bundle-report.mjs --check      按顶部预算常量做门禁，超预算退出码 1
 *   node scripts/bundle-report.mjs --json       只输出 manifest JSON
 *
 * 口径：
 *   - 入口 JS：dist/index.html 中 <script type="module" src> 指向的产物；
 *   - 入口 CSS：dist/assets/index-*.css（首屏样式）；
 *   - 其余 .js / .css 均记为独立 chunk（异步视图、vendor、按需库等）；
 *   - 体积同时给 raw 字节与 gzip 字节（zlib level 9，与 Vite 报告口径接近）。
 */
import { readFileSync, readdirSync, statSync, writeFileSync, existsSync } from "node:fs";
import { join, relative, basename } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const __dirname = fileURLToPath(new URL(".", import.meta.url));
const ROOT = join(__dirname, "..");
const DIST = join(ROOT, "dist");
const ASSETS = join(DIST, "assets");
const MANIFEST_PATH = join(DIST, "bundle-manifest.json");

/* ---- 预算门禁常量（单位：字节；按改造后实测合理设定） ---- */
const BUDGET = {
  entryJsGzip: 350 * 1024, // 入口 JS gzip ≤ 350 kB
  entryCssGzip: 30 * 1024, // 入口 CSS gzip ≤ 30 kB
  chunkJsGzip: 120 * 1024, // 单个非入口 JS chunk gzip ≤ 120 kB（超出仅告警，不判失败）
};

const args = process.argv.slice(2);
const isCheck = args.includes("--check");
const isJson = args.includes("--json");

function bytes(n) {
  return n;
}

function gzipSize(buf) {
  return gzipSync(buf, { level: 9 }).length;
}

function collectFiles(dir, ext) {
  if (!existsSync(dir)) return [];
  const out = [];
  for (const name of readdirSync(dir)) {
    if (!name.endsWith(ext)) continue;
    const p = join(dir, name);
    if (!statSync(p).isFile()) continue;
    out.push(p);
  }
  return out.sort();
}

function parseIndexHtml() {
  const htmlPath = join(DIST, "index.html");
  if (!existsSync(htmlPath)) {
    throw new Error(`未找到 ${relative(ROOT, htmlPath)}，请先执行 pnpm build`);
  }
  const html = readFileSync(htmlPath, "utf8");

  const entryJs = (html.match(/<script[^>]*type="module"[^>]*src="\/assets\/([^"]+\.js)"/) || [])[1];
  const preloadJs = [...html.matchAll(/<link[^>]*rel="modulepreload"[^>]*href="\/assets\/([^"]+\.js)"/g)].map(
    (m) => m[1]
  );
  const cssLinks = [...html.matchAll(/<link[^>]*rel="stylesheet"[^>]*href="\/assets\/([^"]+\.css)"/g)].map(
    (m) => m[1]
  );
  const entryCss = cssLinks.find((f) => /^index-/.test(f)) || cssLinks[0];

  return { entryJs, preloadJs, cssLinks, entryCss };
}

function fileInfo(file) {
  const buf = readFileSync(file);
  return {
    file: basename(file),
    raw: bytes(buf.length),
    gzip: gzipSize(buf),
  };
}

function main() {
  const { entryJs, preloadJs, cssLinks, entryCss } = parseIndexHtml();

  const jsFiles = collectFiles(ASSETS, ".js");
  const cssFiles = collectFiles(ASSETS, ".css");

  const byName = (list, name) => list.find((f) => basename(f) === name);

  const entryJsInfo = entryJs ? fileInfo(byName(jsFiles, entryJs)) : null;
  const entryCssInfo = entryCss ? fileInfo(byName(cssFiles, entryCss)) : null;

  const eagerJsNames = new Set([...(entryJs ? [entryJs] : []), ...preloadJs]);
  const eagerJs = [...eagerJsNames]
    .map((name) => byName(jsFiles, name))
    .filter(Boolean)
    .map(fileInfo);

  const otherJs = jsFiles
    .filter((f) => !eagerJsNames.has(basename(f)))
    .map(fileInfo);
  const otherCss = cssFiles
    .filter((f) => basename(f) !== entryCss)
    .map(fileInfo);

  const sum = (arr, k) => arr.reduce((acc, x) => acc + x[k], 0);

  const manifest = {
    generatedAt: new Date().toISOString(),
    entry: {
      js: entryJsInfo,
      css: entryCssInfo,
    },
    eager: {
      js: eagerJs,
      totalJsRaw: sum(eagerJs, "raw"),
      totalJsGzip: sum(eagerJs, "gzip"),
    },
    chunks: {
      js: otherJs,
      css: otherCss,
      totalJsRaw: sum(otherJs, "raw"),
      totalJsGzip: sum(otherJs, "gzip"),
      totalCssRaw: sum(otherCss, "raw"),
      totalCssGzip: sum(otherCss, "gzip"),
    },
    totals: {
      jsRaw: entryJsInfo ? entryJsInfo.raw + sum(otherJs, "raw") : 0,
      jsGzip: entryJsInfo ? entryJsInfo.gzip + sum(otherJs, "gzip") : 0,
      cssRaw: entryCssInfo ? entryCssInfo.raw + sum(otherCss, "raw") : 0,
      cssGzip: entryCssInfo ? entryCssInfo.gzip + sum(otherCss, "gzip") : 0,
      jsChunkCount: jsFiles.length,
      cssChunkCount: cssFiles.length,
    },
    budget: BUDGET,
  };

  writeFileSync(MANIFEST_PATH, JSON.stringify(manifest, null, 2), "utf8");

  if (isJson) {
    console.log(JSON.stringify(manifest, null, 2));
    return 0;
  }

  const kb = (n) => `${(n / 1024).toFixed(1)} kB`;
  const line = (label, info) =>
    info ? `  ${label.padEnd(14)} ${info.file.padEnd(34)} raw ${kb(info.raw).padStart(10)}  gzip ${kb(info.gzip).padStart(9)}` : `  ${label}: 缺失`;

  console.log("== 首屏入口 ==");
  console.log(line("entry JS", entryJsInfo));
  console.log(line("entry CSS", entryCssInfo));
  console.log(`  eager JS 合计   raw ${kb(manifest.eager.totalJsRaw).padStart(10)}  gzip ${kb(manifest.eager.totalJsGzip).padStart(9)}（${eagerJs.length} 个 chunk）`);

  console.log("\n== 其余 JS chunk（异步 / 按需） ==");
  for (const c of otherJs) console.log(line(c.file.slice(0, 14), c));
  console.log(`  合计           raw ${kb(manifest.chunks.totalJsRaw).padStart(10)}  gzip ${kb(manifest.chunks.totalJsGzip).padStart(9)}`);

  console.log("\n== 其余 CSS chunk ==");
  for (const c of otherCss) console.log(line(c.file.slice(0, 14), c));
  console.log(`  合计           raw ${kb(manifest.chunks.totalCssRaw).padStart(10)}  gzip ${kb(manifest.chunks.totalCssGzip).padStart(9)}`);

  console.log(`\nchunk 数：JS ${manifest.totals.jsChunkCount}，CSS ${manifest.totals.cssChunkCount}`);
  console.log(`manifest 已写入 ${relative(ROOT, MANIFEST_PATH)}`);

  if (!isCheck) return 0;

  const violations = [];
  if (entryJsInfo && entryJsInfo.gzip > BUDGET.entryJsGzip) {
    violations.push(`入口 JS gzip ${kb(entryJsInfo.gzip)} 超预算 ${kb(BUDGET.entryJsGzip)}`);
  }
  if (entryCssInfo && entryCssInfo.gzip > BUDGET.entryCssGzip) {
    violations.push(`入口 CSS gzip ${kb(entryCssInfo.gzip)} 超预算 ${kb(BUDGET.entryCssGzip)}`);
  }
  const overChunk = otherJs.filter((c) => c.gzip > BUDGET.chunkJsGzip);
  for (const c of overChunk) {
    violations.push(`chunk ${c.file} gzip ${kb(c.gzip)} 超单 chunk 告警 ${kb(BUDGET.chunkJsGzip)}`);
  }

  if (violations.length) {
    console.error("\n== 预算门禁未通过 ==");
    for (const v of violations) console.error(`  ✗ ${v}`);
    return 1;
  }
  console.log("\n== 预算门禁通过 ==");
  return 0;
}

try {
  process.exit(main());
} catch (e) {
  console.error(`[bundle-report] ${e.message}`);
  process.exit(1);
}
