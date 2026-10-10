#!/usr/bin/env sh
# 本地 pre-push 门禁（与 CI 同口径；build / 出包 / 体积由 CI 兜底）：
#   1. 去 npm 之前（package.json 还在）：TS 侧 lint + lint:baseline + format:check + i18n:audit + typecheck:dts + test
#     （与 .github/workflows/ci.yml 的步骤顺序逐条一致）。format:check 必须在这里跑：CI 拦得住的是 PR，拦不住
#     「推完才发现红」——docs/12 Q1 记录了连续三次提交前未跑 format 导致 CI 必红的情形。r15-de-npm 删掉这一段。
#   2. Rust 侧：`cargo xtask pre-push`（fmt → clippy 含 hm-ui wasm32 → lint-attrs → mod-cycles --check → i18n-audit
#      → golden-diff --audit --full → notices --check → min-tests --run；步骤与「CI 有的本地也要有」的锁见 xtask/src/tasks/pre_push.rs）。
#
# 重型任务（编译 / 测试）：共享开发机上先 `export HM_HEAVY=/home/ubuntu/work/hm-wt/heavy.sh`（全机锁脚本）。
# 设了它，下面每个重型步骤各自经它排一次锁（npm test、xtask 的编译、clippy、每套 cargo test），不把多步捆成
# 一次长持锁；没设就直接跑。node 脚本（lint / format 等）同样经它。
#
# 启用（不强制）：git config core.hooksPath scripts/githooks
# 跳过一次：git push --no-verify
set -eu
cd "$(dirname "$0")/.."
H=${HM_HEAVY:-}
if [ -f package.json ]; then
  echo "[pre-push] npm run lint"
  $H npm run lint
  echo "[pre-push] npm run lint:baseline"
  $H npm run lint:baseline
  echo "[pre-push] npm run format:check"
  $H npm run format:check
  echo "[pre-push] npm run i18n:audit"
  $H npm run i18n:audit
  echo "[pre-push] npm run typecheck:dts"
  $H npm run typecheck:dts
  echo "[pre-push] npm test"
  $H npm test
fi
# xtask 本身先编好（编译也算重型）；之后 cargo xtask 直接运行已编好的二进制
echo "[pre-push] cargo build -p xtask"
$H cargo build --quiet --locked -p xtask
echo "[pre-push] cargo xtask pre-push"
cargo xtask pre-push
echo "[pre-push] ok"
