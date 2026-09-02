import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ArenaStore } from '../arenaStore';
import {
  feedArenaLogFile,
  listArenaSessionDirs,
  repairArenaFromLogs,
  repairArenaStoreFromLogs,
  shouldRepairArenaFromLogs,
} from '../arenaRepair';

const L = (s: string) => `D 12:34:56.0000000 ${s}`;

test('listArenaSessionDirs：按名排序取最近 limit 个', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-sessions-'));
  for (const name of [
    'Hearthstone_2026_01_01_00_00_00',
    'Hearthstone_2026_08_30_09_00_00',
    'Hearthstone_2026_08_29_09_00_00',
    'other',
  ]) {
    fs.mkdirSync(path.join(root, name));
  }
  const dirs = listArenaSessionDirs(root, 2);
  assert.equal(dirs.length, 2);
  assert.ok(dirs[0]!.endsWith('Hearthstone_2026_08_29_09_00_00'));
  assert.ok(dirs[1]!.endsWith('Hearthstone_2026_08_30_09_00_00'));
});

test('feedArenaLogFile + 稀有度裁剪：重放后传说不叠多份', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-feed-'));
  const session = path.join(dir, 'Hearthstone_2026_08_30_09_00_00');
  fs.mkdirSync(session);
  const log = path.join(session, 'Arena.log');
  fs.writeFileSync(
    log,
    [
      L('DraftManager.OnBegin - Got new draft deck with ID: 99'),
      L('Client chooses: 冬天爷爷麦格尼 (HERO_01q)'),
      L('Client chooses: 克罗雷船长 (CAP_106)'),
      L('Client chooses: 指挥官迦顿 (CATA_591)'),
      L('Client chooses: 托加 (TLC_102)'),
      L('Client chooses: 克罗雷船长 (CAP_106)'),
      L('Client chooses: 指挥官迦顿 (CATA_591)'),
      L('Client chooses: 克罗雷船长 (CAP_106)'),
      L('Client chooses: 克罗雷船长 (CAP_106)'), // 相邻回显
      L('Client chooses: 火炮长 (CAP_107)'),
    ].join('\n'),
    'utf8',
  );
  const store = new ArenaStore(path.join(dir, 'arena.json'), {
    persistDebounceMs: 0,
    rarityOf: (id) =>
      id === 'CAP_106' || id === 'CATA_591' || id === 'TLC_102' ? 'LEGENDARY' : 'COMMON',
  });
  // 先造脏数据；随后整文件 catchup 会 resetPicks 并按日志重放
  store.beginRun('draft:99');
  store.addPick('CATA_591', '指挥官迦顿');
  store.addPick('TLC_102', '托加');
  store.addPick('CAP_107', '占位');
  assert.ok(store.current()!.picks.length >= 1);

  assert.equal(feedArenaLogFile(store, log), true);
  store.clampAllPicks();
  const picks = store.current()!.picks.map((p) => p.cardId);
  // 预览三队后确认克罗雷：未选中的迦顿/托加不得入组
  assert.deepEqual(picks, ['CAP_106', 'CAP_107']);
  assert.ok(!picks.includes('CATA_591'));
  assert.ok(!picks.includes('TLC_102'));
  store.dispose();
});

test('shouldRepairArenaFromLogs：标记存在则跳过；无 Logs 根也不跑', () => {
  assert.equal(shouldRepairArenaFromLogs({ flagExists: false, logsRoot: 'D:/HS/Logs' }), true);
  assert.equal(shouldRepairArenaFromLogs({ flagExists: true, logsRoot: 'D:/HS/Logs' }), false);
  assert.equal(shouldRepairArenaFromLogs({ flagExists: false, logsRoot: '' }), false);
  assert.equal(shouldRepairArenaFromLogs({ flagExists: false, logsRoot: undefined }), false);
  assert.equal(shouldRepairArenaFromLogs({ flagExists: true, logsRoot: undefined }), false);
});

test('repairArenaStoreFromLogs：扫描会话目录', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-repair-'));
  const session = path.join(root, 'Hearthstone_2026_08_30_10_00_00');
  fs.mkdirSync(session);
  fs.writeFileSync(
    path.join(session, 'Arena.log'),
    [
      L('DraftManager.OnBegin - Got new draft deck with ID: 7'),
      L('Client chooses: 火球术 (CS2_029)'),
    ].join('\n'),
    'utf8',
  );
  const store = new ArenaStore(path.join(root, 'arena.json'), { persistDebounceMs: 0 });
  const counts = repairArenaFromLogs(store, root);
  assert.equal(counts.ok, 1);
  assert.equal(counts.scanned, 1);
  assert.equal(counts.skipped, 0);
  assert.equal(counts.failed, 0);
  assert.equal(repairArenaStoreFromLogs(store, root), 1, '旧签名仍返回成功文件数');
  assert.equal(store.current()?.picks.length, 1);
  store.dispose();
});

test('repairArenaFromLogs：缺日志 skipped；读失败 failed 并 warn 一次', () => {
  const warns: string[] = [];
  const origWarn = console.warn;
  console.warn = (...args: unknown[]) => {
    warns.push(args.map(String).join(' '));
  };
  try {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-repair-fail-'));
    const missing = path.join(root, 'Hearthstone_2026_08_30_10_00_00');
    const blocked = path.join(root, 'Hearthstone_2026_08_30_11_00_00');
    fs.mkdirSync(missing);
    fs.mkdirSync(blocked);
    fs.mkdirSync(path.join(blocked, 'Arena.log'));
    const store = new ArenaStore(path.join(root, 'arena.json'), { persistDebounceMs: 0 });
    const counts = repairArenaFromLogs(store, root);
    assert.equal(counts.scanned, 2);
    assert.equal(counts.skipped, 1);
    assert.equal(counts.failed, 1);
    assert.equal(counts.ok, 0);
    assert.equal(repairArenaStoreFromLogs(store, root), 0);
    assert.equal(
      warns.filter((w) => w.includes('[arenaRepair]')).length,
      1,
      '首个异常只 warn 一次',
    );
    assert.ok(warns[0]!.includes(path.join(blocked, 'Arena.log')));
    store.dispose();

    const notDir = path.join(root, 'not-a-dir');
    fs.writeFileSync(notDir, 'x');
    const listed = listArenaSessionDirs(notDir);
    assert.deepEqual(listed, []);
  } finally {
    console.warn = origWarn;
  }
});
