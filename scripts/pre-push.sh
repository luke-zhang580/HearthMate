#!/usr/bin/env sh
# 本地 pre-push 门禁：lint + lint:baseline + format:check + i18n:audit + typecheck:dts + test
#（与 .github/workflows/ci.yml 的步骤顺序逐条一致；build 由 CI 兜底）。
# format:check 必须在这里跑：CI 拦得住的是 PR，拦不住「推完才发现红」——docs/12 Q1 记录了
# 连续三次提交前未跑 format 导致 CI 必红的情形。
# 启用（不强制）：git config core.hooksPath scripts/githooks
# 跳过一次：git push --no-verify
set -eu
cd "$(dirname "$0")/.."
echo "[pre-push] npm run lint"
npm run lint
echo "[pre-push] npm run lint:baseline"
npm run lint:baseline
echo "[pre-push] npm run format:check"
npm run format:check
echo "[pre-push] npm run i18n:audit"
npm run i18n:audit
echo "[pre-push] npm run typecheck:dts"
npm run typecheck:dts
echo "[pre-push] npm test"
npm test
echo "[pre-push] ok"
