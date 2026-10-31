#!/usr/bin/env sh
# 本地 pre-push 门禁（与 CI 同口径；build / 出包 / 体积由 CI 兜底）：`cargo xtask pre-push`（fmt 含
# hm-ui / hm-browser → clippy 含 hm-ui wasm32 / hm-browser → lint-attrs → de-npm-check → mod-cycles --check → dead-pub-fns →
# i18n-audit → golden-diff --audit --full → notices --check → min-tests --run → hm-browser cargo test；步骤以
# `cargo xtask pre-push --list` 为准，与「CI 有的本地也要有」的锁见 xtask/src/tasks/pre_push.rs）。去 npm 之前的 TS 侧一段
# （npm run lint / lint:baseline / format:check / i18n:audit / typecheck:dts / npm test）随 package.json 删除（r15-denpm-1）。
#
# 重型任务（编译 / 测试）：共享开发机上先 `export HM_HEAVY=<全机锁脚本的路径>`。
# 设了它，下面每个重型步骤各自经它排一次锁（xtask 的编译、clippy、每套 cargo test），不把多步捆成
# 一次长持锁；没设就直接跑。
#
# 启用（不强制）：git config core.hooksPath scripts/githooks
# 跳过一次：git push --no-verify
set -eu
cd "$(dirname "$0")/.."
H=${HM_HEAVY:-}
# xtask 本身先编好（编译也算重型）；之后 cargo xtask 直接运行已编好的二进制
echo "[pre-push] cargo build -p xtask"
$H cargo build --quiet --locked -p xtask
echo "[pre-push] cargo xtask pre-push"
cargo xtask pre-push
echo "[pre-push] ok"
