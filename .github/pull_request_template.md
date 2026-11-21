## 改动说明

- 动机与背景：
- 核心变更：

## 本地门禁核对清单

- [ ] `cargo xtask pre-push`（全部步骤通过；如跳过某步，说明原因）
- [ ] 如改动 `crates/hm-ui` / `locales/`：已执行 `cargo xtask build-ui && cargo xtask stage-tauri && cargo xtask verify-bundle && cargo xtask ui-size`
- [ ] 如改动 `data/rules/` / 随包卡库 / 派生标签：已执行 `cargo xtask d63-fixture selftest && cargo xtask d63-fixture check-inputs`（必要时重导 D63 宿主投影）
- [ ] 如改动 `fixtures/golden/**`：已同提交更新 `fixtures/golden/BLESS.allow` 并通过 `cargo xtask golden-diff --audit --full`
- [ ] 新增或修改的文档未引用本机绝对路径或 `target/` 产物路径（见 `docs/README.md`）

## 验证命令与结果

```text
# 附上本机运行的主要门禁命令与退出码/摘要
```
