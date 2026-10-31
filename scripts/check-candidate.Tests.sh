#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
sha="$(git rev-parse HEAD)"
other=0000000000000000000000000000000000000000
export GITHUB_SHA="$sha" GITHUB_REF=refs/heads/candidate GITHUB_EVENT_NAME=push
unset HM_CANDIDATE_SHA GITHUB_STEP_SUMMARY
bash scripts/check-candidate.sh
GITHUB_REF="refs/tags/candidate/$sha" bash scripts/check-candidate.sh
GITHUB_EVENT_NAME=workflow_dispatch HM_CANDIDATE_SHA="$sha" bash scripts/check-candidate.sh
expect_failure() {
  if "$@"; then
    echo 'Expected candidate guard to reject this invocation.' >&2
    exit 1
  fi
}
expect_failure env GITHUB_EVENT_NAME=workflow_dispatch bash scripts/check-candidate.sh
expect_failure env GITHUB_EVENT_NAME=workflow_dispatch HM_CANDIDATE_SHA="$other" bash scripts/check-candidate.sh
expect_failure env GITHUB_SHA="$other" bash scripts/check-candidate.sh
expect_failure env HM_CANDIDATE_SHA=short bash scripts/check-candidate.sh
expect_failure env GITHUB_REF="refs/tags/candidate/$other" bash scripts/check-candidate.sh
echo 'Candidate identity: 8 scenarios passed.'
