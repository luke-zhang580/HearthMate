import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import {
  smokeCoverageLine,
  parseSmokeResultFile,
  smokeCleanupScript,
  smokeConsoleMessagePayload,
  smokeExitLogLine,
  smokeFailLoadIsMainFrame,
  smokeFinishShouldSkip,
  smokePackagedSidecarMissing,
  smokePendingCleared,
  smokeProcessExitCode,
  smokeResultFileBody,
  smokeResultFilePresent,
  smokeSingleInstanceExitCode,
  smokeUserDataParent,
  appRuntimeShouldStart,
  smokeShouldNoteRenderer,
  smokeCleanupHasTarget,
  singleInstanceLockAcquired,
  secondInstanceShouldRefreshSidecar,
  smokeTimeoutPendingCount,
  smokeRendererNeedsPending,
  SMOKE_CLEANUP_MAX_ATTEMPTS,
  SMOKE_CLEANUP_PARENT_POLL_MS,
  SMOKE_CLEANUP_RETRY_MS,
  SMOKE_RENDERER_TIMEOUT_MS,
} from '../smokeArgs';

test('parseSmokeResultFile：必须同时有 --smoke 和绝对路径', () => {
  const abs = path.resolve('/tmp/hm-smoke.json');
  assert.equal(parseSmokeResultFile([`--smoke-result=${abs}`]), '');
  assert.equal(parseSmokeResultFile(['--smoke', '--smoke-result=rel/out.json']), '');
  assert.equal(parseSmokeResultFile(['--smoke', `--smoke-result=${abs}`]), abs);
  assert.equal(smokeResultFilePresent(abs), true);
  assert.equal(smokeResultFilePresent(''), false);
  assert.equal(smokeResultFilePresent(undefined), false);
  assert.equal(smokeConsoleMessagePayload({ message: 'hi', level: 1 }), true);
  assert.equal(smokeConsoleMessagePayload('hi'), false);
  assert.equal(smokeConsoleMessagePayload(null), false);
});

test('parseSmokeResultFile：过长参数拒绝', () => {
  const abs = path.resolve('/tmp/hm-smoke.json');
  const long = `--smoke-result=${abs}${'x'.repeat(3000)}`;
  assert.equal(parseSmokeResultFile(['--smoke', long]), '');
});

test('smokeUserDataParent：空环境变量回退临时目录；超时 15s', () => {
  assert.equal(smokeUserDataParent(undefined, '/tmp'), path.resolve('/tmp'));
  assert.equal(smokeUserDataParent('  ', '/tmp'), path.resolve('/tmp'));
  assert.equal(smokeUserDataParent('/custom/smoke', '/tmp'), path.resolve('/custom/smoke'));
  assert.equal(SMOKE_RENDERER_TIMEOUT_MS, 15_000);
  assert.equal(smokeFailLoadIsMainFrame(true), true);
  assert.equal(smokeFailLoadIsMainFrame(undefined), true);
  assert.equal(smokeFailLoadIsMainFrame(false), false);
  assert.equal(smokeSingleInstanceExitCode(true), 1);
  assert.equal(smokeSingleInstanceExitCode(false), 0);
  assert.equal(smokeFinishShouldSkip(false, false), true);
  assert.equal(smokeFinishShouldSkip(true, true), true);
  assert.equal(smokeFinishShouldSkip(true, false), false);
  assert.equal(smokeProcessExitCode(true), 0);
  assert.equal(smokeProcessExitCode(false), 1);
  assert.equal(smokePendingCleared(new Set()), true);
  assert.equal(smokePendingCleared(new Set([1])), false);
  assert.equal(smokePendingCleared(null), false);
  assert.equal(appRuntimeShouldStart(false), true);
  assert.equal(appRuntimeShouldStart(true), false);
  assert.equal(smokeShouldNoteRenderer(true), true);
  assert.equal(smokeShouldNoteRenderer(false), false);
  assert.equal(smokeCleanupHasTarget('D:\\tmp\\x'), true);
  assert.equal(smokeCleanupHasTarget(''), false);
  assert.equal(singleInstanceLockAcquired(true), true);
  assert.equal(singleInstanceLockAcquired(false), false);
  assert.equal(secondInstanceShouldRefreshSidecar(true), true);
  assert.equal(secondInstanceShouldRefreshSidecar(false), false);
  assert.equal(smokeTimeoutPendingCount(new Set([1, 2])), 2);
  assert.equal(smokeTimeoutPendingCount(null), 0);
  assert.equal(smokeRendererNeedsPending(new Set(['a']), 'b'), true);
  assert.equal(smokeRendererNeedsPending(new Set(['a']), 'a'), false);
});

test('smokeCleanupScript：轮询父进程仍在，再重试删目录', () => {
  assert.equal(SMOKE_CLEANUP_PARENT_POLL_MS, 200);
  assert.equal(SMOKE_CLEANUP_RETRY_MS, 250);
  assert.equal(SMOKE_CLEANUP_MAX_ATTEMPTS, 1200);
  const script = smokeCleanupScript();
  assert.match(script, /setTimeout\(cleanup, 200\)/);
  assert.match(script, /setTimeout\(cleanup, 250\)/);
  assert.match(script, /attempts >= 1200/);
  assert.match(script, /rmSync/);
  assert.match(script, /process\.kill\(parentPid, 0\)/);
});

test('smokeCoverageLine：如实打印 smoke 覆盖面（M-13）', () => {
  assert.equal(
    smokeCoverageLine({
      watcher: 'ok',
      tray: 'ok',
      hotkey: 'busy:Alt+H',
      skipped: 'cloud,sidecar',
    }),
    'SMOKE_COVERAGE watcher=ok tray=ok hotkey=busy:Alt+H skipped=cloud,sidecar',
  );
  assert.equal(smokeCoverageLine({}), 'SMOKE_COVERAGE ');
});

test('smokeResultFileBody / smokeExitLogLine / smokePackagedSidecarMissing', () => {
  assert.equal(smokeResultFileBody(true), 'SMOKE_OK');
  assert.equal(smokeResultFileBody(false), 'SMOKE_FAIL unknown');
  assert.equal(smokeResultFileBody(false, 'sidecar-manifest'), 'SMOKE_FAIL sidecar-manifest');
  assert.equal(smokeExitLogLine(true, true), 'SMOKE_OK');
  assert.equal(smokeExitLogLine(false, true), 'SMOKE_FAIL result-file');
  assert.equal(smokeExitLogLine(false, false, 'boom'), 'SMOKE_FAIL boom');
  assert.equal(smokePackagedSidecarMissing(true, null), true);
  assert.equal(smokePackagedSidecarMissing(true, { file: 'x' }), false);
  assert.equal(smokePackagedSidecarMissing(false, null), false);
});
