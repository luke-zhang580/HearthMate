import test from 'node:test';
import type { TestContext } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  parseSidecarLine,
  lineToMemState,
  memoryReaderStateOrDetached,
  MemoryReaderService,
  MAX_STDOUT_BUF,
  resolveSidecarManifest,
} from '../memoryReader';

/** 写入临时假侧车脚本（测试不依赖真实内存 / csc） */
function writeFakeSidecar(mode: 'ok' | 'fail' | 'crash'): string {
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-${mode}-${process.pid}.js`);
  const body = `
const mode = ${JSON.stringify(mode)};
function line(obj) { process.stdout.write(JSON.stringify(obj) + '\\n'); }
if (mode === 'fail') {
  line({ ok: false, err: 'simulated failure' });
} else if (mode === 'crash') {
  line({ ok: true, attached: false, pid: null, module: null });
  setTimeout(() => process.exit(1), 50);
} else {
  line({
    ok: true,
    attached: true,
    pid: 12345,
    module: 'mono-2.0-bdwgc.dll found',
    assemblies: 42,
    assemblyCSharp: true,
    scene: 3,
    rank: {
      standard: { league: 5, stars: 2, legend: 0 },
      wild: { league: 4, stars: 1, legend: 0 },
    },
    bgRating: 4500,
  });
}
process.stdin.setEncoding('utf8');
let buf = '';
process.stdin.on('data', (chunk) => {
  buf += chunk;
  if (buf.toLowerCase().includes('exit')) process.exit(0);
});
process.stdin.resume();
// 测试兜底：12s 后自动退出，避免孤儿进程拖住 npm test
setTimeout(() => process.exit(0), 12000);
`;
  fs.writeFileSync(file, body, 'utf8');
  return file;
}

function registerServiceCleanup(
  t: TestContext,
  svc: MemoryReaderService,
  tempFile?: string,
): void {
  t.after(() => {
    try {
      svc.stop();
    } finally {
      if (tempFile) fs.rmSync(tempFile, { force: true });
    }
  });
}

test('resolveSidecarManifest: 只解析目录内不可变产物', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-sidecar-manifest-'));
  const bytes = Buffer.from('fixture');
  const binaryHash = createHash('sha256').update(bytes).digest('hex');
  const exe = path.join(dir, `HmReader.${binaryHash.slice(0, 16)}.exe`);
  fs.writeFileSync(exe, bytes);
  fs.writeFileSync(
    path.join(dir, 'current.json'),
    JSON.stringify({ file: path.basename(exe), binaryHash }),
  );
  assert.equal(resolveSidecarManifest(dir), exe);
  fs.appendFileSync(exe, 'tampered');
  assert.equal(resolveSidecarManifest(dir), null, 'manifest 指向的二进制被修改后必须拒绝执行');
  fs.writeFileSync(exe, bytes);
  fs.writeFileSync(path.join(dir, 'current.json'), JSON.stringify({ file: path.basename(exe) }));
  assert.equal(resolveSidecarManifest(dir), null, '缺失完整 binaryHash 的旧 manifest 不再可信');
  fs.writeFileSync(path.join(dir, 'current.json'), JSON.stringify({ file: '..\\evil.exe' }));
  assert.equal(resolveSidecarManifest(dir), null);
});

test('parseSidecarLine: 合法 JSON / 非法行', () => {
  assert.equal(parseSidecarLine(''), null);
  assert.equal(parseSidecarLine('not json'), null);
  assert.deepEqual(parseSidecarLine('{"ok":true,"attached":false}'), {
    ok: true,
    attached: false,
  });
  const rich = parseSidecarLine(
    '{"ok":true,"attached":true,"pid":1,"module":"mono-2.0-bdwgc.dll found","scene":2,"rank":{"standard":{"league":5,"stars":3,"legend":0}},"bgRating":4000}',
  );
  assert.ok(rich);
  assert.equal(rich!.attached, true);
  assert.equal(rich!.scene, 2);
  assert.equal(rich!.bgRating, 4000);
});

test('lineToMemState: 错误行与天梯格式化', () => {
  assert.deepEqual(lineToMemState({ ok: false, err: 'boom' }), {
    attached: false,
    error: 'boom',
  });
  assert.deepEqual(memoryReaderStateOrDetached(undefined), { attached: false });
  assert.deepEqual(memoryReaderStateOrDetached({ attached: true, scene: 1 }), { attached: true, scene: 1 });
  const st = lineToMemState({
    ok: true,
    attached: true,
    scene: 3,
    rank: {
      standard: { league: 5, stars: 2, legend: 0 },
      wild: { league: 0, stars: 0, legend: 120 },
    },
    bgRating: 4500,
  });
  assert.equal(st.attached, true);
  assert.equal(st.scene, 3);
  assert.equal(st.bgRating, 4500);
  assert.ok(st.rank?.includes('标准'));
  assert.ok(st.rank?.includes('狂野传奇#120'));
  const draft = lineToMemState({
    ok: true,
    attached: true,
    arenaDraft: { choices: ['CS2_029', 'EX1_116', 'NEW1_019'] },
  });
  assert.deepEqual(draft.arenaChoices, ['CS2_029', 'EX1_116', 'NEW1_019']);
  assert.equal(
    lineToMemState({ ok: true, attached: true, arenaChoices: ['CS2_029', 'EX1_116'] }).arenaChoices,
    undefined,
  );
});

test('MemoryReaderService: 假 sidecar spawn/解析', async (t) => {
  const fake = writeFakeSidecar('ok');
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [fake],
    restartDelayMs: 50,
  });
  registerServiceCleanup(t, svc, fake);
  let hits = 0;
  await new Promise<void>((resolve, reject) => {
    const t = setTimeout(() => reject(new Error('timeout waiting sidecar line')), 5000);
    svc.onChange = () => {
      hits++;
      if (svc.current.attached) {
        clearTimeout(t);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.equal(svc.current.attached, true);
  assert.equal(svc.current.scene, 3);
  assert.equal(svc.current.bgRating, 4500);
  assert.ok(svc.current.rank);
  assert.ok(hits >= 1);
  svc.setEnabled(false);
  assert.equal(svc.current.attached, false);
});

test('MemoryReaderService: 错误 JSON 降级路径', async (t) => {
  const fake = writeFakeSidecar('fail');
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [fake],
    restartDelayMs: 50,
  });
  registerServiceCleanup(t, svc, fake);
  await new Promise<void>((resolve, reject) => {
    const t = setTimeout(() => reject(new Error('timeout')), 5000);
    svc.onChange = () => {
      if (svc.current.error) {
        clearTimeout(t);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.equal(svc.current.attached, false);
  assert.equal(svc.current.error, 'simulated failure');
});

test('MemoryReaderService: 缺失 exe 静默降级（不调用真实 csc）', (t) => {
  const missing = path.join(os.tmpdir(), `hm-missing-${process.pid}.exe`);
  const svc = new MemoryReaderService({
    spawnCommand: missing,
    spawnArgs: [],
    restartDelayMs: 10,
  });
  registerServiceCleanup(t, svc);
  svc.setEnabled(true);
  assert.equal(svc.current.attached, false);
});

test('MemoryReaderService: 打包模式缺失 exe 立即降级，绝不现场编译', (t) => {
  let buildCalls = 0;
  const svc = new MemoryReaderService({
    allowBuildSidecar: false,
    findExecutable: () => null,
    buildSidecar: () => {
      buildCalls++;
      return true;
    },
  });
  registerServiceCleanup(t, svc);
  svc.setEnabled(true);
  assert.equal(buildCalls, 0);
  assert.equal(svc.current.error, 'sidecar missing');
});

test('MemoryReaderService: stop 后即使仍 enabled 也不重启', async (t) => {
  const fake = writeFakeSidecar('ok');
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [fake],
    restartDelayMs: 40,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, fake);
  await new Promise<void>((resolve, reject) => {
    const t = setTimeout(() => reject(new Error('timeout')), 5000);
    svc.onChange = () => {
      if (svc.current.attached) {
        clearTimeout(t);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  let extra = 0;
  svc.onChange = () => {
    extra++;
  };
  svc.stop();
  await new Promise((r) => setTimeout(r, 150));
  assert.equal(extra, 0);
});

test('MemoryReaderService: 快速崩溃超过 5 次后放弃重启', async (t) => {
  const fake = writeFakeSidecar('crash');
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [fake],
    restartDelayMs: 30,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, fake);
  await new Promise<void>((resolve, reject) => {
    const t = setTimeout(() => reject(new Error('timeout waiting abandon')), 8000);
    svc.onChange = () => {
      if (String(svc.current.error || '').includes('abandoned')) {
        clearTimeout(t);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.match(String(svc.current.error), /abandoned/);
});

test('MemoryReaderService: 超长无换行 stdout 后仍能解析后续 JSON', async (t) => {
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-huge-${process.pid}.js`);
  fs.writeFileSync(
    file,
    `
process.stdout.write(${JSON.stringify('x'.repeat(MAX_STDOUT_BUF + 2048))});
process.stdout.write('\\n{"ok":true,"attached":true,"scene":7}\\n');
process.stdin.resume();
setTimeout(() => process.exit(0), 12000);
`,
    'utf8',
  );
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [file],
    restartDelayMs: 50,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, file);
  await new Promise<void>((resolve, reject) => {
    const t = setTimeout(() => reject(new Error('timeout huge stdout')), 5000);
    svc.onChange = () => {
      if (svc.current.attached && svc.current.scene === 7) {
        clearTimeout(t);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.equal(svc.current.scene, 7);
});
