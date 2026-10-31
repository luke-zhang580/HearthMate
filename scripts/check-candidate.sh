#!/usr/bin/env bash
# Bind every gate result to the commit GitHub will attach its check-run to.
set -euo pipefail
actual="$(git rev-parse HEAD)"
expected="${HM_CANDIDATE_SHA:-${GITHUB_SHA:-}}"
if [[ "${GITHUB_EVENT_NAME:-}" == workflow_dispatch && -z "${HM_CANDIDATE_SHA:-}" ]]; then
  echo '::error::Manual validation requires candidate_sha.'
  exit 1
fi
if [[ ! "$expected" =~ ^[0-9a-f]{40}$ || ! "${GITHUB_SHA:-}" =~ ^[0-9a-f]{40}$ ]]; then
  echo '::error::Candidate and event SHA must be full 40-character commit IDs.'
  exit 1
fi
if [[ "$actual" != "$expected" || "$actual" != "$GITHUB_SHA" ]]; then
  echo "::error::Candidate mismatch: checkout=$actual expected=$expected event=$GITHUB_SHA"
  exit 1
fi
if [[ "${GITHUB_REF:-}" == refs/tags/candidate/* && "${GITHUB_REF#refs/tags/candidate/}" != "$actual" ]]; then
  echo '::error::Verification tag must be named candidate/<full candidate SHA>.'
  exit 1
fi
echo "Verified candidate: $actual"
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  printf 'Candidate commit: `%s`\n' "$actual" >> "$GITHUB_STEP_SUMMARY"
fi
