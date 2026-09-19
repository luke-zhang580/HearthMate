/**
 * 日志落盘（M1）的行为测试：真在临时目录上写盘，验轮转、保留份数、脱敏、
 * console 接管与失败降级。文件 appender 是排障的唯一证据来源，不能只测纯函数。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  LOG_MAX_WRITE_ERRORS,
  RollingFileLogger,
  diagnosticsCanceled,
  diagnosticsDirName,
  diagnosticsEnvironmentText,
  diagnosticsFailed,
  diagnosticsOk,
  formatLogArgs,
  formatLogLine,
  installConsoleFileLogger,
  redactLogText,
  rotatedLogName,
  rotationPlan,
  type ConsoleLike,
} from '../logFile';

function tmpDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'hm-log-'));
}

function read(dir: string, name: string): string {
  return fs.readFileSync(path.join(dir, name), 'utf8');
}

test('rotatedLogName / rotationPlan：最老的一份先丢，其余逐个后移', () => {
  assert.equal(rotatedLogName('hearthmate.log', 1), 'hearthmate.1.log');
  assert.equal(rotatedLogName('noext', 3), 'noext.3');

  const plan = rotationPlan('hearthmate.log', 3);
  assert.equal(plan.drop, 'hearthmate.3.log');
  assert.deepEqual(plan.renames, [
    { from: 'hearthmate.2.log', to: 'hearthmate.3.log' },
    { from: 'hearthmate.1.log', to: 'hearthmate.2.log' },
    { from: 'hearthmate.log', to: 'hearthmate.1.log' },
  ]);
  // keep=1 时只有「当前 → .1」一步
  assert.deepEqual(rotationPlan('a.log', 1).renames, [{ from: 'a.log', to: 'a.1.log' }]);
});

test('redactLogText：token / safeStorage 密文 / oauth 串在写盘那一刻就抹掉', () => {
  assert.equal(
    redactLogText('http://127.0.0.1:9666/overlay?token=abc123DEF&x=1'),
    'http://127.0.0.1:9666/overlay?token=***&x=1',
  );
  assert.equal(redactLogText('safeStorage:v1:AAAAbbbbCCCC=='), 'safeStorage:v1:***');
  assert.equal(redactLogText('oauth:xyz789abc'), 'oauth:***');
  assert.equal(redactLogText('no secrets here'), 'no secrets here');
});

test('formatLogArgs：Error 带 stack、对象序列化、超长截断', () => {
  const err = new Error('boom');
  assert.match(formatLogArgs(['[hs]', err]), /boom/);
  assert.equal(formatLogArgs([{ a: 1 }]), '{"a":1}');
  assert.equal(formatLogArgs([null, undefined, 3]), 'null undefined 3');
  const long = formatLogArgs(['x'.repeat(100)], 10);
  assert.equal(long, `${'x'.repeat(10)}…[truncated]`);
  // 循环引用不得抛
  const cyc: Record<string, unknown> = {};
  cyc.self = cyc;
  assert.equal(formatLogArgs([cyc]), '[unserializable]');
  assert.equal(
    formatLogLine('warn', '2026-09-19T00:00:00.000Z', 'hi'),
    '2026-09-19T00:00:00.000Z [WARN] hi\n',
  );
});

test('RollingFileLogger：落盘带时间戳与级别，flushSync 立刻可见', () => {
  const dir = tmpDir();
  const logger = new RollingFileLogger(dir, { now: () => Date.parse('2026-09-19T08:00:00Z') });
  logger.write('warn', ['[hs] tasklist failed']);
  logger.flushSync();
  const text = read(dir, 'hearthmate.log');
  assert.match(text, /^2026-09-19T08:00:00\.000Z \[WARN] \[hs] tasklist failed$/m);
  logger.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('RollingFileLogger：按大小轮转并只保留 N 份', () => {
  const dir = tmpDir();
  const logger = new RollingFileLogger(dir, { maxBytes: 1024, keep: 3, flushMs: 0 });
  // 每条约 200 字节，写 40 条足以轮转多轮
  for (let i = 0; i < 40; i++) logger.write('log', [`line-${i}-${'p'.repeat(150)}`]);
  logger.flushSync();

  const names = fs.readdirSync(dir).sort();
  assert.deepEqual(names, [
    'hearthmate.1.log',
    'hearthmate.2.log',
    'hearthmate.3.log',
    'hearthmate.log',
  ]);
  assert.equal(names.length, 4, 'keep=3 → 当前 + 3 份历史，不得无限增长');
  // 当前文件必须含最后写的那条
  assert.match(read(dir, 'hearthmate.log'), /line-39/);
  // 每份都不超过上限（+ 单条余量）
  for (const n of names) {
    assert.ok(fs.statSync(path.join(dir, n)).size <= 1024 + 400, `${n} 超过上限`);
  }
  assert.deepEqual(logger.files().sort(), names);
  logger.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('RollingFileLogger：队列超过阈值立刻落盘，不必等定时器', () => {
  const dir = tmpDir();
  const logger = new RollingFileLogger(dir, { flushMs: 60_000, flushBytes: 200 });
  logger.write('log', ['a'.repeat(300)]);
  // 没有调用 flushSync，靠体积阈值触发
  assert.match(read(dir, 'hearthmate.log'), /aaa/);
  logger.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('RollingFileLogger：写盘失败只计数并停写，绝不抛回调用方', () => {
  const dir = tmpDir();
  // 目录位置占成一个文件 → mkdir/append 必失败
  const blocked = path.join(dir, 'blocked');
  fs.writeFileSync(blocked, 'not a dir');
  const logger = new RollingFileLogger(blocked, { flushMs: 0 });
  for (let i = 0; i <= LOG_MAX_WRITE_ERRORS; i++) {
    assert.doesNotThrow(() => logger.write('error', [`boom-${i}`]));
  }
  assert.ok(logger.lastError, '失败原因要留给状态页');
  assert.equal(logger.stopped, true, '连续失败达上限后停写，不再每条都试');
  fs.rmSync(dir, { recursive: true, force: true });
});

test('installConsoleFileLogger：console.* 全部进文件且原实现仍被调用；恢复函数可还原', () => {
  const dir = tmpDir();
  const logger = new RollingFileLogger(dir, { flushMs: 0 });
  const seen: string[] = [];
  const fake: ConsoleLike = {
    log: (...a: unknown[]) => seen.push(`log:${String(a[0])}`),
    info: (...a: unknown[]) => seen.push(`info:${String(a[0])}`),
    warn: (...a: unknown[]) => seen.push(`warn:${String(a[0])}`),
    error: (...a: unknown[]) => seen.push(`error:${String(a[0])}`),
    debug: (...a: unknown[]) => seen.push(`debug:${String(a[0])}`),
  } as unknown as ConsoleLike;
  const restore = installConsoleFileLogger(logger, fake);

  fake.warn('[hs] one');
  fake.error('[boom] two');
  fake.log('[x] three');
  logger.flushSync();
  const text = read(dir, 'hearthmate.log');
  assert.match(text, /\[WARN] \[hs] one/);
  assert.match(text, /\[ERROR] \[boom] two/);
  assert.match(text, /\[LOG] \[x] three/);
  assert.deepEqual(seen, ['warn:[hs] one', 'error:[boom] two', 'log:[x] three'], '原实现仍要收到');

  restore();
  fake.warn('[after] restore');
  logger.flushSync();
  assert.doesNotMatch(read(dir, 'hearthmate.log'), /after] restore/, '恢复后不再写文件');
  logger.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('installConsoleFileLogger：appender 抛错也不得打断业务 console 调用', () => {
  const seen: string[] = [];
  const fake = {
    log: (...a: unknown[]) => seen.push(String(a[0])),
    info: () => undefined,
    warn: () => undefined,
    error: () => undefined,
    debug: () => undefined,
  } as unknown as ConsoleLike;
  const restore = installConsoleFileLogger(
    {
      write: () => {
        throw new Error('disk on fire');
      },
    },
    fake,
  );
  assert.doesNotThrow(() => fake.log('still works'));
  assert.deepEqual(seen, ['still works']);
  restore();
});

test('诊断包：目录名不含冒号；环境说明含版本与侧车握手；三种回执互不同形', () => {
  const name = diagnosticsDirName('2026-09-19T08:00:00.123Z');
  assert.equal(name, 'hearthmate-diagnostics-2026-09-19T08-00-00-123Z');
  assert.doesNotMatch(name, /[:.]/, '目录名要能直接落到 Windows 文件系统');

  const text = diagnosticsEnvironmentText({
    createdAt: '2026-09-19T08:00:00.000Z',
    appVersion: '0.9.0',
    platform: 'win32',
    arch: 'x64',
    locale: 'zh-CN',
    versions: { electron: '38.0.0', node: '22.0.0' },
    userData: 'C:\\Users\\x\\AppData\\Roaming\\HearthMate',
    hsPath: 'C:\\Hearthstone\\Logs',
    sidecar: { version: '2.0.0', offsetsSchema: 'unity2019-22/v2', capabilities: ['hsWindow'] },
    hsWindowMode: 'borderless',
  });
  assert.match(text, /appVersion {5}0\.9\.0/);
  assert.match(text, /unity2019-22\/v2/);
  assert.match(text, /hsWindowMode {3}borderless/);
  assert.match(text, /electron {7}38\.0\.0/);
  assert.match(text, /logsDir {8}\(not found\)/, '缺省项要写明缺省而不是空白');

  assert.deepEqual(diagnosticsOk('/tmp/d', ['a.log']), {
    ok: true,
    path: '/tmp/d',
    files: ['a.log'],
  });
  assert.equal(diagnosticsCanceled().error, 'cancel');
  assert.equal(diagnosticsFailed().error, 'write');
});
