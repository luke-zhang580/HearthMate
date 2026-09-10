import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ArenaStore } from '../arenaStore';
import {
  feedArenaLogFile,
  feedArenaLogFileAsync,
  listArenaSessionDirs,
  repairArenaFromLogs,
  repairArenaFromLogsAsync,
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

test('repairArenaFromLogsAsync：异步读盘，计数与同步版一致；缺文件 skipped、缺根目录不报错（A-14）', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-repair-async-'));
  const s1 = path.join(root, 'Hearthstone_2026_08_30_10_00_00');
  const s2 = path.join(root, 'Hearthstone_2026_08_31_10_00_00');
  fs.mkdirSync(s1);
  fs.mkdirSync(s2);
  fs.writeFileSync(
    path.join(s1, 'Arena.log'),
    [
      L('DraftManager.OnBegin - Got new draft deck with ID: 7'),
      L('Client chooses: 火球术 (CS2_029)'),
    ].join('\n'),
    'utf8',
  );
  const store = new ArenaStore(path.join(root, 'arena.json'), { persistDebounceMs: 0 });
  const counts = await repairArenaFromLogsAsync(store, root);
  assert.deepEqual(counts, { scanned: 2, skipped: 1, failed: 0, ok: 1 });
  assert.equal(store.current()?.picks.length, 1);
  assert.equal(await feedArenaLogFileAsync(store, path.join(s2, 'Arena.log')), false);
  const missingRoot = await repairArenaFromLogsAsync(store, path.join(root, 'nope'));
  assert.deepEqual(missingRoot, { scanned: 0, skipped: 0, failed: 0, ok: 0 });
  store.dispose();
});

test('跨文件重放：上一会话未消费的快照队列不得吞掉本会话的结束信号（A-14）', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-repair-cross-'));
  const s1 = path.join(root, 'Hearthstone_2026_08_30_10_00_00');
  const s2 = path.join(root, 'Hearthstone_2026_08_31_10_00_00');
  fs.mkdirSync(s1);
  fs.mkdirSync(s2);
  // 会话 1：新轮 + 权威快照，随后游戏被关掉（没有 IN_REWARDS）
  fs.writeFileSync(
    path.join(s1, 'Arena.log'),
    [
      L('DraftManager.OnBegin - Got new draft deck with ID: 1'),
      L('DraftManager.OnChoicesAndContents - Draft Deck ID: 1, Hero Card = HERO_08'),
      L('DraftManager.OnChoicesAndContents - Draft deck contains card CS2_029'),
    ].join('\n'),
    'utf8',
  );
  // 会话 2：另一轮 + 快照 + 结束信号
  fs.writeFileSync(
    path.join(s2, 'Arena.log'),
    [
      L('DraftManager.OnBegin - Got new draft deck with ID: 2'),
      L('DraftManager.OnChoicesAndContents - Draft Deck ID: 2, Hero Card = HERO_08'),
      L('DraftManager.OnChoicesAndContents - Draft deck contains card EX1_116'),
      L('SetDraftMode - IN_REWARDS'),
    ].join('\n'),
    'utf8',
  );
  for (const sync of [true, false]) {
    const store = new ArenaStore(path.join(root, `arena-${sync ? 's' : 'a'}.json`), {
      persistDebounceMs: 0,
    });
    if (sync) repairArenaFromLogs(store, root);
    else await repairArenaFromLogsAsync(store, root);
    const two = store.list().find((r) => r.runKey === 'draft:2');
    assert.ok(two, '第二轮必须建立');
    assert.equal(
      two.done,
      true,
      '本会话的 IN_REWARDS 必须结束 draft:2，而不是被 draft:1 的队列截胡',
    );
    assert.equal(store.current(), undefined);
    store.dispose();
  }
});

test('重放在卡库就绪前跑：传说团队预览由 setRarityOf 补折叠，结果与卡库就绪时一致（A-22）', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-repair-rarity-'));
  const dir = path.join(root, 'Hearthstone_2026_08_30_10_00_00');
  fs.mkdirSync(dir);
  // 开局传说随从团队三选一：预览两队也会打出 Client chooses，最后确认第三张
  fs.writeFileSync(
    path.join(dir, 'Arena.log'),
    [
      L('DraftManager.OnBegin - Got new draft deck with ID: 9'),
      L('Client chooses: 传说甲 (LEG_A)'),
      L('Client chooses: 传说乙 (LEG_B)'),
      L('Client chooses: 传说丙 (LEG_C)'),
      L('Client chooses: 火球术 (CS2_029)'),
    ].join('\n'),
    'utf8',
  );
  const rarity: Record<string, string> = {
    LEG_A: 'LEGENDARY',
    LEG_B: 'LEGENDARY',
    LEG_C: 'LEGENDARY',
    CS2_029: 'COMMON',
  };

  // 卡库就绪后才重放（理想顺序）：实时缓冲分支生效，只留最后确认的那张
  const hot = new ArenaStore(path.join(root, 'hot.json'), {
    persistDebounceMs: 0,
    rarityOf: (id) => rarity[id],
  });
  repairArenaFromLogs(hot, root);
  const hotPicks = hot.list()[0]!.picks.map((p) => p.cardId);
  assert.deepEqual(hotPicks, ['LEG_C', 'CS2_029']);
  hot.dispose();

  // 卡库未就绪时重放（实际启动顺序）：落盘时三张都在，setRarityOf 后必须收敛到同一结果
  const cold: Record<string, string> = {};
  const store = new ArenaStore(path.join(root, 'cold.json'), {
    persistDebounceMs: 0,
    rarityOf: (id) => cold[id],
  });
  repairArenaFromLogs(store, root);
  assert.deepEqual(
    store.list()[0]!.picks.map((p) => p.cardId),
    ['LEG_A', 'LEG_B', 'LEG_C', 'CS2_029'],
    '卡库未就绪时无法识别传说，先原样落下',
  );
  assert.equal(store.clampAllPicks(), false, '卡库仍未就绪：不得凭空裁剪');
  assert.equal(
    store.setRarityOf((id) => rarity[id]),
    true,
  );
  assert.deepEqual(
    store.list()[0]!.picks.map((p) => p.cardId),
    hotPicks,
    'A-22：结果与就绪顺序无关',
  );
  // 幂等：再次 setRarityOf 不再改动
  assert.equal(
    store.setRarityOf((id) => rarity[id]),
    false,
  );
  store.dispose();

  // 非重放路径（实时 addPick）不受 assumeBrowse 影响：真·连续两张不同传说不被折叠
  const live = new ArenaStore(path.join(root, 'live.json'), { persistDebounceMs: 0 });
  live.beginRun('draft:live', 100);
  live.addPick('LEG_A', 'a');
  live.addPick('LEG_B', 'b');
  live.addPick('CS2_029', 'f');
  assert.equal(
    live.setRarityOf((id) => rarity[id]),
    false,
  );
  assert.deepEqual(
    live.list()[0]!.picks.map((p) => p.cardId),
    ['LEG_A', 'LEG_B', 'CS2_029'],
  );
  live.dispose();
});
