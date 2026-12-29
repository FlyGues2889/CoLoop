## 变更说明

<!-- 说明改了什么、为什么改、影响范围。 -->

## 验证

- [ ] `pnpm build`
- [ ] `pnpm test:unit:coverage`（前端覆盖率不得低于当前基线）
- [ ] `pnpm test:e2e`（涉及界面/交互时）
- [ ] `cargo check` / `cargo test`（coloop-core、coloop-service、coloop-cli、src-tauri）
- [ ] `cargo fmt -- --check` 与 `cargo clippy --all-targets -- -D warnings`
- [ ] `node scripts/check-file-size.mjs`（源码单文件 ≤ 800 行）
- [ ] `node scripts/check-repo-hygiene.mjs`（无本机路径/用户名/凭据形态）

## 检查清单

- [ ] 不破坏现有数据结构兼容性
- [ ] 不绕过安全沙箱与审计
- [ ] 不提交 `dist/` 与本地运行态文件
- [ ] 新增/修改 RPC 已同步 `rpcContract.generated.js`
- [ ] 界面文案/图标遵循既有规范并复用既有组件
