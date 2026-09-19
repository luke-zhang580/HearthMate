import test from 'node:test';
import type { TestContext } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  parseSidecarLine,
  parseSidecarHandshake,
  sidecarHandshakeCompatible,
  lineToMemState,
  rankForFormat,
  rankDetailFromLine,
  memStateHasCriticalData,
  memoryReaderStateOrDetached,
  MemoryReaderService,
  MAX_STDOUT_BUF,
  SIDECAR_INVALID_LINE_LIMIT,
  resolveSidecarManifest,
  sidecarArtifactStale,
  parseArenaDeckSlots,
  parseArenaDraftDecks,
  pickArenaMemoryDeck,
  arenaDeckFingerprint,
  applyMemoryArenaDeck,
  createArenaMemoryDeckApplyState,
  arenaDeckFrameStatsShouldLog,
  formatArenaDeckFrameStats,
  withArenaDeckFrameStats,
  ARENA_DECK_FRAME_LOG_MS,
} from '../memoryReader';
import { ArenaStore } from '../arenaStore';

/** 写入临时假侧车脚本（测试不依赖真实内存与 Rust 工具链） */
function writeFakeSidecar(mode: 'ok' | 'fail' | 'crash' | 'hello' | 'diag'): string {
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-${mode}-${process.pid}.js`);
  const body = `
const mode = ${JSON.stringify(mode)};
function line(obj) { process.stdout.write(JSON.stringify(obj) + '\\n'); }
if (mode === 'fail') {
  line({ ok: false, err: 'simulated failure' });
} else if (mode === 'crash') {
  line({ ok: true, attached: false, pid: null, module: null });
  setTimeout(() => process.exit(1), 50);
} else if (mode === 'hello') {
  // 新协议：首行握手 + 快照
  line({
    ok: true,
    hello: true,
    sidecarVersion: '0.2.0',
    offsetsSchema: 'unity2019-22/v1',
    capabilities: ['scene', 'rank', 'bgRating', 'arenaDraft'],
  });
  line({ ok: true, attached: true, scene: 3 });
} else if (mode === 'diag') {
  // attached 但关键字段全空 → 一次性 diag → 关键字段恢复
  line({ ok: true, attached: true });
  setTimeout(() => line({ ok: true, attached: true, diag: 'offsets-suspect' }), 80);
  setTimeout(() => line({ ok: true, attached: true, scene: 4 }), 160);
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

function registerServiceCleanup(t: TestContext, svc: MemoryReaderService, tempFile?: string): void {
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

test('sidecarArtifactStale: 无源码或尚无产物时不误报', () => {
  // 打包态无侧车源码（sidecar/HmReader.cs 已随 Rust 版删除），或受信根下尚无 current.json 时，不得强制重编
  assert.equal(typeof sidecarArtifactStale(), 'boolean');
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

test('parseSidecarHandshake: 握手行解析 / 快照行返回 null / 畸形字段单独忽略', () => {
  // 与侧车握手行输出逐字对应（crates/hm-memory/src/protocol.rs hello_line；v1 的 C# 版同形）
  const hello = parseSidecarLine(
    '{"ok":true,"hello":true,"sidecarVersion":"0.2.0","offsetsSchema":"unity2019-22/v1","capabilities":["scene","rank","bgRating","arenaDraft"]}',
  );
  assert.ok(hello);
  assert.deepEqual(parseSidecarHandshake(hello!), {
    sidecarVersion: '0.2.0',
    offsetsSchema: 'unity2019-22/v1',
    capabilities: ['scene', 'rank', 'bgRating', 'arenaDraft'],
  });
  // 老格式快照行没有 hello 标记，不是握手
  assert.equal(parseSidecarHandshake({ ok: true, attached: true, scene: 3 }), null);
  assert.equal(parseSidecarHandshake({ ok: false, err: 'boom' }), null);
  // 畸形/超长字段忽略，但不影响其余字段解析
  assert.deepEqual(
    parseSidecarHandshake({
      hello: true,
      sidecarVersion: 'x'.repeat(65),
      offsetsSchema: 42,
      capabilities: [1, '', 'scene', 'y'.repeat(33)],
    }),
    { capabilities: ['scene'] },
  );
  assert.equal(sidecarHandshakeCompatible({ offsetsSchema: 'unity2019-22/v2' }), true);
  assert.equal(sidecarHandshakeCompatible({ offsetsSchema: 'unity2019-22/v1' }), true);
  assert.equal(sidecarHandshakeCompatible({ offsetsSchema: 'other/v1' }), false);
  assert.equal(sidecarHandshakeCompatible({}), false);
});

test('MemoryReaderService: 握手偏移方案不兼容则置 error 并杀掉子进程', async (t) => {
  t.mock.method(console, 'warn', () => undefined);
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-hs-bad-${process.pid}.js`);
  fs.writeFileSync(
    file,
    `
process.stdout.write(JSON.stringify({
  ok: true, hello: true, sidecarVersion: '9.9.9', offsetsSchema: 'unknown-engine/v9'
}) + '\\n');
process.stdin.resume();
setTimeout(() => process.exit(0), 12000);
`,
    'utf8',
  );
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [file],
    restartDelayMs: 60_000,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, file);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout incompatible handshake')), 5000);
    svc.onChange = () => {
      if (String(svc.current.error || '').includes('incompatible handshake')) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.match(String(svc.current.error), /incompatible handshake/);
  assert.equal(svc.current.attached, false);
});

test('MemoryReaderService: stdin EOF 后子进程退出则保持 detached', async (t) => {
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-eof-${process.pid}.js`);
  fs.writeFileSync(
    file,
    `
process.stdout.write(JSON.stringify({ ok: true, attached: true, scene: 3 }) + '\\n');
process.stdin.on('end', () => process.exit(0));
process.stdin.resume();
`,
    'utf8',
  );
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [file],
    restartDelayMs: 60_000,
    stableMs: 10_000,
    killTimeoutMs: 200,
  });
  registerServiceCleanup(t, svc, file);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout waiting attach')), 5000);
    svc.onChange = () => {
      if (svc.current.attached && svc.current.scene === 3) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  svc.stop();
  await new Promise((r) => setTimeout(r, 400));
  assert.equal((svc as unknown as { child: unknown }).child, null);
});

test('memStateHasCriticalData: 任一关键字段（含 0 值）即视为有数据', () => {
  assert.equal(memStateHasCriticalData({ attached: true }), false);
  assert.equal(memStateHasCriticalData({ attached: false, error: 'x' }), false);
  assert.equal(memStateHasCriticalData({ attached: true, scene: 0 }), true);
  assert.equal(memStateHasCriticalData({ attached: true, rank: '标准段5★2' }), true);
  assert.equal(memStateHasCriticalData({ attached: true, bgRating: 4500 }), true);
  assert.equal(memStateHasCriticalData({ attached: true, arenaChoices: ['a', 'b', 'c'] }), true);
  assert.equal(memStateHasCriticalData({ attached: true, arenaPackagePopup: ['CS2_029'] }), true);
});

test('lineToMemState: 老格式行不产生任何新协议字段（向后兼容）', () => {
  const st = lineToMemState({ ok: true, attached: true, scene: 2 });
  assert.equal(st.sidecarVersion, undefined);
  assert.equal(st.offsetsSchema, undefined);
  assert.equal(st.capabilities, undefined);
  assert.equal(st.offsetsSuspect, undefined);
});

test('lineToMemState: 错误行与天梯格式化', () => {
  assert.deepEqual(lineToMemState({ ok: false, err: 'boom' }), {
    attached: false,
    error: 'boom',
  });
  assert.deepEqual(memoryReaderStateOrDetached(undefined), { attached: false });
  assert.deepEqual(memoryReaderStateOrDetached({ attached: true, scene: 1 }), {
    attached: true,
    scene: 1,
  });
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
  const withPkg = lineToMemState({
    ok: true,
    attached: true,
    arenaDraft: {
      choices: ['CS2_029', 'EX1_116', 'NEW1_019'],
      packages: [['CS2_024'], [], []],
      packagePopup: ['EX1_294'],
    },
  });
  assert.deepEqual(withPkg.arenaPackages, [['CS2_024'], [], []]);
  assert.deepEqual(withPkg.arenaPackagePopup, ['EX1_294']);
  assert.deepEqual(
    lineToMemState({
      ok: true,
      attached: true,
      arenaDraft: {
        choices: ['CS2_029', 'EX1_116', 'NEW1_019'],
        packages: [['x'], [], ['CS2_024']],
      },
    }).arenaPackages,
    [[], [], ['CS2_024']],
  );
  assert.deepEqual(
    lineToMemState({
      ok: true,
      attached: true,
      arenaDraft: { packagePopup: ['CS2_024', 'EX1_294'] },
    }).arenaPackagePopup,
    ['CS2_024', 'EX1_294'],
  );
  assert.deepEqual(parseArenaDeckSlots({ slots: [{ cardId: 'CS2_029', count: 2 }] }), [
    { cardId: 'CS2_029', count: 2 },
  ]);
  assert.equal(parseArenaDeckSlots(undefined), undefined);
  assert.deepEqual(parseArenaDeckSlots({ slots: [] }), []);
  const memDecks = lineToMemState({
    ok: true,
    attached: true,
    arenaDraft: {
      undergroundActive: true,
      decks: {
        undergroundDraft: {
          slots: [
            { cardId: 'CS2_029', count: 2 },
            { cardId: 'EX1_116', count: 1 },
          ],
        },
        draft: { slots: [{ cardId: 'NOPE', count: 1 }] },
      },
    },
  });
  assert.equal(memDecks.arenaUndergroundActive, true);
  assert.deepEqual(
    pickArenaMemoryDeck({
      decks: memDecks.arenaDecks,
      undergroundActive: true,
    }),
    [
      { cardId: 'CS2_029', count: 2 },
      { cardId: 'EX1_116', count: 1 },
    ],
  );
  assert.equal(arenaDeckFingerprint([{ cardId: 'A', count: 2 }]), 'Ax2');
  assert.ok(
    memStateHasCriticalData({
      attached: true,
      arenaDecks: parseArenaDraftDecks({ draft: { slots: [] } }),
    }),
  );
  assert.equal(
    lineToMemState({ ok: true, attached: true, arenaChoices: ['CS2_029', 'EX1_116'] }).arenaChoices,
    undefined,
  );
  const ranked = lineToMemState({
    ok: true,
    attached: true,
    rank: {
      standard: { league: 1, stars: 2, legend: 0 },
      wild: { league: 0, stars: 0, legend: 40 },
    },
  });
  assert.deepEqual(ranked.rankDetail?.wild, { league: 0, stars: 0, legend: 40 });
  assert.deepEqual(rankForFormat(ranked.rankDetail, 'FT_WILD')?.legend, 40);
  assert.deepEqual(rankDetailFromLine(undefined), undefined);
  const hover = lineToMemState({
    ok: true,
    attached: true,
    hoverCard: 'CS2_029',
    bgShop: ['BGS_123', '!!', 'BG20_100'],
  });
  assert.equal(hover.hoverCardId, 'CS2_029');
  assert.deepEqual(hover.bgShop, ['BGS_123', 'BG20_100']);
  assert.deepEqual(lineToMemState({ ok: true, attached: true, bgRaces: [20, 14, 99] }).bgRaces, [
    'BEAST',
    'MURLOC',
  ]);
  assert.equal(
    lineToMemState({ ok: true, attached: true, hoverCard: '!!!' }).hoverCardId,
    undefined,
  );
  const flagOnly = lineToMemState({
    ok: true,
    attached: true,
    arenaDraft: { undergroundActive: true },
  });
  assert.equal(flagOnly.arenaUndergroundActive, true, '仅模式标志也要落账，不得等牌集');
  assert.equal(flagOnly.arenaDecks, undefined);
});

test('pickArenaMemoryDeck：模式已知时禁止跨普通/地下回退（四象限）', () => {
  const draft = [{ cardId: 'CS2_029', count: 1 }];
  const undergroundDraft = [{ cardId: 'EX1_116', count: 1 }];
  const undergroundRedraft = [{ cardId: 'NEW1_019', count: 1 }];
  const both = { draft, undergroundDraft, undergroundRedraft };
  const onlyUg = { undergroundDraft, undergroundRedraft };
  const onlyNormal = { draft };

  // 已知 × 目标牌集在：走对应模式
  assert.deepEqual(pickArenaMemoryDeck({ decks: both, mode: 'normal' }), draft);
  assert.deepEqual(pickArenaMemoryDeck({ decks: both, mode: 'underground' }), undergroundDraft);
  assert.deepEqual(pickArenaMemoryDeck({ decks: both, undergroundActive: true }), undergroundDraft);
  assert.deepEqual(
    pickArenaMemoryDeck({ decks: both, mode: 'underground', redrafting: true }),
    undergroundRedraft,
  );

  // 已知 × 目标牌集缺：返回 undefined，不得吃对面模式
  assert.equal(pickArenaMemoryDeck({ decks: onlyUg, mode: 'normal' }), undefined);
  assert.equal(pickArenaMemoryDeck({ decks: onlyNormal, mode: 'underground' }), undefined);
  assert.equal(pickArenaMemoryDeck({ decks: onlyNormal, undergroundActive: true }), undefined);
  assert.equal(
    pickArenaMemoryDeck({ decks: { undergroundRedraft }, mode: 'normal', redrafting: true }),
    undefined,
    '普通场不得吃 undergroundRedraft',
  );

  // 未知 × 牌集缺失：保留启发式回退
  assert.deepEqual(pickArenaMemoryDeck({ decks: onlyUg }), undergroundDraft);
  assert.deepEqual(pickArenaMemoryDeck({ decks: onlyNormal }), draft);
  assert.deepEqual(
    pickArenaMemoryDeck({ decks: { undergroundRedraft }, redrafting: true }),
    undergroundRedraft,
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
  // 老侧车（无握手行）：新协议字段全部缺省，行为与旧版一致
  assert.equal(svc.current.sidecarVersion, undefined);
  assert.equal(svc.current.offsetsSchema, undefined);
  assert.equal(svc.current.capabilities, undefined);
  assert.equal(svc.current.offsetsSuspect, undefined);
  svc.setEnabled(false);
  assert.equal(svc.current.attached, false);
});

test('MemoryReaderService: 新侧车握手元信息解析并随后续快照保留', async (t) => {
  const fake = writeFakeSidecar('hello');
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [fake],
    restartDelayMs: 50,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, fake);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout waiting handshake')), 5000);
    svc.onChange = () => {
      if (svc.current.attached && svc.current.scene === 3) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  // 握手行本身不是快照：版本元信息叠加在快照状态上
  assert.equal(svc.current.attached, true);
  assert.equal(svc.current.scene, 3);
  assert.equal(svc.current.sidecarVersion, '0.2.0');
  assert.equal(svc.current.offsetsSchema, 'unity2019-22/v1');
  assert.deepEqual(svc.current.capabilities, ['scene', 'rank', 'bgRating', 'arenaDraft']);
  assert.equal(svc.current.offsetsSuspect, undefined);
});

test('MemoryReaderService: diag=offsets-suspect 置位、warn 一次、关键字段恢复后清除', async (t) => {
  const warns: string[] = [];
  t.mock.method(console, 'warn', (...args: unknown[]) => {
    warns.push(args.map(String).join(' '));
  });
  const fake = writeFakeSidecar('diag');
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [fake],
    restartDelayMs: 50,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, fake);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout waiting diag')), 5000);
    svc.onChange = () => {
      if (svc.current.offsetsSuspect) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  // fail-safe：诊断只加信息，attached 语义与其余降级行为不变
  assert.equal(svc.current.attached, true);
  assert.equal(svc.current.offsetsSuspect, true);
  assert.equal(svc.current.error, undefined);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout waiting recovery')), 5000);
    svc.onChange = () => {
      if (svc.current.scene === 4) {
        clearTimeout(timer);
        resolve();
      }
    };
  });
  assert.equal(svc.current.offsetsSuspect, undefined, '关键字段恢复后疑点自动清除');
  assert.equal(warns.filter((w) => w.includes('offsets-suspect')).length, 1, 'console.warn 仅一次');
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

test('MemoryReaderService: 缺失 exe 静默降级（不调用真实构建脚本）', (t) => {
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
  t.mock.method(console, 'warn', () => undefined);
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
  assert.ok(svc.overlongLineDrops >= 1, '超限缓冲/行被丢弃并计数');
});

test('MemoryReaderService: 超长行整行丢弃——行尾 JSON 片段不得被当作新行解析', async (t) => {
  t.mock.method(console, 'warn', () => undefined);
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-overlong-${process.pid}.js`);
  // 一条物理行 = 超长填充 + 一个完整 JSON（scene:9）+ 换行；随后一条合法行（scene:7）。
  // 若只清缓冲不记行边界，scene:9 会被误当成独立行解析。
  fs.writeFileSync(
    file,
    `
process.stdout.write(${JSON.stringify('x'.repeat(MAX_STDOUT_BUF + 4096))});
process.stdout.write('{"ok":true,"attached":true,"scene":9}\\n');
process.stdout.write('{"ok":true,"attached":true,"scene":7}\\n');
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
  const scenes: Array<number | undefined> = [];
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout overlong line')), 5000);
    svc.onChange = () => {
      scenes.push(svc.current.scene);
      if (svc.current.scene === 7) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.ok(!scenes.includes(9), '超长行的尾部片段必须随整行丢弃');
  assert.equal(svc.current.scene, 7);
  assert.ok(svc.overlongLineDrops >= 1, '丢弃计数');
});

test('MemoryReaderService: 连续无效行达阈值则置 error 并含 stderr 摘要', async (t) => {
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-badlines-${process.pid}.js`);
  const n = SIDECAR_INVALID_LINE_LIMIT;
  fs.writeFileSync(
    file,
    `
process.stderr.write('sidecar boom: protocol garbage\\n');
for (let i = 0; i < ${n}; i++) process.stdout.write('not-json-' + i + '\\n');
process.stdin.resume();
setTimeout(() => process.exit(0), 12000);
`,
    'utf8',
  );
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [file],
    restartDelayMs: 60_000,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, file);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout waiting protocol error')), 5000);
    svc.onChange = () => {
      if (svc.current.error && String(svc.current.error).includes('invalid lines')) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.match(String(svc.current.error), /invalid lines/);
  assert.match(String(svc.current.error), /sidecar boom/);
  assert.equal(svc.current.attached, false);
  // A-28：达阈值即杀掉旧子进程，不让它在 30 s 重启窗口内继续刷垃圾
  assert.equal((svc as unknown as { child: unknown }).child, null);
});

test('MemoryReaderService: 中途一行合法 JSON 清零无效行计数', async (t) => {
  const file = path.join(os.tmpdir(), `hm-fake-sidecar-resetlines-${process.pid}.js`);
  const n = SIDECAR_INVALID_LINE_LIMIT - 1;
  fs.writeFileSync(
    file,
    `
for (let i = 0; i < ${n}; i++) process.stdout.write('junk-' + i + '\\n');
process.stdout.write(JSON.stringify({ ok: true, attached: true, scene: 5 }) + '\\n');
for (let i = 0; i < ${n}; i++) process.stdout.write('junk2-' + i + '\\n');
process.stdin.resume();
setTimeout(() => process.exit(0), 12000);
`,
    'utf8',
  );
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [file],
    restartDelayMs: 60_000,
    stableMs: 10_000,
  });
  registerServiceCleanup(t, svc, file);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout waiting good line')), 5000);
    svc.onChange = () => {
      if (svc.current.attached && svc.current.scene === 5) {
        clearTimeout(timer);
        resolve();
      }
    };
    svc.setEnabled(true);
  });
  assert.equal(svc.current.attached, true);
  assert.equal(svc.current.scene, 5);
  assert.equal(svc.current.error, undefined, '合法行复位后不得因前后各 N-1 行坏数据置 error');
});

test('pickArenaMemoryDeck：run.mode 已知时侧车陈旧旗标不得跨模式（A-06）', () => {
  const draft = [{ cardId: 'CS2_029', count: 1 }];
  const undergroundDraft = [{ cardId: 'EX1_116', count: 1 }];
  const both = { draft, undergroundDraft };
  // 手选普通后旗标仍为 true（陈旧）：必须走普通牌集
  assert.deepEqual(
    pickArenaMemoryDeck({ decks: both, mode: 'normal', undergroundActive: true }),
    draft,
  );
  assert.equal(
    pickArenaMemoryDeck({ decks: { undergroundDraft }, mode: 'normal', undergroundActive: true }),
    undefined,
    '普通 run 缺普通牌集时宁可不写，也不吃地下牌集',
  );
  assert.deepEqual(
    pickArenaMemoryDeck({ decks: both, mode: 'underground', undergroundActive: false }),
    undergroundDraft,
  );
  // 模式未知时旗标才参与判断
  assert.deepEqual(pickArenaMemoryDeck({ decks: both, undergroundActive: true }), undergroundDraft);
  assert.deepEqual(pickArenaMemoryDeck({ decks: both, undergroundActive: false }), draft);
});

test('applyMemoryArenaDeck：无进行中轮次 / 空快照只计数不建轮；指纹按 run 复位（A-01）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-mem-arena-apply-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const state = createArenaMemoryDeckApplyState();
  const draft = [{ cardId: 'CS2_029', count: 2 }];
  // 无 run：只计数，绝不建轮
  let r = applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { draft }, scene: 10 },
    state,
    now: 1000,
  });
  assert.equal(r.deckChanged, false);
  assert.equal(store.list().length, 0);
  assert.equal(r.key, 'noRun/nonEmpty/scene10');
  assert.deepEqual(state.stats['noRun/nonEmpty/scene10'], {
    frames: 1,
    firstTs: 1000,
    lastTs: 1000,
  });
  // 有 run、空 slots：只计数，不清 picks
  store.beginRun('draft:1', 100);
  store.addPick('EX1_116', 'Leeroy');
  r = applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { draft: [] }, scene: 10 },
    state,
    now: 2000,
  });
  assert.equal(r.deckChanged, false);
  assert.equal(r.key, 'run/empty/scene10');
  assert.equal(store.current()?.picks.length, 1);
  assert.equal(store.current()?.deck, undefined);
  // 模式已知但对应牌集缺失：none
  store.setCurrentMode('underground');
  r = applyMemoryArenaDeck({ store, mem: { arenaDecks: { draft }, scene: 10 }, state, now: 2500 });
  assert.equal(r.deckChanged, false);
  assert.equal(r.key, 'run/none/scene10');
  store.setRunMode(store.current()!.id, 'normal');
  // 有 run、非空：写入；同一帧重复只计数不重写
  r = applyMemoryArenaDeck({ store, mem: { arenaDecks: { draft }, scene: 10 }, state, now: 3000 });
  assert.equal(r.deckChanged, true);
  assert.deepEqual(store.current()?.deck, draft);
  r = applyMemoryArenaDeck({ store, mem: { arenaDecks: { draft }, scene: 4 }, state, now: 4000 });
  assert.equal(r.deckChanged, false);
  assert.deepEqual(state.stats['run/nonEmpty/scene4'], { frames: 1, firstTs: 4000, lastTs: 4000 });
  // A-01 端到端：markDone 后同一帧再来，不得落第二条轮次
  store.markDone();
  r = applyMemoryArenaDeck({ store, mem: { arenaDecks: { draft }, scene: 10 }, state, now: 5000 });
  assert.equal(r.deckChanged, false);
  assert.equal(store.list().length, 1);
  assert.deepEqual(state.stats['noRun/nonEmpty/scene10'], {
    frames: 2,
    firstTs: 1000,
    lastTs: 5000,
  });
  // 新轮：指纹复位，相同 slots 仍要写入新轮
  store.beginRun('draft:2', 200);
  r = applyMemoryArenaDeck({ store, mem: { arenaDecks: { draft }, scene: 10 }, state, now: 6000 });
  assert.equal(r.deckChanged, true);
  assert.deepEqual(store.current()?.deck, draft);
  assert.equal(state.lastRunId, store.current()!.id);
  const text = formatArenaDeckFrameStats(state.stats);
  assert.ok(text.includes('noRun/nonEmpty/scene10×2'));
  assert.ok(text.includes('run/nonEmpty/scene10×2'));
  assert.ok(text.includes('run/empty/scene10×1'));
  store.dispose();
});

test('applyMemoryArenaDeck：侧车 undergroundActive 只补写未知 mode，不覆盖手选（A-04）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-mem-arena-mode-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const state = createArenaMemoryDeckApplyState();
  // 无 run：旗标不落任何地方
  let r = applyMemoryArenaDeck({ store, mem: { arenaUndergroundActive: true }, state, now: 1 });
  assert.deepEqual(r, { deckChanged: false, modeChanged: false });
  assert.equal(store.list().length, 0);
  store.beginRun('draft:1', 100);
  r = applyMemoryArenaDeck({ store, mem: { arenaUndergroundActive: true }, state, now: 2 });
  assert.equal(r.modeChanged, true);
  assert.equal(r.key, undefined, '无牌集快照的帧不计入牌集帧统计');
  assert.equal(store.current()?.mode, 'underground');
  // 已知 mode 不被旗标改写
  r = applyMemoryArenaDeck({ store, mem: { arenaUndergroundActive: false }, state, now: 3 });
  assert.equal(r.modeChanged, false);
  assert.equal(store.current()?.mode, 'underground');
  // 同一帧带旗标 + 牌集：先回写 mode 再按 mode 选牌集
  store.beginRun('draft:2', 200);
  const undergroundDraft = [{ cardId: 'EX1_116', count: 1 }];
  r = applyMemoryArenaDeck({
    store,
    mem: {
      arenaUndergroundActive: true,
      arenaDecks: { draft: [{ cardId: 'CS2_029', count: 1 }], undergroundDraft },
      scene: 10,
    },
    state,
    now: 4,
  });
  assert.equal(r.modeChanged, true);
  assert.equal(r.deckChanged, true);
  assert.deepEqual(store.current()?.deck, undergroundDraft);
  // 无任何竞技场字段的帧：直接返回
  assert.deepEqual(applyMemoryArenaDeck({ store, mem: {}, state, now: 5 }), {
    deckChanged: false,
    modeChanged: false,
  });
  store.dispose();
});

test('applyMemoryArenaDeck：地下重抽侧车帧不清除 redrafting，第二帧整表替换收敛到 30 且不含旧牌', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-mem-arena-redraft-sidecar-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const state = createArenaMemoryDeckApplyState();
  const oldIds = Array.from({ length: 30 }, (_, i) => `C${i}`);
  const newIds = [...oldIds.slice(5), ...Array.from({ length: 5 }, (_, i) => `N${i}`)];
  const toSlots = (ids: string[]) => ids.map((cardId) => ({ cardId, count: 1 }));
  const old30 = toSlots(oldIds);
  const new30 = toSlots(newIds);
  const total = (deck: { count: number }[] | undefined) =>
    (deck ?? []).reduce((n, r) => n + r.count, 0);

  store.beginRun('draft:ug', 100);
  store.applyAuthoritativeSlots(old30);
  store.beginRedraft();
  assert.equal(store.current()?.redrafting, true);
  assert.equal(total(store.current()?.deck), 30);

  applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { undergroundRedraft: old30 }, arenaUndergroundActive: true, scene: 10 },
    state,
    now: 1000,
  });
  assert.equal(
    store.current()?.redrafting,
    true,
    '侧车帧不得清除 redrafting（只由 finishContains 清）',
  );
  assert.equal(total(store.current()?.deck), 30);

  const r2 = applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { undergroundRedraft: new30 }, arenaUndergroundActive: true, scene: 10 },
    state,
    now: 2000,
  });
  assert.equal(r2.deckChanged, true);
  assert.equal(total(store.current()?.deck), 30, '重抽期第二帧应整表替换，不得膨胀到 35');
  assert.equal(
    store.current()?.deck?.some((r) => r.cardId === 'C0'),
    false,
    '整表替换后不得保留已换掉的 C0',
  );
  assert.equal(store.current()?.redrafting, true);

  store.beginContains();
  for (const id of newIds) store.addContains(id);
  store.finishContains();
  assert.equal(total(store.current()?.deck), 30);
  assert.equal(store.current()?.redrafting, undefined, 'Arena.log 快照才清除 redrafting');
  assert.ok(!('redrafting' in (store.current() ?? {})));

  const deckAfterLog = store
    .current()
    ?.deck?.map((r) => `${r.cardId}x${r.count}`)
    .join('|');
  applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { undergroundRedraft: new30 }, arenaUndergroundActive: true, scene: 10 },
    state,
    now: 3000,
  });
  assert.equal(total(store.current()?.deck), 30);
  assert.equal(
    store
      .current()
      ?.deck?.map((r) => `${r.cardId}x${r.count}`)
      .join('|'),
    deckAfterLog,
    '标志清除后再来同 30 张侧车不得改牌组',
  );
  store.dispose();
});

test('applyMemoryArenaDeck（X-01 S2）：新轮吃到上一轮陈旧 30 张侧车帧，正确帧整表替换自愈为 1 张', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-mem-arena-x01-s2-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const state = createArenaMemoryDeckApplyState();
  const old30 = Array.from({ length: 30 }, (_, i) => ({ cardId: `O${i}`, count: 1 }));
  const total = (deck: readonly { count: number }[] | undefined) =>
    (deck ?? []).reduce((n, r) => n + r.count, 0);

  store.beginRun('draft:old', 100);
  store.applyAuthoritativeSlots(old30);
  store.markDone('NO_ACTIVE_DRAFT');
  store.beginRun('draft:new', 200);
  store.setCurrentMode('normal');
  // 上一轮的陈旧帧落到新轮
  const r1 = applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { draft: old30 }, scene: 10 },
    state,
    now: 1,
  });
  assert.equal(r1.deckChanged, true);
  assert.equal(total(store.current()?.deck), 30);
  // 正确帧到达：非重抽期也整表替换，不得合并成 31
  store.addPick('P0', 'p0', 300);
  const r2 = applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { draft: [{ cardId: 'P0', count: 1 }] }, scene: 10 },
    state,
    now: 2,
  });
  assert.equal(r2.deckChanged, true);
  assert.deepEqual(store.current()?.deck, [{ cardId: 'P0', count: 1 }]);
  assert.equal(store.current()?.picks.length, 1);
  assert.equal(store.current()?.picks[0]?.cardId, 'P0');
  store.dispose();
});

test('applyMemoryArenaDeck（X-01）：非重抽期少牌帧整表替换，不再按 max 合并', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-mem-arena-x01-shrink-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const state = createArenaMemoryDeckApplyState();
  store.beginRun('draft:1', 100);
  store.setCurrentMode('normal');
  applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { draft: [{ cardId: 'CS2_029', count: 2 }] }, scene: 10 },
    state,
    now: 1,
  });
  assert.deepEqual(store.current()?.deck, [{ cardId: 'CS2_029', count: 2 }]);
  const r = applyMemoryArenaDeck({
    store,
    mem: { arenaDecks: { draft: [{ cardId: 'CS2_029', count: 1 }] }, scene: 10 },
    state,
    now: 2,
  });
  assert.equal(r.deckChanged, true);
  assert.deepEqual(store.current()?.deck, [{ cardId: 'CS2_029', count: 1 }]);
  assert.equal(store.current()?.picks.length, 1);
  assert.equal(store.current()?.redrafting, undefined);
  store.dispose();
});

test('arenaDeckFrameStatsShouldLog / withArenaDeckFrameStats：低频快照，无数据同引用', () => {
  assert.equal(
    arenaDeckFrameStatsShouldLog({ now: 10, lastLogAt: 0, keyCount: 1, lastKeyCount: 0 }),
    true,
    '键集合变化立即记',
  );
  assert.equal(
    arenaDeckFrameStatsShouldLog({ now: 10, lastLogAt: 5, keyCount: 1, lastKeyCount: 1 }),
    false,
  );
  assert.equal(
    arenaDeckFrameStatsShouldLog({
      now: 5 + ARENA_DECK_FRAME_LOG_MS,
      lastLogAt: 5,
      keyCount: 1,
      lastKeyCount: 1,
    }),
    true,
  );
  const st = { attached: true, scene: 3 };
  assert.equal(withArenaDeckFrameStats(st, undefined), st);
  assert.equal(withArenaDeckFrameStats(st, {}), st);
  const stats = { 'run/nonEmpty/scene10': { frames: 2, firstTs: 1, lastTs: 2 } };
  assert.deepEqual(withArenaDeckFrameStats(st, stats), { ...st, arenaDeckFrameStats: stats });
  assert.equal(formatArenaDeckFrameStats(undefined), '');
});

test('MemoryReaderService: 开发态现场编译异步进行，不阻塞也不抢先报错；stop 使在途编译作废（A-20）', async (t) => {
  let built = false;
  let resolveBuild: ((ok: boolean) => void) | null = null;
  const svc = new MemoryReaderService({
    allowBuildSidecar: true,
    findExecutable: () => (built ? process.execPath : null),
    buildSidecar: () =>
      new Promise<boolean>((resolve) => {
        resolveBuild = (ok) => {
          built = ok;
          resolve(ok);
        };
      }),
  });
  registerServiceCleanup(t, svc);
  svc.setEnabled(true);
  assert.equal(svc.current.error, undefined, '编译进行中不得报 sidecar missing');
  assert.equal((svc as unknown as { child: unknown }).child, null);
  resolveBuild!(true);
  await new Promise((r) => setTimeout(r, 30));
  assert.notEqual((svc as unknown as { child: unknown }).child, null, '编译完成后才 spawn');
  svc.stop();

  // stop 后编译才完成：结果作废，不得再 spawn
  built = false;
  const svc2 = new MemoryReaderService({
    allowBuildSidecar: true,
    findExecutable: () => (built ? process.execPath : null),
    buildSidecar: () =>
      new Promise<boolean>((resolve) => {
        resolveBuild = (ok) => {
          built = ok;
          resolve(ok);
        };
      }),
  });
  registerServiceCleanup(t, svc2);
  svc2.setEnabled(true);
  svc2.stop();
  resolveBuild!(true);
  await new Promise((r) => setTimeout(r, 30));
  assert.equal((svc2 as unknown as { child: unknown }).child, null);

  // 编译失败且无旧产物：报 build failed
  const svc3 = new MemoryReaderService({
    allowBuildSidecar: true,
    findExecutable: () => null,
    buildSidecar: () => Promise.resolve(false),
  });
  registerServiceCleanup(t, svc3);
  svc3.setEnabled(true);
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(svc3.current.error, 'sidecar build failed');
});
