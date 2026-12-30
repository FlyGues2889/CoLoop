# 发布与自动更新

本文说明 CoLoop 桌面端 Windows 单文件版的发版流程、门禁口径与应用内自动更新机制。

## 版本号

- 版本号遵循 semver（`x.y.z`，可选预发布 / 构建元数据），首个正式版本为 `0.4.0`。
- 版本号由脚本统一同步到四处，禁止手工只改其中一处：
  - `package.json`（顶层 `version`）
  - `src-tauri/Cargo.toml`（`[package] version`）
  - `src-tauri/tauri.conf.json`（顶层 `version`）
  - `src-tauri/Cargo.lock`（仅 `name = "coloop"` 这个 package 的 version，依赖版本不动）

```sh
# 同步到新版本（幂等，重复执行不产生 diff）
node scripts/bump-version.mjs 0.4.0

# 校验四处是否一致（发布门禁与本地自查都可用）
node scripts/bump-version.mjs --check 0.4.0
```

> `package.json` 的 dependencies / devDependencies 不由本脚本改动。

## CHANGELOG 段落

- 每个版本在 `CHANGELOG.md` 有对应二级标题，兼容 `## v0.4.0` 与 `## 0.4.0` 两种写法，标题后可跟日期与说明。
- 段落必须非空；`scripts/check-release.mjs` 与 `.github/release-notes/build.mjs` 都会校验标题存在且段落非空。
- 写清本版实际落地的改动；未实现的功能不要写成已发布。
- 发布说明正文由 CHANGELOG 段落生成，首行固定追加 `sha256: <hex>`，供应用内更新做完整性校验。

## 发布流程（release.yml）

推送 `v*` tag 触发 [`.github/workflows/release.yml`](../.github/workflows/release.yml)，在 `windows-latest` 上执行：

1. **环境准备**：checkout（`fetch-depth: 0`）、Node 22、pnpm 11.8.0、Rust 1.96.0、`pnpm install --frozen-lockfile`。
2. **发布门禁**：`node scripts/check-release.mjs <tag>` 校验 tag 符合 `v<semver>`、与四处版本一致、CHANGELOG 段落存在且非空。
3. **测试**：四 crate（core / service / cli / src-tauri）`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check` / `cargo test`，`cargo test rpc_contract` 并 `git diff --exit-code -- src/lib/rpcContract.generated.js`；前端 `pnpm build`、`pnpm test:unit`。需要浏览器的 e2e 不在 release 流程跑（留给 ci.yml / 本地）。
4. **构建**：`pnpm tauri build --target x86_64-pc-windows-msvc`。
5. **暂存资产**：产物改名为 `CoLoop-<版本>-windows-x64.exe`，计算 SHA256 并生成同名 `.sha256` 资产（内容 `sha256: <hex>`）。
6. **Draft 先行**：先按 tag 清理可能残留的旧 release（含历史 draft），再用 `gh release create --draft` 上传 exe 与 `.sha256` 并记录 `RELEASE_ID`，正文由 `.github/release-notes/build.mjs` 生成（首行 sha256 + CHANGELOG 段落）。
7. **回读校验**：`scripts/verify-release-assets.mjs` 按 `RELEASE_ID`（或列表回退）调 GitHub API 回读该 draft release，确认：
   - `tag_name` 匹配且为 `draft=true`、`prerelease=false`；
   - 资产名恰好为 `CoLoop-<版本>-windows-x64.exe` 与 `.sha256`；
   - 经 `asset.url`（`Accept: application/octet-stream`）重新下载 exe 计算的 SHA256 与本地一致；`.sha256` 内哈希与之一致；
   - body 首行 `sha256:` 与本地 exe 哈希一致。
8. **发布**：全部断言通过才按 `RELEASE_ID` 调 `PATCH /repos/{repo}/releases/{id}`（`draft=false`）转为正式发布；之后再查 `/releases/latest` 确认指向本 tag。
9. **失败清理**：任一步失败，`if: failure()` 步骤按 `RELEASE_ID` 删除 draft release 与本地临时 exe / `.sha256` / 正文文件，不留半成品。

> updater 查的是 `/releases/latest`，所以正式发布必须是**非 prerelease、非 draft** 的 release；预发布或草稿不会被自动更新取到。

## 手动补发 / 重跑

- **重跑同一 tag**：工作流创建 draft 前会先删除该 tag 已有的旧 release（不删 tag 本身），因此同一 tag 可幂等重跑；也可在 Actions 页面重新触发该次运行。
- **只改正文**：改完 CHANGELOG 后用 `notes-sync.yml`（`workflow_dispatch`，填 tag）重新下载 exe、算哈希并回写正文。
- **资产缺失 / 校验失败**：先在本地 `node scripts/bump-version.mjs --check <版本>` 与 `node scripts/check-release.mjs v<版本>` 自查，确认版本四处一致、CHANGELOG 段落非空，再删旧 release 后重推 tag 或重跑工作流。
- **本地手动构建**：`pnpm tauri build --target x86_64-pc-windows-msvc`，产物在 `src-tauri/target/x86_64-pc-windows-msvc/release/`。

## Windows SmartScreen 说明

- 发布的 exe 尚未做代码签名，首次在新机器上运行时，Windows SmartScreen 可能提示「Windows 已保护你的电脑」。
- 选择「更多信息 → 仍要运行」即可启动。应用内自动更新会对下载的新版 exe 做 SHA256 完整性校验，校验不一致直接丢弃、不替换旧版。

## 应用内自动更新机制

- **检查源**：请求 `https://api.github.com/repos/<owner>/<repo>/releases/latest`，仓库 slug 在构建期从 `git remote get-url origin` 固化进二进制。
- **资产识别**：按后缀 `*-windows-x64.exe` 匹配，资产名约定 `CoLoop-<版本>-windows-x64.exe`，从名字解析最新版本号。
- **完整性校验**：release body 首行 `sha256: <64 位十六进制>` 提取期望哈希；下载完成后计算本地哈希比对，忽略大小写；期望哈希缺失时跳过校验并记告警，但不阻止更新。
- **新旧判定**：不按版本号大小比较，而是用 release 的 `published_at` 与本地构建时间 `BUILD_TIME`（构建期 epoch 秒）比较：
  - 版本号与当前一致 → 不再更新；
  - 发布时间不晚于本地构建时间 → 不更新；
  - 新版本且发布时间晚于构建时间 → 提示有更新。
- **替换流程**（Windows）：下载到临时目录 `coloop-new.exe` → 校验通过后写延迟批处理脚本退出主进程：
  1. 备份当前 exe 为同目录 `coloop-old.exe`；
  2. 等待旧进程释放文件锁，`move` 覆盖当前 exe，最多重试 10 次（每次间隔 1 秒）；
  3. 成功：启动新 exe，删除备份、临时新 exe 与脚本；
  4. 失败：把备份回滚为当前 exe、启动旧版，弹错误提示，错误写入 `%TEMP%\coloop-update.log`，再清理临时文件。
- **不替换旧版的情形**：下载中途取消、断网 / 下载中断、哈希校验不一致、写入失败，都会删除半成品临时文件，当前运行的旧版不受影响。
