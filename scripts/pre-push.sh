#!/usr/bin/env sh
# 本地 pre-push 门禁：lint + typecheck:dts + test（与 CI 的前半段一致；build 由 CI 兜底）。
# 启用（不强制）：git config core.hooksPath scripts/githooks
# 跳过一次：git push --no-verify
set -eu
cd "$(dirname "$0")/.."
echo "[pre-push] npm run lint"
npm run lint
echo "[pre-push] npm run lint:baseline"
npm run lint:baseline
echo "[pre-push] npm run typecheck:dts"
npm run typecheck:dts
echo "[pre-push] npm test"
npm test
echo "[pre-push] ok"
