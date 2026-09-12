import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  ArenaStore,
  MAX_ARENA_RUNS,
  arenaHeroDisplayName,
  arenaMatchesOf,
  arenaModeFromGameType,
  arenaModeKnown,
  arenaPickDisplayName,
  arenaPickMaxCopies,
  arenaRunHeroClass,
  arenaRunListExtras,
  arenaRunNextStartTs,
  arenaPreClearBackupFile,
  arenaRunPickRows,
  mergeArenaSnapshotCounts,
  arenaRunRecordFromMatches,
  arenaRunRefCards,
  arenaRunsNewestFirst,
  arenaRunWindowRecord,
  groupArenaMatchesByRun,
  arenaStatsModeField,
  clampArenaPicksByCopyLimits,
  collapseArenaLegendaryBrowsePrefix,
  deckstringCoversDeck,
  isArenaMatchGameType,
  sortArenaRunsChronologically,
} from '../arenaStore';
import {
  ArenaLogParser,
  ArenaEvent,
  ARENA_CONTAINS_SETTLE_MS,
  arenaDraftModeEndsRun,
  arenaOfferUiDrafting,
  arenaEventIs,
  arenaShouldFlushContainsOnEvent,
  parseHearthstoneSessionDirStartMs,
} from '../hs/arenaLog';

const L = (s: string) => `D 12:34:56.0000000 ${s}`;

/** 事件时间戳为墙钟/锚点派生（非确定值）：结构断言前剥离，另行单独断言 ts */
const stripTs = (events: ArenaEvent[]): Omit<ArenaEvent, 'ts'>[] =>
  events.map(({ ts: _ts, ...rest }) => rest);

test('ArenaLogParser: begin / hero / pick(中文名) / contains', () => {
  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);

  parser.handleLine(L('DraftManager.OnBegin()'));
  parser.handleLine(L('DraftManager.OnHeroChosen(): hero=whatever Hero Card = HERO_08'));
  parser.handleLine(L('Client chooses: 火球术 (CS2_029)'));
  parser.handleLine(L('Client chooses: Jaina Proudmoore (HERO_08)'));
  parser.handleLine(L('some unrelated noise'));
  parser.handleLine(L('DraftManager.OnChoicesAndContents()'));
  parser.handleLine(L('Draft deck contains card EX1_116'));
  parser.handleLine(L('Draft deck contains card CS2_029'));

  assert.deepEqual(stripTs(events), [
    { type: 'begin' },
    { type: 'hero', heroCardId: 'HERO_08' },
    { type: 'pick', cardId: 'CS2_029', name: '火球术' },
    { type: 'hero', heroCardId: 'HERO_08' },
    { type: 'containsBegin' },
    { type: 'contains', cardId: 'EX1_116' },
    { type: 'contains', cardId: 'CS2_029' },
  ]);
  // 实时行（非 catchup）锚到当前墙钟：ts 为当天 12:34:56（P1-5）
  const expected = new Date();
  expected.setHours(12, 34, 56, 0);
  for (const ev of events) {
    assert.ok(typeof ev.ts === 'number', '带时间前缀的行必须产出事件时间戳');
    assert.ok(
      Math.abs(ev.ts! - expected.getTime()) <= 24 * 60 * 60 * 1000,
      '实时口径：锚到当天（跨午夜最多回卷一天）',
    );
  }

  parser.reset();
  events.length = 0;
  // reset 后 contains 在未进入重放模式前应忽略
  parser.handleLine(L('Draft deck contains card EX1_001'));
  assert.equal(events.length, 0);
});

test('ArenaStore: 兼容旧版裸数组存档格式', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-legacy-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(
    file,
    JSON.stringify([{ id: 'r1', heroCardId: 'HERO_08', picks: [], deck: [], done: true }]),
  );
  const store = new ArenaStore(file);
  assert.equal(store.list().length, 1);
  assert.equal(store.list()[0].id, 'r1');
  store.dispose();
});

test('ArenaStore: 历史对局时间早于进行中轮次时不得覆写模式', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-mode-time-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  const run = store.beginRun('active');
  assert.equal(store.setCurrentMode('normal', run.startTs), true);
  assert.equal(store.setCurrentMode('underground', run.startTs - 1), false);
  assert.equal(store.current()?.mode, 'normal');
  assert.equal(store.setCurrentMode('underground', run.startTs + 1), true);
  assert.equal(store.current()?.mode, 'underground');
  store.dispose();
});

test('ArenaStore: 显式模式选择按 run id 定位且可纠正首次草稿', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-mode-choice-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  const first = store.beginRun('first');
  store.markDone();
  const current = store.beginRun('current');
  assert.equal(store.setRunMode(first.id, 'underground'), 'ok');
  assert.equal(store.setRunMode(current.id, 'normal'), 'ok');
  assert.equal(store.list().find((run) => run.id === first.id)?.mode, 'underground');
  assert.equal(store.current()?.mode, 'normal');
  // R-21：三态可区分——「轮次不存在」与「值没变」不再同归一个 false
  assert.equal(store.setRunMode('missing', 'normal'), 'notfound');
  assert.equal(store.setRunMode(current.id, 'normal'), 'unchanged');
  assert.equal(store.current()?.mode, 'normal', 'unchanged 不改写也不清空已有模式');
  store.dispose();
});

test('ArenaStore: 合法存档瞬时 EIO 重试后加载且不生成 corrupt 备份', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-read-eio-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(file, JSON.stringify({ runs: [{ id: 'kept', startTs: 1, picks: [] }] }));
  const mutableFs = require('node:fs') as { readFileSync: typeof fs.readFileSync };
  const original = mutableFs.readFileSync;
  let failed = false;
  mutableFs.readFileSync = ((target: fs.PathOrFileDescriptor, ...args: unknown[]) => {
    if (!failed && String(target) === file) {
      failed = true;
      const error = new Error('transient EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (original as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  let store: ArenaStore | undefined;
  try {
    store = new ArenaStore(file);
    assert.equal(store.list()[0]?.id, 'kept');
  } finally {
    mutableFs.readFileSync = original;
    store?.dispose();
  }
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    false,
  );
});

test('ArenaStore: 持续 EIO 后进入只读保护，不以新空状态覆盖合法存档', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-read-eio-persistent-'));
  const file = path.join(dir, 'arena.json');
  const originalText = JSON.stringify({ runs: [{ id: 'kept', startTs: 1, picks: [] }] });
  fs.writeFileSync(file, originalText);
  const mutableFs = require('node:fs') as { readFileSync: typeof fs.readFileSync };
  const original = mutableFs.readFileSync;
  mutableFs.readFileSync = ((target: fs.PathOrFileDescriptor, ...args: unknown[]) => {
    if (String(target) === file) {
      const error = new Error('persistent EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (original as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  let store: ArenaStore;
  try {
    store = new ArenaStore(file, { persistDebounceMs: 0 });
  } finally {
    mutableFs.readFileSync = original;
  }
  store!.beginRun('new');
  assert.equal(store!.flush(), false);
  store!.dispose();
  assert.equal(fs.readFileSync(file, 'utf8'), originalText);
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    false,
  );
});

test('ArenaStore: 损坏档案回退空并备份 .corrupt-*', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-corrupt-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(file, '{"runs": [{"id"');
  const store = new ArenaStore(file);
  assert.deepEqual(store.list(), []);
  const backups = fs.readdirSync(dir).filter((n) => n.startsWith('arena.json.corrupt-'));
  assert.equal(backups.length, 1);
  store.dispose();
});

test('ArenaStore: runs 中 null/异型条目隔离，合法轮次仍可继续使用', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-items-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      runs: [
        null,
        { id: 'bad', startTs: 'x', picks: [] },
        { id: 'ok', startTs: 1, picks: [{ cardId: 'A', name: 'Card' }] },
      ],
    }),
  );
  const store = new ArenaStore(file);
  assert.equal(store.list().length, 1);
  assert.equal(store.current()?.id, 'ok');
  store.markDone();
  assert.equal(store.list()[0].done, true);
  assert.ok(fs.readdirSync(dir).some((name) => name.includes('.corrupt-')));
  store.dispose();
});

test('ArenaStore: 部分损坏净化写失败时保留原文件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-repair-fail-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(file, JSON.stringify({ runs: [{ id: 'ok', startTs: 1, picks: [] }, null] }));
  const mutableFs = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const originalRename = mutableFs.renameSync;
  mutableFs.renameSync = ((oldPath: fs.PathLike, newPath: fs.PathLike) => {
    if (String(newPath) === file) {
      const error = new Error('denied') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return originalRename(oldPath, newPath);
  }) as typeof fs.renameSync;
  try {
    const store = new ArenaStore(file);
    assert.equal(store.list().length, 1);
    store.dispose();
  } finally {
    mutableFs.renameSync = originalRename;
  }
  const original = JSON.parse(fs.readFileSync(file, 'utf8')) as { runs: unknown[] };
  assert.equal(original.runs.length, 2, '原始含坏条目的文件不得在净化失败时消失');
  assert.ok(fs.readdirSync(dir).some((name) => name.includes('.corrupt-')));
});

test('ArenaStore: 部分损坏但备份复制失败时绝不覆盖原件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-backup-fail-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(file, JSON.stringify({ runs: [{ id: 'ok', startTs: 1, picks: [] }, null] }));
  const mutableFs = fsDefault as unknown as { copyFileSync: typeof fs.copyFileSync };
  const originalCopy = mutableFs.copyFileSync;
  mutableFs.copyFileSync = (() => {
    throw new Error('backup denied');
  }) as typeof fs.copyFileSync;
  try {
    const store = new ArenaStore(file);
    assert.equal(store.list().length, 1);
    store.dispose();
  } finally {
    mutableFs.copyFileSync = originalCopy;
  }
  const original = JSON.parse(fs.readFileSync(file, 'utf8')) as { runs: unknown[] };
  assert.equal(original.runs.length, 2);
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    false,
  );
});

test('ArenaLogParser: 回显去重 / 英雄技能过滤 / 快照行携带英雄 / 重抽 / 模式（真实日志场景）', () => {
  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);

  parser.handleLine(L('DraftManager.OnBegin - Got new draft deck with ID: 123'));
  parser.handleLine(L('SetDraftMode - DRAFTING'));
  // 英雄技能选择（bp 结尾）忽略；英雄选择回显两次只算一次
  parser.handleLine(L('Client chooses: 变形 (HERO_06bp)'));
  parser.handleLine(L('Client chooses: 玛法里奥·怒风 (HERO_06)'));
  parser.handleLine(L('Client chooses: 玛法里奥·怒风 (HERO_06)'));
  // 普通选牌回显只算一次；隔了其他行之后的相同选择是合法的第二张
  parser.handleLine(L('Client chooses: 荒野新星 (WW_818)'));
  parser.handleLine(L('Client chooses: 荒野新星 (WW_818)'));
  parser.handleLine(L('SetDraftMode - ACTIVE_DRAFT_DECK'));
  parser.handleLine(L('Client chooses: 荒野新星 (WW_818)'));
  // 恢复中的轮抽：快照行自带英雄；contains 行带同一前缀（真实日志形态）
  parser.handleLine(
    L('DraftManager.OnChoicesAndContents - Draft Deck ID: 999, Hero Card = HERO_09'),
  );
  parser.handleLine(L('DraftManager.OnChoicesAndContents - Draft deck contains card AAA_1'));
  // 重抽后新快照
  parser.handleLine(L('DraftManager.OnRedraftBegin - Got new redraft deck with ID: 1000'));
  parser.handleLine(
    L('DraftManager.OnChoicesAndContents - Draft Deck ID: 999, Hero Card = HERO_09'),
  );
  parser.handleLine(L('DraftManager.OnChoicesAndContents - Draft deck contains card BBB_2'));
  parser.handleLine(L('SetDraftMode - IN_REWARDS'));
  parser.handleLine(L('SetDraftMode - NO_ACTIVE_DRAFT'));

  assert.deepEqual(stripTs(events), [
    { type: 'begin', runKey: 'draft:123' },
    { type: 'mode', mode: 'DRAFTING' },
    { type: 'hero', heroCardId: 'HERO_06' },
    { type: 'pick', cardId: 'WW_818', name: '荒野新星' },
    { type: 'mode', mode: 'ACTIVE_DRAFT_DECK' },
    { type: 'pick', cardId: 'WW_818', name: '荒野新星' },
    { type: 'containsBegin', runKey: 'draft:999', relatedRunKey: 'draft:123' },
    { type: 'hero', heroCardId: 'HERO_09', snapshot: true },
    { type: 'contains', cardId: 'AAA_1' },
    { type: 'redraftBegin' },
    { type: 'containsBegin', runKey: 'draft:999' },
    { type: 'hero', heroCardId: 'HERO_09', snapshot: true },
    { type: 'contains', cardId: 'BBB_2' },
    { type: 'mode', mode: 'IN_REWARDS' },
    { type: 'mode', mode: 'NO_ACTIVE_DRAFT' },
  ]);
});

test('ArenaLogParser: 连续两轮选同一张卡（无间隔行）不被回显去重误吞', () => {
  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);

  // 真实回显：同一选择毫秒级连打两行；几秒后下一轮又选了同一张普通卡（中间无其他行）
  parser.handleLine(LT('12:34:56.0000000', 'Client chooses: 火球术 (CS2_029)'));
  parser.handleLine(LT('12:34:56.0031234', 'Client chooses: 火球术 (CS2_029)')); // 回显
  parser.handleLine(LT('12:35:01.5000000', 'Client chooses: 火球术 (CS2_029)')); // 第二轮合法 pick
  parser.handleLine(LT('12:35:01.5020000', 'Client chooses: 火球术 (CS2_029)')); // 第二轮回显
  parser.handleLine(L('Client chooses: 变形 (HERO_03bp2)')); // 英雄技能过滤

  const picks = events.filter((e) => e.type === 'pick');
  assert.equal(picks.length, 2);
  assert.ok(picks.every((e) => e.type === 'pick' && e.cardId === 'CS2_029'));
  assert.ok(!events.some((e) => e.type === 'hero'));
});

test('L-09 ArenaLogParser: 回显不成对时连续两次选同一张牌的第二次不被吞（按行内时间判回显）', () => {
  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.handleLine(LT('12:34:56.0000000', 'Client chooses: 火球术 (CS2_029)')); // 只打了一行，无回显
  parser.handleLine(LT('12:35:03.0000000', 'Client chooses: 火球术 (CS2_029)')); // 7 秒后的新一轮
  parser.handleLine(LT('12:35:03.0040000', 'Client chooses: 火球术 (CS2_029)')); // 这次有回显
  parser.handleLine(LT('12:35:03.9000000', 'Client chooses: 火球术 (CS2_029)')); // 两条回显也吞
  assert.equal(events.filter((e) => e.type === 'pick').length, 2);
  // 跨午夜的回显（23:59:59.9 → 00:00:00.1）仍算回显
  parser.handleLine(LT('23:59:59.9000000', 'Client chooses: 奥术智慧 (CS2_023)'));
  parser.handleLine(LT('00:00:00.1000000', 'Client chooses: 奥术智慧 (CS2_023)'));
  assert.equal(events.filter((e) => e.type === 'pick').length, 3);
  // 无时间前缀的行退回"相邻同 key 吞一次"
  const bare = new ArenaLogParser();
  const bareEvents: ArenaEvent[] = [];
  bare.onEvent = (ev) => bareEvents.push(ev);
  bare.handleLine('Client chooses: 火球术 (CS2_029)');
  bare.handleLine('Client chooses: 火球术 (CS2_029)');
  bare.handleLine('Client chooses: 火球术 (CS2_029)');
  assert.equal(bareEvents.filter((e) => e.type === 'pick').length, 2);
});

test('L-13 ArenaLogParser: 带 BOM 的首行仍解析', () => {
  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.handleLine('\uFEFF' + L('DraftManager.OnBegin - Got new draft deck with ID: 123'));
  assert.deepEqual(stripTs(events), [{ type: 'begin', runKey: 'draft:123' }]);
});

test('ArenaStore: 重抽快照整体替换 + markDone 结束当前轮', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena2-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun();
  store.beginContains();
  store.addContains('OLD_1');
  store.addContains('OLD_2');
  store.finishContains();
  assert.equal(store.current()!.deck?.length, 2);

  // 重抽后的新快照整体替换旧牌集（必须先 beginRedraft，普通 contains 只合并不删牌）
  store.beginRedraft();
  store.beginContains();
  store.addContains('REDRAFTED');
  store.finishContains();
  assert.deepEqual(store.current()!.deck, [{ cardId: 'REDRAFTED', count: 1 }]);

  // IN_REWARDS → 当前轮结束
  store.markDone();
  assert.equal(store.current(), undefined);
  store.dispose();
});

test('ArenaStore: CRUD、contains 快照与重载', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-'));
  const file = path.join(dir, 'arena.json');
  const store = new ArenaStore(file);

  assert.equal(store.list().length, 0);

  const run1 = store.beginRun();
  assert.ok(run1.id);
  store.setHero('HERO_08');
  store.addPick('CS2_029', '火球术');
  store.addPick('EX1_116', 'Leeroy');
  assert.equal(store.current()?.heroCardId, 'HERO_08');
  assert.equal(store.current()?.picks.length, 2);

  // OnChoicesAndContents 快照：整体替换为权威牌集（正常恢复重放包含全部已选牌）
  store.beginContains();
  store.addContains('CS2_029');
  store.addContains('CS2_029');
  store.addContains('EX1_116');
  store.addContains('NEW_CARD');
  store.finishContains();
  const deck = store.current()!.deck;
  assert.ok(deck);
  assert.equal(deck!.find((c) => c.cardId === 'CS2_029')?.count, 2);
  assert.equal(deck!.find((c) => c.cardId === 'NEW_CARD')?.count, 1);
  assert.equal(store.current()!.picks.length, 4);

  // 新 begin 应把旧 run 标 done
  const run2 = store.beginRun();
  assert.notEqual(run2.id, run1.id);
  assert.equal(store.list().find((r) => r.id === run1.id)?.done, true);
  assert.equal(store.current()?.id, run2.id);

  // 落盘重载
  store.flush();
  assert.ok(fs.existsSync(file));
  const reloaded = new ArenaStore(file);
  assert.equal(reloaded.list().length, 2);
  assert.equal(reloaded.list()[0].id, run1.id);
  assert.equal(reloaded.list()[0].picks.length, 4);
  assert.equal(reloaded.list()[0].deck?.length, 3);
  assert.equal(reloaded.current()?.id, run2.id);
  store.dispose();
  reloaded.dispose();
});

test('ArenaStore: 重抽快照按权威牌集裁剪 picks（被移除的牌不留在选牌历史）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-redraft-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun();
  store.addPick('KEEP_1', '保留一');
  store.addPick('GONE_1', '被重抽走');
  store.addPick('KEEP_1', '保留一'); // 同名两张
  // 恢复重放：快照包含全部已选牌 → picks 原样保留
  store.beginContains();
  store.addContains('KEEP_1');
  store.addContains('KEEP_1');
  store.addContains('GONE_1');
  store.finishContains();
  assert.equal(store.current()!.picks.length, 3);
  // 重抽：GONE_1 被移除，快照只剩 KEEP_1 x2 + 新补的牌
  store.beginRedraft();
  store.beginContains();
  store.addContains('KEEP_1');
  store.addContains('KEEP_1');
  store.addContains('NEW_A');
  store.finishContains();
  assert.deepEqual(
    store.current()!.picks.map((p) => p.cardId),
    ['KEEP_1', 'KEEP_1', 'NEW_A'],
  );
  assert.deepEqual(
    store
      .current()!
      .deck!.map((c) => c.cardId)
      .sort(),
    ['KEEP_1', 'NEW_A'].sort(),
  );
  store.dispose();
});

test('ArenaStore: persist 防抖，flush 立即落盘', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-deb-'));
  const file = path.join(dir, 'arena.json');
  const store = new ArenaStore(file, { persistDebounceMs: 60_000 });
  store.beginRun();
  store.addPick('CS2_029', '火球术');
  const premature = new ArenaStore(file);
  assert.equal(premature.list().length, 0);
  store.flush();
  const reloaded = new ArenaStore(file);
  assert.equal(reloaded.list().length, 1);
  assert.equal(reloaded.list()[0].picks.length, 1);
  store.dispose();
  premature.dispose();
  reloaded.dispose();
});

test('ArenaStore: beginRedraft 显式置位当前 run，快照替换牌集时清除', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-redraft-flag-'));
  const file = path.join(dir, 'arena.json');
  const store = new ArenaStore(file);
  store.beginRun();
  store.addPick('OLD_1', '旧卡');
  assert.equal(store.current()!.redrafting, undefined);

  // OnRedraftBegin → 当前 run 置位（幂等：重复调用不变）
  store.beginRedraft();
  store.beginRedraft();
  assert.equal(store.current()!.redrafting, true);

  // 重抽期间落盘重载：标记持久化（进行中状态不因重启丢失）
  store.flush();
  const midway = new ArenaStore(file);
  assert.equal(midway.current()!.redrafting, true);

  // 重抽后的 OnChoicesAndContents 权威快照整体替换牌集 → 标记清除
  store.beginContains();
  store.addContains('NEW_1');
  store.finishContains();
  const run = store.current()!;
  assert.equal(run.redrafting, undefined);
  assert.ok(!('redrafting' in run), '清除时删除键，避免残留 false 落盘');
  assert.deepEqual(run.deck, [{ cardId: 'NEW_1', count: 1 }]);

  // 无未完成 run 时 beginRedraft 自动开新 run（与 setHero/addPick 兜底语义一致）
  store.markDone();
  store.beginRedraft();
  assert.equal(store.current()!.redrafting, true);
  store.dispose();
  midway.dispose();
});

test('ArenaStore: list/current 穿插读取不会隐式切分 contains 批次', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-read-pure-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun();
  store.beginContains();
  store.addContains('OLD');
  store.finishContains();

  store.beginContains();
  store.addContains('NEW_A');
  assert.deepEqual(store.list()[0].deck, [{ cardId: 'OLD', count: 1 }]);
  assert.deepEqual(store.current()!.deck, [{ cardId: 'OLD', count: 1 }]);
  store.addContains('NEW_B');
  assert.deepEqual(store.list()[0].deck, [{ cardId: 'OLD', count: 1 }]);

  store.finishContains();
  assert.deepEqual(store.current()!.deck, [
    { cardId: 'OLD', count: 1 },
    { cardId: 'NEW_A', count: 1 },
    { cardId: 'NEW_B', count: 1 },
  ]);
  store.dispose();
});

test('ArenaStore.flush: 写失败返回 false 且恢复后可重试', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-flush-fail-'));
  const file = path.join(dir, 'arena.json');
  const store = new ArenaStore(file, { persistDebounceMs: 60_000 });
  store.beginRun();
  const mutableFs = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const originalRename = mutableFs.renameSync;
  mutableFs.renameSync = ((from, to) => {
    if (String(to) === file) throw new Error('flush denied');
    return originalRename(from, to);
  }) as typeof fs.renameSync;
  try {
    assert.equal(store.flush(), false);
  } finally {
    mutableFs.renameSync = originalRename;
  }
  assert.equal(store.flush(), true);
  assert.equal(fs.existsSync(file), true);
  store.dispose();
});

test('ArenaStore: 空重抽快照清空旧 deck/picks 并解除 redrafting', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-empty-redraft-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun();
  store.addPick('OLD', '旧牌');
  store.beginContains();
  store.addContains('OLD');
  store.finishContains();
  store.beginRedraft();

  store.beginContains();
  store.finishContains();

  assert.deepEqual(store.current()!.deck, []);
  assert.deepEqual(store.current()!.picks, []);
  assert.equal(store.current()!.redrafting, undefined);
  store.dispose();
});

test('ArenaStore: beginContains 显式提交上一批并保持下一批独立', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-batches-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun();
  store.beginContains();
  store.addContains('BATCH_A');

  store.beginContains();
  assert.deepEqual(store.current()!.deck, [{ cardId: 'BATCH_A', count: 1 }]);
  store.addContains('BATCH_B');
  store.finishContains();
  assert.deepEqual(store.current()!.deck, [
    { cardId: 'BATCH_A', count: 1 },
    { cardId: 'BATCH_B', count: 1 },
  ]);
  store.dispose();
});

test('ArenaStore: flush、dispose 与 exit 钩子都会提交 staging', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-exit-flush-'));
  const readDeck = (file: string) =>
    (JSON.parse(fs.readFileSync(file, 'utf8')) as { runs: { deck?: unknown }[] }).runs[0].deck;

  const flushFile = path.join(dir, 'flush.json');
  const flushStore = new ArenaStore(flushFile, { persistDebounceMs: 60_000 });
  flushStore.beginRun();
  flushStore.beginContains();
  flushStore.addContains('FLUSHED');
  flushStore.flush();
  assert.deepEqual(readDeck(flushFile), [{ cardId: 'FLUSHED', count: 1 }]);
  flushStore.dispose();

  const disposeFile = path.join(dir, 'dispose.json');
  const disposeStore = new ArenaStore(disposeFile, { persistDebounceMs: 60_000 });
  disposeStore.beginRun();
  disposeStore.beginContains();
  disposeStore.addContains('DISPOSED');
  disposeStore.dispose();
  assert.deepEqual(readDeck(disposeFile), [{ cardId: 'DISPOSED', count: 1 }]);

  const before = new Set(process.listeners('exit'));
  const exitFile = path.join(dir, 'exit.json');
  const exitStore = new ArenaStore(exitFile, { persistDebounceMs: 60_000 });
  exitStore.beginRun();
  exitStore.beginContains();
  exitStore.addContains('EXITED');
  const exitHook = process.listeners('exit').find((listener) => !before.has(listener));
  assert.ok(exitHook);
  (exitHook as () => void)();
  assert.deepEqual(readDeck(exitFile), [{ cardId: 'EXITED', count: 1 }]);
  exitStore.dispose();
});

test('Arena parser/store: Draft Deck ID 跨重载 upsert，同一 catchup 不重复建轮次', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-idempotent-'));
  const file = path.join(dir, 'arena.json');
  const replay = (store: ArenaStore, includeBegin = true, catchup = false) => {
    const parser = new ArenaLogParser();
    parser.onEvent = (ev) => {
      // 与 main.ts 同口径：catchup begin 重置 picks，避免整文件重放叠加
      if (ev.type === 'begin') store.beginRun(ev.runKey, undefined, { resetPicks: catchup });
      else if (ev.type === 'hero') store.setHero(ev.heroCardId, ev.snapshot);
      else if (ev.type === 'pick') store.addPick(ev.cardId, ev.name);
      else if (ev.type === 'containsBegin') store.beginContains(ev.runKey, ev.relatedRunKey);
      else if (ev.type === 'contains') store.addContains(ev.cardId);
      else if (ev.type === 'mode' && arenaDraftModeEndsRun(ev.mode)) {
        store.markDone();
      }
    };
    if (includeBegin) {
      parser.handleLine(L('DraftManager.OnBegin - Got new draft deck with ID: 4242'), catchup);
    }
    parser.handleLine(L('Client chooses: 火球术 (CS2_029)'), catchup);
    parser.handleLine(
      L('DraftManager.OnChoicesAndContents - Draft Deck ID: 4242, Hero Card = HERO_08'),
      catchup,
    );
    parser.handleLine(
      L('DraftManager.OnChoicesAndContents - Draft deck contains card CS2_029'),
      catchup,
    );
    parser.handleLine(L('SetDraftMode - IN_REWARDS'), catchup);
  };

  const first = new ArenaStore(file, { persistDebounceMs: 60_000 });
  replay(first);
  first.flush();
  const originalId = first.list()[0].id;
  first.dispose();

  const reloaded = new ArenaStore(file, { persistDebounceMs: 60_000 });
  replay(reloaded, true, true);
  replay(reloaded, false, true); // 仅快照恢复：hero 事件先到，也不得留下瞬时匿名重复 run
  assert.equal(reloaded.list().length, 1);
  assert.equal(reloaded.list()[0].id, originalId);
  assert.equal(reloaded.list()[0].runKey, 'draft:4242');
  assert.equal(reloaded.list()[0].picks.length, 1);
  assert.equal(reloaded.list()[0].done, true);
  reloaded.dispose();
});

test('clampArenaPicksByCopyLimits：传说≤1、其它≤2，保留先出现的', () => {
  assert.equal(arenaPickMaxCopies('LEGENDARY'), 1);
  assert.equal(arenaPickMaxCopies('COMMON'), 2);
  assert.equal(arenaPickMaxCopies(undefined), 2);
  const rarity: Record<string, string> = {
    CAP_106: 'LEGENDARY',
    CATA_591: 'LEGENDARY',
    CAP_105: 'COMMON',
  };
  const clamped = clampArenaPicksByCopyLimits(
    [
      { cardId: 'CAP_106' },
      { cardId: 'CATA_591' },
      { cardId: 'CAP_106' },
      { cardId: 'CATA_591' },
      { cardId: 'CAP_106' },
      { cardId: 'CAP_105' },
      { cardId: 'CAP_105' },
      { cardId: 'CAP_105' },
    ],
    (id) => rarity[id],
  );
  assert.deepEqual(
    clamped.map((p) => p.cardId),
    ['CAP_106', 'CATA_591', 'CAP_105', 'CAP_105'],
  );
});

test('collapseArenaLegendaryBrowsePrefix：预览三队只保留最后确认的面卡', () => {
  const legendary = new Set(['CAP_106', 'CATA_591', 'TLC_102']);
  const collapsed = collapseArenaLegendaryBrowsePrefix(
    [
      { cardId: 'CAP_106' },
      { cardId: 'CATA_591' },
      { cardId: 'TLC_102' },
      { cardId: 'CAP_106' },
      { cardId: 'CATA_591' },
      { cardId: 'CAP_106' },
      { cardId: 'CAP_107' },
      { cardId: 'EDR_456' },
    ],
    (id) => legendary.has(id),
  );
  assert.deepEqual(
    collapsed.map((p) => p.cardId),
    ['CAP_106', 'CAP_107', 'EDR_456'],
  );
});

test('ArenaStore: 传说团队预览缓冲，未选中的两队不入组', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-pkg-browse-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), {
    persistDebounceMs: 0,
    rarityOf: (id) =>
      id === 'CAP_106' || id === 'CATA_591' || id === 'TLC_102' ? 'LEGENDARY' : 'COMMON',
  });
  store.beginRun('draft:pkg');
  store.setPackageMembersOf((face) => (face === 'CAP_106' ? ['CAP_107', 'CAP_105'] : undefined));
  // 预览三队（与真实 Arena.log 同序）
  store.addPick('CAP_106', '克罗雷船长');
  store.addPick('CATA_591', '指挥官迦顿');
  store.addPick('TLC_102', '托加');
  store.addPick('CAP_106', '克罗雷船长');
  store.addPick('CATA_591', '指挥官迦顿');
  store.addPick('CAP_106', '克罗雷船长');
  // 第一张非传说 → 结算为最后确认的克罗雷 + 礼包子卡
  store.addPick('CAP_107', '火炮长');
  store.addPick('EDR_456', '黑暗的龙骑士');
  const ids = store.current()!.picks.map((p) => p.cardId);
  assert.ok(!ids.includes('CATA_591'), '未选中的指挥官迦顿不得入组');
  assert.ok(!ids.includes('TLC_102'), '未选中的托加不得入组');
  assert.equal(ids.filter((id) => id === 'CAP_106').length, 1);
  assert.ok(ids.includes('CAP_107'));
  assert.ok(ids.includes('CAP_105'), '选中团队的子卡应入组');
  assert.ok(ids.includes('EDR_456'));
  store.dispose();
});

test('ArenaStore: catchup beginRun(resetPicks) 清空后重放，无快照也不叠传说', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-reset-picks-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:pkg');
  store.addPick('CAP_106', '克罗雷船长');
  store.addPick('CATA_591', '指挥官迦顿');
  store.addPick('CAP_106', '克罗雷船长');
  // 模拟无 OnChoicesAndContents 时多次 catchup：若不重置会叠成多份传说
  store.beginRun('draft:pkg', undefined, { resetPicks: true });
  assert.equal(store.current()!.picks.length, 0);
  store.addPick('CAP_106', '克罗雷船长');
  store.addPick('CATA_591', '指挥官迦顿');
  store.beginRun('draft:pkg', undefined, { resetPicks: true });
  store.addPick('CAP_106', '克罗雷船长');
  store.addPick('CATA_591', '指挥官迦顿');
  assert.equal(store.current()!.picks.length, 2);
  assert.equal(store.current()!.picks.filter((p) => p.cardId === 'CAP_106').length, 1);
  store.dispose();
});

test('Arena runKey 旧轮重放置尾后，统计窗口仍按 startTs 排序', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-window-order-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  a.startTs = 1000;
  store.markDone();
  const b = store.beginRun('draft:B');
  b.startTs = 2000;
  store.markDone();
  store.beginRun('draft:A');
  assert.deepEqual(
    store.list().map((run) => run.runKey),
    ['draft:B', 'draft:A'],
    '操作顺序允许把当前 run 置尾',
  );
  assert.deepEqual(
    sortArenaRunsChronologically(store.list()).map((run) => run.runKey),
    ['draft:A', 'draft:B'],
    'W/L 归因必须恢复真实时间序',
  );
  store.dispose();
});

test('ArenaStore: OnBegin 与快照头 ID 不同时保持同一当前轮次', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-key-alias-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun('draft:begin-id');
  store.beginContains('draft:snapshot-id', 'draft:begin-id');
  store.addContains('CARD');
  store.finishContains();
  assert.equal(store.list().length, 1);
  assert.equal(store.current()?.runKey, 'draft:begin-id');
  assert.deepEqual(store.current()?.runKeyAliases, ['draft:snapshot-id']);
  assert.deepEqual(store.current()?.deck, [{ cardId: 'CARD', count: 1 }]);
  store.dispose();
});

test('ArenaStore: 延迟旧快照只更新其 keyed run，不串改或结束当前新轮', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-delayed-snapshot-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  store.setHero('HERO_A');
  store.markDone();
  const b = store.beginRun('draft:B');
  store.setHero('HERO_B');

  store.beginContains('draft:A');
  store.setHero('HERO_A_NEW', true);
  store.addContains('CARD_A');
  store.finishContains();

  assert.equal(a.heroCardId, 'HERO_A_NEW');
  assert.deepEqual(a.deck, [{ cardId: 'CARD_A', count: 1 }]);
  assert.equal(b.heroCardId, 'HERO_B');
  assert.equal(b.done, undefined);
  assert.equal(store.current()?.id, b.id);
  store.dispose();
});

test('ArenaStore: 延迟旧快照后的 mode 结束绑定轮次而非当前新轮', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-delayed-mode-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  const b = store.beginRun('draft:B');
  store.beginContains('draft:A');
  store.addContains('CARD_A');
  store.markDone();
  assert.equal(a.done, true);
  assert.equal(b.done, undefined);
  assert.equal(store.current()?.id, b.id);
  store.dispose();
});

test('ArenaStore: 延迟旧快照已静默提交后 mode 仍结束绑定轮次', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-delayed-committed-mode-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  const b = store.beginRun('draft:B');
  store.beginContains('draft:A');
  store.addContains('CARD_A');
  store.finishContains();
  assert.equal(store.current()?.id, b.id);
  store.markDone();
  assert.equal(a.done, true);
  assert.equal(b.done, undefined);
  assert.equal(store.current()?.id, b.id);
  store.dispose();
});

test('ArenaStore: 连续静默 keyed 快照按队列消费 mode，并合并同轮双结束信号', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-mode-queue-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  const b = store.beginRun('draft:B');
  store.beginContains('draft:A');
  store.addContains('CARD_A');
  store.finishContains();
  store.beginContains('draft:B');
  store.addContains('CARD_B');
  store.finishContains();

  store.markDone('IN_REWARDS');
  assert.equal(a.done, true);
  assert.equal(b.done, undefined, '第一条延迟 mode 只能消费 A');
  assert.equal(store.current()?.id, b.id);

  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(b.done, undefined, '同轮紧邻的 NO_ACTIVE_DRAFT 不得再消费 B');

  store.markDone('IN_REWARDS');
  assert.equal(b.done, true, '第二条 mode 再消费 B');
  assert.equal(store.current(), undefined);
  store.dispose();
});

test('ArenaStore: 相邻两轮相同结束信号必须各消费一个 queued run', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-same-mode-queue-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  const b = store.beginRun('draft:B');
  for (const [key, card] of [
    ['draft:A', 'CARD_A'],
    ['draft:B', 'CARD_B'],
  ]) {
    store.beginContains(key);
    store.addContains(card);
    store.finishContains();
  }

  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(a.done, true);
  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(b.done, true, '相同 mode 也可能属于下一轮，不能全局去重');

  const c = store.beginRun('draft:C');
  store.beginContains('draft:C');
  store.addContains('CARD_C');
  store.finishContains();
  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(c.done, true);
  assert.equal(store.current(), undefined);
  store.dispose();
});

test('ArenaStore: 队列耗尽后的同轮重复 mode 不得回退结束无快照新 run', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-mode-fallback-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:A');
  store.beginContains('draft:A');
  store.addContains('CARD_A');
  store.finishContains();
  const b = store.beginRun('draft:B');

  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(b.done, undefined);
  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(b.done, undefined, 'A 的重复 mode 不得回退 current() 误结束 B');
  assert.equal(store.current()?.id, b.id);
  store.dispose();
});

test('ArenaStore: 无关联证据的新快照 key 新建轮次而非污染当前 alias', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-new-snapshot-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:A');
  store.beginContains('draft:B');
  store.addContains('CARD_B');
  store.finishContains();
  assert.equal(store.list().length, 2);
  assert.deepEqual(a.runKeyAliases, undefined);
  assert.equal(store.current()?.runKey, 'draft:B');
  store.dispose();
});

test('ArenaStore: 超过 MAX_ARENA_RUNS 时滚动丢弃最旧', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-cap-'));
  const file = path.join(dir, 'arena.json');
  // 长防抖（unref 定时器）：断言只看内存列表，免去 501 次同步落盘
  const store = new ArenaStore(file, { persistDebounceMs: 60_000 });
  let firstId = '';
  for (let i = 0; i < MAX_ARENA_RUNS + 1; i++) {
    const run = store.beginRun();
    if (i === 0) firstId = run.id;
  }
  assert.equal(store.list().length, MAX_ARENA_RUNS);
  assert.equal(
    store.list().some((r) => r.id === firstId),
    false,
  );
  store.dispose();
});

test('arenaRunWindowRecord：普通/地下不混记；混模式窗口按每局 gameType 分账（A-07）', () => {
  assert.equal(arenaModeFromGameType('GT_ARENA'), 'normal');
  assert.equal(arenaModeFromGameType('GT_UNDERGROUND_ARENA'), 'underground');
  assert.equal(arenaModeFromGameType('GT_RANKED'), undefined);
  assert.equal(arenaModeKnown('normal'), true);
  assert.equal(arenaModeKnown('underground'), true);
  assert.equal(arenaModeKnown(undefined), false);
  assert.equal(isArenaMatchGameType('GT_ARENA'), true);
  assert.equal(isArenaMatchGameType('GT_UNDERGROUND_ARENA'), true);
  assert.equal(isArenaMatchGameType('GT_RANKED'), false);
  assert.equal(isArenaMatchGameType(undefined), false);
  assert.deepEqual(
    arenaMatchesOf([
      { gameType: 'GT_ARENA', id: 1 },
      { gameType: 'GT_RANKED', id: 2 },
      { gameType: 'GT_UNDERGROUND_ARENA', id: 3 },
    ]).map((m) => m.id),
    [1, 3],
  );
  const ordered = [{ id: 'old' }, { id: 'new' }];
  assert.deepEqual(arenaRunsNewestFirst(ordered), [{ id: 'new' }, { id: 'old' }]);
  assert.deepEqual(ordered, [{ id: 'old' }, { id: 'new' }], 'A-23：不得原地 reverse');
  assert.equal(arenaRunNextStartTs(undefined), Number.POSITIVE_INFINITY);
  assert.equal(arenaRunNextStartTs({ startTs: 40 }), 40);
  const matches = [
    { ts: 10, gameType: 'GT_ARENA', result: 'WON' },
    { ts: 20, gameType: 'GT_ARENA', result: 'LOST' },
    { ts: 30, gameType: 'GT_UNDERGROUND_ARENA', result: 'WON' },
    { ts: 100, gameType: 'GT_ARENA', result: 'WON' },
  ];
  assert.deepEqual(arenaRunWindowRecord(10, 30, undefined, matches), {
    wins: 1,
    losses: 1,
    observedMode: 'normal',
    byMode: { normal: { wins: 1, losses: 1 }, underground: { wins: 0, losses: 0 } },
  });
  // 混模式窗口：每局归到各自模式；未标明 mode 时取局数多的一方，不再整体归零
  assert.deepEqual(arenaRunWindowRecord(10, 40, undefined, matches), {
    wins: 1,
    losses: 1,
    observedMode: 'normal',
    byMode: { normal: { wins: 1, losses: 1 }, underground: { wins: 1, losses: 0 } },
  });
  assert.deepEqual(arenaRunWindowRecord(10, 40, 'underground', matches), {
    wins: 1,
    losses: 0,
    observedMode: 'underground',
    byMode: { normal: { wins: 1, losses: 1 }, underground: { wins: 1, losses: 0 } },
  });
  // 局数打平：模式未知，W/L 取两模式合计
  const tied = arenaRunRecordFromMatches(undefined, [
    { gameType: 'GT_ARENA', result: 'WON' },
    { gameType: 'GT_UNDERGROUND_ARENA', result: 'LOST' },
  ]);
  assert.equal(tied.observedMode, undefined);
  assert.equal(tied.wins, 1);
  assert.equal(tied.losses, 1);
});

test('groupArenaMatchesByRun：双指针按时间窗分组，早于首轮的对局不归任何轮（A-05）', () => {
  const runs = [{ startTs: 100 }, { startTs: 200 }, { startTs: 300 }];
  const matches = [
    { ts: 250, id: 'c' },
    { ts: 50, id: 'early' },
    { ts: 100, id: 'a' },
    { ts: 199, id: 'b' },
    { ts: 300, id: 'd' },
    { ts: 9999, id: 'e' },
  ];
  const grouped = groupArenaMatchesByRun(runs, matches);
  assert.deepEqual(
    grouped.map((g) => g.map((m) => m.id)),
    [['a', 'b'], ['c'], ['d', 'e']],
  );
  assert.deepEqual(groupArenaMatchesByRun([], matches), []);
  assert.deepEqual(
    groupArenaMatchesByRun(runs, []).map((g) => g.length),
    [0, 0, 0],
  );
  // 与逐轮 arenaRunWindowRecord 同口径
  const rec = arenaRunRecordFromMatches(undefined, [
    { gameType: 'GT_ARENA', result: 'WON' },
    { gameType: 'GT_ARENA', result: 'LOST' },
  ]);
  assert.deepEqual(
    arenaRunWindowRecord(0, 10, undefined, [
      { ts: 1, gameType: 'GT_ARENA', result: 'WON' },
      { ts: 2, gameType: 'GT_ARENA', result: 'LOST' },
    ]),
    rec,
  );
});

test('ArenaStore.setCurrentMode：按对局时间定位轮次，冷启动重放回写历史轮（A-07）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-mode-ts-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const a = store.beginRun('draft:a', 100);
  const b = store.beginRun('draft:b', 200);
  assert.equal(a.done, true);
  // 历史对局落在已结束轮 a 的窗口：回写 a 而不是 current()
  assert.equal(store.setCurrentMode('underground', 150), true);
  assert.equal(a.mode, 'underground');
  assert.equal(b.mode, undefined);
  assert.equal(store.setCurrentMode('normal', 250), true);
  assert.equal(b.mode, 'normal');
  // 早于首轮：不落任何轮；重复同模式：无变化
  assert.equal(store.setCurrentMode('normal', 50), false);
  assert.equal(store.setCurrentMode('normal', 260), false);
  assert.equal(store.setCurrentMode('underground', Number.NaN), false);
  // 无 ts 仍写 current()
  assert.equal(store.setCurrentMode('underground'), true);
  assert.equal(b.mode, 'underground');
  store.dispose();
});

test('ArenaStore.applyAuthoritativeCardIds：默认不建轮；markDone 后同一 slots 不再落第二条幽灵轮（A-01）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-noghost-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const slots = [{ cardId: 'CS2_029', count: 2 }];
  // 无进行中轮次：侧车路径不建轮
  assert.equal(store.applyAuthoritativeSlots(slots), false);
  assert.equal(store.applyAuthoritativeCardIds([]), false);
  assert.equal(store.list().length, 0);
  // 日志快照路径显式兜底建轮
  assert.equal(store.applyAuthoritativeCardIds(['CS2_029'], { createRun: true, ts: 1000 }), true);
  assert.equal(store.list().length, 1);
  assert.equal(store.current()?.startTs, 1000);
  // A-01 端到端复现：markDone 后再来一帧相同 slots 不得落下第二条轮次，也不得截胡后续 addPick
  store.markDone();
  assert.equal(store.applyAuthoritativeSlots(slots), false);
  assert.equal(store.list().length, 1);
  store.addPick('EX1_116', 'Leeroy');
  assert.equal(store.list().length, 2);
  assert.deepEqual(
    store.current()?.picks.map((p) => p.cardId),
    ['EX1_116'],
  );
  store.dispose();
});

test('ArenaStore.clearCompletedRuns：先备份 arena.pre-clear-<ts>.json，备份失败即放弃（A-25）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-preclear-'));
  const file = path.join(dir, 'arena.json');
  assert.equal(arenaPreClearBackupFile(file, 42), path.join(dir, 'arena.pre-clear-42.json'));
  const store = new ArenaStore(file, { persistDebounceMs: 0 });
  store.beginRun('draft:1', 100);
  store.addPick('CS2_029', 'Fireball');
  store.beginRun('draft:2', 200);
  assert.equal(store.list().filter((r) => r.done).length, 1);
  assert.equal(store.clearCompletedRuns(), 1);
  assert.equal(store.lastClearError, undefined);
  assert.equal(store.list().length, 1);
  assert.equal(store.current()?.runKey, 'draft:2');
  const backups = fs.readdirSync(dir).filter((n) => /^arena\.pre-clear-\d+\.json$/.test(n));
  assert.equal(backups.length, 1, '删前必须落备份');
  const backup = JSON.parse(fs.readFileSync(path.join(dir, backups[0]!), 'utf8')) as {
    runs: { runKey?: string }[];
  };
  assert.deepEqual(
    backup.runs.map((r) => r.runKey),
    ['draft:1', 'draft:2'],
  );
  // 没有可删项时不写备份
  assert.equal(store.clearCompletedRuns(), 0);
  assert.equal(fs.readdirSync(dir).filter((n) => n.includes('pre-clear')).length, 1);
  // 备份写不进去：用目录占位目标路径（Windows ACL / chmod 不可依赖）
  store.beginRun('draft:3', 300);
  const failAt = 1_700_000_000_000;
  const blocked = new ArenaStore(path.join(dir, 'arena-fail.json'), {
    persistDebounceMs: 0,
    now: () => failAt,
  });
  blocked.beginRun('draft:ok', 100);
  blocked.beginRun('draft:live', 200);
  const conflict = arenaPreClearBackupFile(path.join(dir, 'arena-fail.json'), failAt);
  fs.mkdirSync(conflict);
  assert.equal(blocked.clearCompletedRuns(), 0);
  assert.ok(blocked.lastClearError, '备份失败必须透出');
  assert.equal(blocked.list().length, 2, '无备份不得删数据');
  blocked.dispose();
  store.dispose();
});

test('ArenaStore.endReplaySession：跨文件重放不让上一会话的快照队列吞掉本会话的结束信号（A-14）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-replay-reset-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  // 会话 1：有快照但没等到结束信号（游戏被关掉）
  store.beginRun('draft:1', 100);
  store.beginContains('draft:1', undefined, 101);
  store.addContains('CS2_029');
  store.finishContains();
  store.endReplaySession();
  // 会话 2：新轮、快照、结束信号——必须结束的是 draft:2
  store.beginRun('draft:2', 200);
  store.beginContains('draft:2', undefined, 201);
  store.addContains('EX1_116');
  store.finishContains();
  store.markDone('IN_REWARDS');
  const two = store.list().find((r) => r.runKey === 'draft:2');
  assert.equal(two?.done, true);
  assert.equal(store.current(), undefined);
  store.dispose();
});

test('arenaShouldFlushContainsOnEvent：静默窗内非 contains 事件才提交', () => {
  assert.equal(ARENA_CONTAINS_SETTLE_MS, 1500);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'contains' }, true), false);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'containsBegin' }, true), false);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'mode' }, true), false);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'hero', snapshot: true }, true), false);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'hero' }, true), true);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'pick' }, true), true);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'begin' }, true), true);
  assert.equal(arenaShouldFlushContainsOnEvent({ type: 'pick' }, false), false);
});

test('arenaDraftModeEndsRun：仅奖励/无草稿结束本轮', () => {
  assert.equal(arenaDraftModeEndsRun('IN_REWARDS'), true);
  assert.equal(arenaDraftModeEndsRun('NO_ACTIVE_DRAFT'), true);
  assert.equal(arenaDraftModeEndsRun('DRAFTING'), false);
  assert.equal(arenaDraftModeEndsRun(''), false);
  assert.equal(arenaOfferUiDrafting('DRAFTING'), true);
  assert.equal(arenaOfferUiDrafting('ACTIVE_DRAFT_DECK'), false);
  assert.equal(arenaOfferUiDrafting(undefined), true);
  assert.equal(arenaOfferUiDrafting(''), true);
  const begin = { type: 'begin' as const, runKey: 'draft:1' };
  const pick = { type: 'pick' as const, cardId: 'CS2_029', name: 'Fireball' };
  assert.equal(arenaEventIs(begin, 'begin'), true);
  assert.equal(arenaEventIs(begin, 'pick'), false);
  assert.equal(arenaEventIs(pick, 'pick'), true);
});

test('arenaHeroDisplayName：有库名用库名，否则回退 cardId', () => {
  const lookup = (id: string) => (id === 'HERO_08' ? { name: 'Jaina' } : undefined);
  assert.equal(arenaHeroDisplayName('HERO_08', lookup), 'Jaina');
  assert.equal(arenaHeroDisplayName('HERO_99', lookup), 'HERO_99');
  assert.equal(arenaHeroDisplayName(undefined, lookup), undefined);
  assert.equal(arenaHeroDisplayName('', lookup), undefined);
});

test('arenaRunPickRows：有权威 deck 以 deck 为准；名称从 picks 回填', () => {
  const rowOf = (cardId: string, nameHint: string) => `${cardId}:${nameHint}`;
  assert.deepEqual(
    arenaRunPickRows({
      picks: [
        { cardId: 'CS2_029', name: '火球术' },
        { cardId: 'EX1_116', name: '火车王' },
      ],
      deck: [
        { cardId: 'CS2_029', count: 2 },
        { cardId: 'EX1_116', count: 1 },
      ],
      rowOf,
    }),
    ['CS2_029:火球术', 'CS2_029:火球术', 'EX1_116:火车王'],
  );
  assert.deepEqual(
    arenaRunPickRows({
      picks: [{ cardId: 'NOPE', name: 'x' }],
      deck: [
        { cardId: 'CS2_029', count: 2 },
        { cardId: 'EX1_116', count: 0 },
      ],
      rowOf,
    }),
    ['CS2_029:', 'CS2_029:'],
  );
  assert.deepEqual(
    arenaRunPickRows({
      picks: [{ cardId: 'CS2_029', name: '火球术' }],
      deck: undefined,
      rowOf,
    }),
    ['CS2_029:火球术'],
  );
  assert.deepEqual(arenaRunPickRows({ picks: [], deck: undefined, rowOf }), []);
});

test('mergeArenaSnapshotCounts：非重抽保留套牌包更高张数与快照未列出的牌；重抽整表替换', () => {
  const incoming = new Map([
    ['CAP_105', 1],
    ['CAP_103', 1],
  ]);
  const existing = [
    { cardId: 'CAP_105', count: 3 },
    { cardId: 'CAP_103', count: 2 },
    { cardId: 'GONE', count: 1 },
  ];
  assert.deepEqual(
    [...mergeArenaSnapshotCounts(incoming, existing, false)],
    [
      ['CAP_105', 3],
      ['CAP_103', 2],
      ['GONE', 1],
    ],
  );
  assert.deepEqual(
    [...mergeArenaSnapshotCounts(incoming, existing, true)],
    [
      ['CAP_105', 1],
      ['CAP_103', 1],
    ],
  );
  assert.deepEqual(
    [...mergeArenaSnapshotCounts(new Map(), existing, false)],
    [
      ['CAP_105', 3],
      ['CAP_103', 2],
      ['GONE', 1],
    ],
    '空 contains 不得把已有权威牌组清空',
  );
});

test('ArenaStore：非重抽 contains 不得压低已有套牌包张数；beginRedraft 后整表替换', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-pack-merge-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:1');
  store.applyAuthoritativeSlots([
    { cardId: 'CAP_105', count: 3 },
    { cardId: 'KEEP', count: 1 },
  ]);
  store.beginContains();
  store.addContains('CAP_105');
  store.addContains('KEEP');
  store.finishContains();
  assert.deepEqual(store.current()?.deck, [
    { cardId: 'CAP_105', count: 3 },
    { cardId: 'KEEP', count: 1 },
  ]);

  store.beginRedraft();
  store.beginContains();
  store.addContains('CAP_105');
  store.addContains('NEW');
  store.finishContains();
  assert.deepEqual(store.current()?.deck, [
    { cardId: 'CAP_105', count: 1 },
    { cardId: 'NEW', count: 1 },
  ]);
  store.dispose();
});

test('ArenaStore：完整 30 张权威牌组不被 26 行 contains 降级', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-30-keep-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:30');
  store.applyAuthoritativeSlots([
    ...Array.from({ length: 29 }, (_, i) => ({ cardId: `C${i}`, count: 1 })),
    { cardId: 'KEEP', count: 1 },
  ]);
  store.beginContains();
  for (let i = 0; i < 26; i++) store.addContains(`C${i}`);
  store.finishContains();
  assert.equal(
    store.current()?.deck?.reduce((n, r) => n + r.count, 0),
    30,
  );
  assert.ok(
    store.current()?.deck?.some((r) => r.cardId === 'KEEP'),
    '26 行 contains 不得丢掉权威牌',
  );
  store.dispose();
});

const x01Ids = (n: number, prefix: string) =>
  Array.from({ length: n }, (_, i) => ({ cardId: `${prefix}${i}`, count: 1 }));
const x01Sum = (run: { deck?: readonly { count: number }[] } | undefined) =>
  (run?.deck ?? []).reduce((n, d) => n + d.count, 0);

test('deckstringCoversDeck（X-01）：按张数覆盖才通过；空牌组视为覆盖', () => {
  const existing = [
    { cardId: 'A', count: 2 },
    { cardId: 'B', count: 1 },
  ];
  assert.equal(deckstringCoversDeck(existing, existing), true);
  assert.equal(
    deckstringCoversDeck(
      [
        { cardId: 'A', count: 2 },
        { cardId: 'B', count: 2 },
        { cardId: 'C', count: 1 },
      ],
      existing,
    ),
    true,
    '只补复份 / 补全通过',
  );
  assert.equal(
    deckstringCoversDeck(
      [
        { cardId: 'A', count: 1 },
        { cardId: 'B', count: 1 },
      ],
      existing,
    ),
    false,
    '张数不足不通过',
  );
  assert.equal(
    deckstringCoversDeck(
      [
        { cardId: 'A', count: 2 },
        { cardId: 'C', count: 1 },
      ],
      existing,
    ),
    false,
    '缺牌不通过',
  );
  assert.equal(deckstringCoversDeck([{ cardId: 'Z', count: 1 }], undefined), true);
  assert.equal(deckstringCoversDeck([{ cardId: 'Z', count: 1 }], []), true);
  assert.equal(deckstringCoversDeck([], existing), false);
});

test('ArenaStore（X-01 S1）：重抽后旧开局码晚到被丢弃，牌组仍 30 且不含换掉的牌', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-x01-s1-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:1', 100);
  const before = x01Ids(30, 'A');
  store.applyAuthoritativeSlots(before);
  store.beginRedraft();
  assert.equal(store.current()?.redrafted, true);
  const after = [...before.slice(5), ...x01Ids(5, 'N')];
  store.beginContains();
  for (const c of after) store.addContains(c.cardId);
  store.finishContains();
  assert.equal(x01Sum(store.current()), 30);
  assert.equal(store.current()?.redrafting, undefined);
  assert.equal(store.current()?.redrafted, true, 'redrafted 不随快照清除');

  // 重抽前的开局码（同 deckId）晚到：catchup Arena.log → Decks.log 顺序 / 卡库晚就绪冲刷
  assert.equal(store.applyQueuedArenaDeck('1', before), false);
  assert.equal(x01Sum(store.current()), 30);
  assert.equal(
    store.current()?.deck?.some((d) => d.cardId === 'A0'),
    false,
    '不得把换掉的 A0 加回来',
  );
  assert.equal(store.current()?.picks.length, 30);
  // 已丢弃：再次冲刷不会重复写
  assert.equal(store.flushPendingQueuedDecks(), false);
  assert.equal(store.applyQueuedArenaDeck('1', before), false);
  assert.equal(x01Sum(store.current()), 30);
  store.dispose();
});

test("ArenaStore（X-01 S1'）：重抽后 26 张快照缺复份，重抽后的完整开局码补到 30", (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-x01-s1b-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:2', 100);
  store.applyAuthoritativeSlots(x01Ids(30, 'A'));
  store.beginRedraft();
  // 重抽后 contains 快照：26 行（套牌包 PACK 只写 1 行，实际 3 张；其余 2 张各 1 行）
  const snapshot = [...x01Ids(25, 'B'), { cardId: 'PACK', count: 1 }];
  store.beginContains();
  for (const c of snapshot) store.addContains(c.cardId);
  store.finishContains();
  assert.equal(x01Sum(store.current()), 26);
  // 重抽后的完整开局码：每张 ≥ 当前，通过守卫并整表替换
  const full = [...x01Ids(25, 'B'), { cardId: 'PACK', count: 3 }, { cardId: 'EXTRA', count: 2 }];
  assert.equal(store.applyQueuedArenaDeck('2', full), true);
  assert.equal(x01Sum(store.current()), 30);
  assert.equal(store.current()?.deck?.find((d) => d.cardId === 'PACK')?.count, 3);
  assert.equal(store.current()?.picks.length, 30);
  store.dispose();
});

test('ArenaStore（X-01）：未重抽轮次开局码整表替换，含已结束轮', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-x01-replace-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:3', 100);
  store.applyAuthoritativeSlots([...x01Ids(29, 'C'), { cardId: 'WRONG', count: 1 }]);
  store.markDone('NO_ACTIVE_DRAFT');
  assert.equal(store.current(), undefined);
  const full = [...x01Ids(29, 'C'), { cardId: 'RIGHT', count: 1 }];
  assert.equal(store.applyQueuedArenaDeck('3', full), true);
  const run = store.list().find((r) => r.runKey === 'draft:3');
  assert.equal(x01Sum(run), 30);
  assert.equal(
    run?.deck?.some((d) => d.cardId === 'WRONG'),
    false,
    '整表替换应删掉错牌',
  );
  assert.equal(run?.done, true);
  store.dispose();
});

test('ArenaStore（X-01）：redrafted 落盘重载保留；beginRun resetPicks 清掉', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-x01-persist-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'arena.json');
  const store = new ArenaStore(file, { persistDebounceMs: 0 });
  store.beginRun('draft:4', 100);
  store.addPick('OLD', '旧牌');
  store.beginRedraft();
  store.beginContains();
  store.addContains('NEW');
  store.finishContains();
  assert.equal(store.current()?.redrafting, undefined);
  assert.equal(store.current()?.redrafted, true);
  store.flush();

  const reloaded = new ArenaStore(file, { persistDebounceMs: 0 });
  assert.equal(reloaded.current()?.redrafted, true, '重载后仍带 redrafted');
  assert.ok(!('redrafting' in (reloaded.current() ?? {})));

  reloaded.beginRun('draft:4', 100, { resetPicks: true });
  const run = reloaded.current()!;
  assert.equal(run.redrafted, undefined);
  assert.ok(!('redrafted' in run), '清除时删除键');
  assert.deepEqual(run.picks, []);
  assert.equal(run.deck, undefined);
  store.dispose();
  reloaded.dispose();
});

test('ArenaStore（X-01）：侧车非重抽期少牌帧整表替换，不再合并', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-x01-sidecar-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  store.beginRun('draft:5', 100);
  store.applyAuthoritativeSlots(x01Ids(30, 'O'));
  assert.equal(x01Sum(store.current()), 30);
  assert.equal(
    store.applyAuthoritativeSlots([{ cardId: 'P0', count: 1 }], { clearRedrafting: false }),
    true,
  );
  assert.deepEqual(store.current()?.deck, [{ cardId: 'P0', count: 1 }]);
  assert.equal(store.current()?.picks.length, 1);
  store.dispose();
});

test('Decks.log 竞技场开局码接入轮次（源码锁）', () => {
  const SRC = path.resolve(__dirname, '../../../src');
  const main = fs.readFileSync(path.join(SRC, 'main/main.ts'), 'utf8');
  const boot = fs.readFileSync(path.join(SRC, 'main/mainBoot/bootArena.ts'), 'utf8');
  assert.match(boot, /export function wireArenaQueuedDeck/);
  assert.match(main, /wireArenaQueuedDeck\(appCtx, broadcast\)/);
  assert.match(boot, /block\.queueKind !== 'arena'/);
});

test('arenaRunHeroClass：缺英雄或库未命中则无职业', () => {
  const lookup = (id: string) => (id === 'HERO_08' ? { cardClass: 'MAGE' } : undefined);
  assert.equal(arenaRunHeroClass('HERO_08', lookup), 'MAGE');
  assert.equal(arenaRunHeroClass('HERO_99', lookup), undefined);
  assert.equal(arenaRunHeroClass(undefined, lookup), undefined);
  assert.equal(arenaRunHeroClass('', lookup), undefined);
});

test('arenaRunRefCards：结束/无表/无职业都不构造参考榜', () => {
  let made = 0;
  const make = (map: Map<string, number>, klass: string) => {
    made += 1;
    return `${klass}:${map.size}`;
  };
  const map = new Map([['A', 1]]);
  assert.equal(arenaRunRefCards(false, map, 'MAGE', make), 'MAGE:1');
  assert.equal(made, 1);
  assert.equal(arenaRunRefCards(true, map, 'MAGE', make), undefined);
  assert.equal(arenaRunRefCards(false, null, 'MAGE', make), undefined);
  assert.equal(arenaRunRefCards(false, map, undefined, make), undefined);
  assert.equal(made, 1);
});

test('arenaPickDisplayName：hint 优先，否则库名，再否则 cardId', () => {
  assert.equal(arenaPickDisplayName('火球术', 'Fireball', 'CS2_029'), '火球术');
  assert.equal(arenaPickDisplayName('', 'Fireball', 'CS2_029'), 'Fireball');
  assert.equal(arenaPickDisplayName('', undefined, 'CS2_029'), 'CS2_029');
});

test('arenaRunListExtras：有云表才带 statsMode；空参考榜仍下发', () => {
  assert.deepEqual(
    arenaRunListExtras({
      cloudMap: new Map(),
      observedMode: 'normal' as const,
      refCards: [],
      offer: { cards: 3 },
    }),
    { statsMode: 'normal', refCards: [], offer: { cards: 3 } },
  );
  assert.deepEqual(
    arenaRunListExtras({
      cloudMap: null,
      observedMode: 'normal' as const,
      refCards: undefined,
      offer: undefined,
    }),
    {},
  );
  assert.deepEqual(arenaStatsModeField('normal'), { statsMode: 'normal' });
  assert.deepEqual(arenaStatsModeField('underground', false), {});
  assert.deepEqual(arenaStatsModeField(undefined), {});
});

// ============ P1-5：竞技场时间轴（startTs 用日志时间，与战绩 m.ts 同钟） ============

/** 带指定时间前缀的日志行（区别于文件头常量 L 的固定 12:34:56） */
const LT = (time: string, s: string) => `D ${time} ${s}`;

test('parseHearthstoneSessionDirStartMs：完整目录名与非法值', () => {
  assert.equal(
    parseHearthstoneSessionDirStartMs('D:/Logs/Hearthstone_2026_08_10_20_00_00'),
    new Date(2026, 7, 10, 20, 0, 0).getTime(),
  );
  assert.equal(parseHearthstoneSessionDirStartMs('D:/Logs/random'), 0);
});

test('ArenaLogParser: catchup 用会话起始前向推进；跨午夜回卷；时间单调不回退（P1-5）', (t) => {
  // 会话 8/10 20:00 开打，Arena.log mtime 是 8/11 00:30；日期必须跟会话起始走，不能被 mtime 压扁
  const dir = fs.mkdtempSync(
    path.join(os.tmpdir(), 'hm-arena-ts-Hearthstone_2026_08_10_20_00_00-'),
  );
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const logFile = path.join(dir, 'Arena.log');
  fs.writeFileSync(logFile, 'placeholder\n');
  const anchor = new Date(2026, 7, 11, 0, 30, 0);
  fs.utimesSync(logFile, anchor, anchor);

  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(dir);

  // 23:59 的行应归到会话起始日（2026-08-10），00:05 显著回退 → 跨日到 08-11
  parser.handleLine(
    LT('23:59:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 7'),
    true,
  );
  parser.handleLine(LT('00:05:00.0000000', 'Client chooses: 火球术 (CS2_029)'), true);
  assert.equal(events.length, 2);
  assert.equal(
    events[0].ts,
    new Date(2026, 7, 10, 23, 59, 0).getTime(),
    '跨午夜回卷：23:59 归前一天',
  );
  assert.equal(events[1].ts, new Date(2026, 7, 11, 0, 5, 0).getTime(), '00:05 归次日');
  assert.ok(events[0].ts! < events[1].ts!, '文件行序即时间序');

  // 同日 12:00 继续前进，不得被单调钳制成 00:05
  parser.handleLine(LT('12:00:00.0000000', 'Client chooses: 乙牌 (EX1_116)'), true);
  assert.equal(events[2].ts, new Date(2026, 7, 11, 12, 0, 0).getTime());
  assert.ok(events[2].ts! >= events[1].ts!, '异常折叠不得让事件时间回退（W/L 窗口防串轮）');
});

test('P2-13 ArenaLogParser: catchup 相邻两行相差 ≥24h 且时刻不回退时，按 Arena.log mtime 锚死最后一行', (t) => {
  // 炉石不重启连开多天：会话目录名是 08-10 10:00，日志里 11:00 抽牌、两天后 12:00 再抽，
  // 两行日内时刻不回退 → 旧实现唯一的推进路径（>1h 回退）不触发，整批被定早两天。
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-24h-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const sessionDir = path.join(root, 'Hearthstone_2026_08_10_10_00_00');
  fs.mkdirSync(sessionDir);
  const lines = [
    LT('11:00:00.0000000', 'Client chooses: 甲 (CARD_A)'),
    LT('12:00:00.0000000', 'Client chooses: 乙 (CARD_B)'),
  ];
  const logFile = path.join(sessionDir, 'Arena.log');
  fs.writeFileSync(logFile, `${lines.join('\n')}\n`);
  // 最后一行真实发生在 08-12 12:00（mtime 即该时刻）
  const anchor = new Date(2026, 7, 12, 12, 0, 30);
  fs.utimesSync(logFile, anchor, anchor);

  const now = new Date(2026, 7, 12, 15, 0, 0).getTime();
  const parser = new ArenaLogParser(() => now);
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(sessionDir);
  for (const line of lines) parser.handleLine(line, true);

  assert.equal(events.length, 2);
  assert.equal(
    events[1].ts,
    new Date(2026, 7, 12, 12, 0, 0).getTime(),
    '最后一行必须锚到 mtime 当天，而不是会话起始日（旧实现早两天，W/L 窗口串轮）',
  );
  assert.equal(events[0].ts, new Date(2026, 7, 12, 11, 0, 0).getTime(), '同一天内相对次序不变');
  assert.ok(events[0].ts! < events[1].ts!, '文件行序即时间序');
});

test('P2-13 ArenaLogParser: 回退型跨日的多日展开不变（对齐只平移常数天数）', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-align-rollback-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const sessionDir = path.join(root, 'Hearthstone_2026_08_10_20_00_00');
  fs.mkdirSync(sessionDir);
  const lines = [
    LT('21:00:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 1'),
    LT('23:30:00.0000000', 'Client chooses: 甲 (CS2_029)'),
    LT('00:30:00.0000000', 'Client chooses: 乙 (EX1_116)'),
    LT('23:50:00.0000000', 'Client chooses: 丙 (NEW1_019)'),
    LT('01:10:00.0000000', 'SetDraftMode - IN_REWARDS'),
  ];
  const logFile = path.join(sessionDir, 'Arena.log');
  fs.writeFileSync(logFile, `${lines.join('\n')}\n`);
  // 两次回退型跨日 → 最后一行落在 08-12 01:10，mtime 与之一致
  const anchor = new Date(2026, 7, 12, 1, 10, 5);
  fs.utimesSync(logFile, anchor, anchor);

  const now = new Date(2026, 7, 12, 9, 0, 0).getTime();
  const parser = new ArenaLogParser(() => now);
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(sessionDir);
  for (const line of lines) parser.handleLine(line, true);

  assert.equal(events[0].ts, new Date(2026, 7, 10, 21, 0, 0).getTime());
  assert.equal(events[1].ts, new Date(2026, 7, 10, 23, 30, 0).getTime());
  assert.equal(events[2].ts, new Date(2026, 7, 11, 0, 30, 0).getTime());
  assert.equal(events[3].ts, new Date(2026, 7, 11, 23, 50, 0).getTime());
  assert.equal(events[4].ts, new Date(2026, 7, 12, 1, 10, 0).getTime());
});

test('P2-13 ArenaLogParser: 预扫序列与实际喂入不一致时不做对齐（只喂尾部 / 合成行）', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-align-mismatch-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const sessionDir = path.join(root, 'Hearthstone_2026_08_10_10_00_00');
  fs.mkdirSync(sessionDir);
  const logFile = path.join(sessionDir, 'Arena.log');
  // 文件首行是 09:00，但喂进来的第一条是 11:00（模拟只喂尾部）
  fs.writeFileSync(logFile, `${LT('09:00:00.0000000', 'SetDraftMode - DRAFTING')}\n`);
  const anchor = new Date(2026, 7, 12, 12, 0, 30);
  fs.utimesSync(logFile, anchor, anchor);

  const now = new Date(2026, 7, 12, 15, 0, 0).getTime();
  const parser = new ArenaLogParser(() => now);
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(sessionDir);
  parser.handleLine(LT('11:00:00.0000000', 'Client chooses: 甲 (CARD_A)'), true);
  assert.equal(
    events[0].ts,
    new Date(2026, 7, 10, 11, 0, 0).getTime(),
    '对不上就保持原有前向推进口径，不拿锚点乱移',
  );
});

test('ArenaLogParser: catchup 跨两日累计推进，不被 lastTs 压扁（P1-5）', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-twoday-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const sessionDir = path.join(root, 'Hearthstone_2026_08_10_20_00_00');
  fs.mkdirSync(sessionDir);
  fs.writeFileSync(path.join(sessionDir, 'Arena.log'), 'placeholder\n');

  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(sessionDir);

  parser.handleLine(
    LT('21:00:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 1'),
    true,
  );
  parser.handleLine(LT('23:30:00.0000000', 'Client chooses: 甲 (CS2_029)'), true);
  parser.handleLine(LT('00:30:00.0000000', 'Client chooses: 乙 (EX1_116)'), true);
  parser.handleLine(LT('23:50:00.0000000', 'Client chooses: 丙 (NEW1_019)'), true);
  parser.handleLine(LT('01:10:00.0000000', 'SetDraftMode - IN_REWARDS'), true);

  assert.equal(events[0].ts, new Date(2026, 7, 10, 21, 0, 0).getTime());
  assert.equal(events[1].ts, new Date(2026, 7, 10, 23, 30, 0).getTime());
  assert.equal(events[2].ts, new Date(2026, 7, 11, 0, 30, 0).getTime(), '第一夜跨日');
  assert.equal(events[3].ts, new Date(2026, 7, 11, 23, 50, 0).getTime());
  assert.equal(
    events[4].ts,
    new Date(2026, 7, 12, 1, 10, 0).getTime(),
    '第二夜跨日不得压扁到 23:50',
  );
});

test('ArenaLogParser: 目录名解析失败时 catchup 回退 mtime 午夜回卷', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-mtime-only-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const logFile = path.join(dir, 'Arena.log');
  fs.writeFileSync(logFile, 'placeholder\n');
  const mtime = new Date(2026, 7, 11, 0, 30, 0);
  fs.utimesSync(logFile, mtime, mtime);

  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(dir);
  parser.handleLine(
    LT('23:59:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 2'),
    true,
  );
  parser.handleLine(LT('00:05:00.0000000', 'Client chooses: 火球术 (CS2_029)'), true);
  assert.equal(events[0].ts, new Date(2026, 7, 10, 23, 59, 0).getTime());
  assert.equal(events[1].ts, new Date(2026, 7, 11, 0, 5, 0).getTime());
});

test('ArenaLogParser: 无 Arena.log 时锚回退会话目录名日期；无锚 catchup 不出 ts（P1-5）', (t) => {
  // 目录名含日期但没有 Arena.log：取目录日期正午为锚
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-anchor-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const sessionDir = path.join(dir, 'Hearthstone_2026_08_10_09_00_00');
  fs.mkdirSync(sessionDir);

  const parser = new ArenaLogParser();
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(sessionDir);
  parser.handleLine(
    LT('09:15:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 8'),
    true,
  );
  assert.equal(events[0].ts, new Date(2026, 7, 10, 9, 15, 0).getTime(), '目录名日期 + 行内时间');

  // 完全无锚（reset 无目录）的 catchup：宁缺勿错，不出 ts（store 回退 Date.now）
  const bare = new ArenaLogParser();
  const bareEvents: ArenaEvent[] = [];
  bare.onEvent = (ev) => bareEvents.push(ev);
  bare.reset();
  bare.handleLine(
    LT('09:15:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 9'),
    true,
  );
  assert.equal(bareEvents[0].ts, undefined, 'catchup 无日期锚时不猜日期');

  // 无时间前缀的行（实时）同样不出 ts
  const live = new ArenaLogParser();
  const liveEvents: ArenaEvent[] = [];
  live.onEvent = (ev) => liveEvents.push(ev);
  live.handleLine('DraftManager.OnBegin - Got new draft deck with ID: 10');
  assert.equal(liveEvents[0].ts, undefined, '无时间前缀不猜时间');
});

test('ArenaStore: beginRun 接受日志时间戳，非法/缺省回退墙钟（P1-5）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-begints-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 60_000 });
  t.after(() => store.dispose());

  const logTs = new Date(2026, 7, 10, 13, 0, 0).getTime();
  const run = store.beginRun('draft:ts1', logTs);
  assert.equal(run.startTs, logTs, '新建轮次的 startTs 必须用日志事件时间');

  // upsert 已有轮次：不改写历史 startTs
  const again = store.beginRun('draft:ts1', logTs + 999);
  assert.equal(again.id, run.id);
  assert.equal(again.startTs, logTs, '已有轮次不得改写 startTs');

  // 非法 ts 回退墙钟
  const before = Date.now();
  const fallback = store.beginRun('draft:ts2', Number.NaN);
  const after = Date.now();
  assert.ok(fallback.startTs >= before && fallback.startTs <= after, '非法 ts 回退 Date.now');

  // 无 ts 的旧 API 语义保留
  const legacyBefore = Date.now();
  const legacy = store.beginRun();
  assert.ok(legacy.startTs >= legacyBefore && legacy.startTs <= Date.now());
});

test('ArenaStore: hero/pick/redraft/快照兜底建轮时沿用日志时间（P1-5）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-tsflow-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const mk = (): ArenaStore =>
    new ArenaStore(path.join(dir, `arena-${Math.random()}.json`), { persistDebounceMs: 60_000 });
  const logTs = new Date(2026, 7, 10, 14, 0, 0).getTime();

  const byHero = mk();
  byHero.setHero('HERO_08', false, logTs);
  assert.equal(byHero.current()?.startTs, logTs, 'hero 事件兜底建轮用日志时间');
  byHero.dispose();

  const byPick = mk();
  byPick.addPick('CS2_029', '火球术', logTs);
  assert.equal(byPick.current()?.startTs, logTs, 'pick 事件兜底建轮用日志时间');
  byPick.dispose();

  const byRedraft = mk();
  byRedraft.beginRedraft(logTs);
  assert.equal(byRedraft.current()?.startTs, logTs, 'redraft 事件兜底建轮用日志时间');
  byRedraft.dispose();

  const bySnapshot = mk();
  bySnapshot.beginContains(undefined, undefined, logTs);
  bySnapshot.addContains('CS2_029');
  bySnapshot.finishContains();
  assert.equal(bySnapshot.current()?.startTs, logTs, '仅快照恢复的兜底建轮用日志时间');
  bySnapshot.dispose();
});

test('回归（P1-5）：冷启动 catchup 快放历史日志时 W/L 窗口不错位', (t) => {
  // 场景：8/10 打了一轮竞技场（含一场胜利），8/15 冷启动重放日志。
  // 旧行为：startTs = Date.now()（8/15）→ 8/10 的对局 ts 落在窗口之外 → W/L 绑丢。
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-catchup-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const sessionDir = path.join(dir, 'Hearthstone_2026_08_10_12_00_00');
  fs.mkdirSync(sessionDir);
  const logFile = path.join(sessionDir, 'Arena.log');
  fs.writeFileSync(logFile, 'placeholder\n');
  const mtime = new Date(2026, 7, 10, 15, 0, 0);
  fs.utimesSync(logFile, mtime, mtime);

  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 60_000 });
  t.after(() => store.dispose());
  const parser = new ArenaLogParser();
  // 与 main.ts 相同的接线（事件时间透传 store）
  parser.onEvent = (ev) => {
    if (ev.type === 'begin') store.beginRun(ev.runKey, ev.ts);
    else if (ev.type === 'hero') store.setHero(ev.heroCardId, ev.snapshot, ev.ts);
    else if (ev.type === 'pick') store.addPick(ev.cardId, ev.name, ev.ts);
    else if (ev.type === 'containsBegin') store.beginContains(ev.runKey, ev.relatedRunKey, ev.ts);
    else if (ev.type === 'contains') store.addContains(ev.cardId);
    else if (ev.type === 'mode' && arenaDraftModeEndsRun(ev.mode)) store.markDone(ev.mode);
  };
  parser.reset(sessionDir);
  // catchup 快放：轮抽开始于 8/10 13:00
  parser.handleLine(
    LT('13:00:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 55'),
    true,
  );
  parser.handleLine(LT('13:00:05.0000000', 'Client chooses: 玛法里奥·怒风 (HERO_06)'), true);
  parser.handleLine(LT('13:00:10.0000000', 'Client chooses: 火球术 (CS2_029)'), true);

  const run = store.current();
  assert.ok(run);
  assert.equal(run!.startTs, new Date(2026, 7, 10, 13, 0, 0).getTime(), 'startTs 用日志时间');

  // 该轮期间（8/10 14:00）的竞技场对局：日志时间口径的 m.ts
  const matches = [
    { ts: new Date(2026, 7, 10, 14, 0, 0).getTime(), gameType: 'GT_ARENA', result: 'WON' },
  ];
  const { wins, losses } = arenaRunWindowRecord(
    run!.startTs,
    Number.POSITIVE_INFINITY,
    undefined,
    matches,
  );
  assert.equal(wins, 1, '历史对局必须落进本轮窗口（旧墙钟行为下为 0，即回归点）');
  assert.equal(losses, 0);

  // 反证：墙钟 startTs（重放时刻 ≈ 现在）会把 8/10 的对局挤出窗口
  const wallClock = arenaRunWindowRecord(Date.now(), Number.POSITIVE_INFINITY, undefined, matches);
  assert.equal(wallClock.wins, 0, '墙钟口径确实错位（证明本回归测试有判别力）');
});

test('L-10 ArenaLogParser: catchup 的单调钳制不外溢到实时行；前向推进不得越过"现在"', (t) => {
  // 会话目录名 2026-09-01 20:00；"现在"是 2026-09-02 01:00
  const dir = fs.mkdtempSync(
    path.join(os.tmpdir(), 'hm-arena-l10-Hearthstone_2026_09_01_20_00_00-'),
  );
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const now = new Date(2026, 8, 2, 1, 0, 0).getTime();
  const parser = new ArenaLogParser(() => now);
  const events: ArenaEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  parser.reset(dir);

  // 20:30 → 00:10（合法跨日 +24h）→ 20:00（秒级乱序之外的"回退"，若再 +24h 会跑到 09-03，超出现在 + 容差 → 拒绝推进）
  parser.handleLine(
    LT('20:30:00.0000000', 'DraftManager.OnBegin - Got new draft deck with ID: 1'),
    true,
  );
  parser.handleLine(LT('00:10:00.0000000', 'Client chooses: 甲 (AAA_1)'), true);
  parser.handleLine(LT('20:00:00.0000000', 'Client chooses: 乙 (BBB_2)'), true);
  assert.equal(events[0].ts, new Date(2026, 8, 1, 20, 30, 0).getTime());
  assert.equal(events[1].ts, new Date(2026, 8, 2, 0, 10, 0).getTime());
  assert.ok(events[2].ts! <= now + 60 * 60 * 1000, 'catchup 事件不得推到未来');

  // 实时行：锚到当前墙钟，且不被 catchup 抬高的水位钳住
  parser.handleLine(LT('00:30:00.0000000', 'Client chooses: 丙 (CCC_3)'), false);
  assert.equal(events[3].ts, new Date(2026, 8, 2, 0, 30, 0).getTime(), '实时行按墙钟当日解析');
  assert.ok(events[3].ts! < events[2].ts!, 'catchup 的单调钳制不外溢到实时行');
});

test('A 跨模块 3：恒真的 arenaModeShouldApplyOnMatch 已删除，bootTracker 直接回写模式（源码锁）', () => {
  const SRC = path.resolve(__dirname, '../../../src');
  const store = fs.readFileSync(path.join(SRC, 'main/arenaStore.ts'), 'utf8');
  const boot = fs.readFileSync(path.join(SRC, 'main/mainBoot/bootTracker.ts'), 'utf8');
  assert.doesNotMatch(store, /arenaModeShouldApplyOnMatch/);
  assert.doesNotMatch(boot, /arenaModeShouldApplyOnMatch/);
  // 判断删掉后仍必须回写（A-07 语义靠 setCurrentMode 按对局 ts 定位轮次保证）
  assert.match(boot, /ctx\.arenaStore\.setCurrentMode\(arenaMode, m\.ts\)/);
});

test('R-21：set-arena-mode IPC 三态直达渲染层（源码锁）', () => {
  const SRC = path.resolve(__dirname, '../../../src');
  const handlers = fs.readFileSync(path.join(SRC, 'main/mainIpcHandlers.ts'), 'utf8');
  const preload = fs.readFileSync(path.join(SRC, 'main/preload.ts'), 'utf8');
  const dts = fs.readFileSync(path.join(SRC, 'renderer/src/types.d.ts'), 'utf8');
  const appArena = fs.readFileSync(path.join(SRC, 'renderer/src/appArena.ts'), 'utf8');
  assert.match(handlers, /\(_e, raw: unknown\): SetRunModeResult/);
  assert.match(handlers, /if \(result === 'ok'\)/, '只有真写入才抬 revision 并广播');
  assert.match(preload, /Promise<'ok' \| 'unchanged' \| 'notfound'>/);
  assert.match(dts, /Promise<'ok' \| 'unchanged' \| 'notfound'>/);
  // 渲染层只在 notfound 回滚下拉；unchanged 不再被当成失败
  assert.match(appArena, /if \(result === 'notfound'\) mode\.value = previous;/);
  assert.doesNotMatch(appArena, /if \(!changed\) mode\.value = previous;/);
});

test('P2-15：元素级损坏且备份复制失败后，任何后续写入都不得覆盖原始坏档', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-unprot-el-'));
  const file = path.join(dir, 'arena.json');
  const body = JSON.stringify({ runs: [{ id: 'ok', startTs: 1, picks: [] }, null] });
  fs.writeFileSync(file, body);
  const mutableFs = fsDefault as unknown as { copyFileSync: typeof fs.copyFileSync };
  const originalCopy = mutableFs.copyFileSync;
  mutableFs.copyFileSync = (() => {
    throw new Error('backup denied');
  }) as typeof fs.copyFileSync;
  let store: ArenaStore;
  try {
    store = new ArenaStore(file, { persistDebounceMs: 0 });
  } finally {
    mutableFs.copyFileSync = originalCopy;
  }
  assert.equal(store.list().length, 1, '内存里只剩通过校验的轮次');
  // 构造之后的任意一次写入（addPick → persist → writeNow）
  store.addPick('AAA_1', '测试卡');
  store.flush();
  store.dispose();
  assert.equal(fs.readFileSync(file, 'utf8'), body, '没有备份时绝不能用净化后的内存覆盖原档');
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    false,
  );
});

test('P2-15：根形状不认识且改名备份失败后，后续写入不得覆盖原档', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-unprot-shape-'));
  const file = path.join(dir, 'arena.json');
  const body = JSON.stringify({ version: 3, runs: { r1: { id: 'x' } } });
  fs.writeFileSync(file, body);
  const mutableFs = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const originalRename = mutableFs.renameSync;
  mutableFs.renameSync = ((oldPath: fs.PathLike, newPath: fs.PathLike) => {
    if (String(oldPath) === file) {
      const error = new Error('busy') as NodeJS.ErrnoException;
      error.code = 'EBUSY';
      throw error;
    }
    return originalRename(oldPath, newPath);
  }) as typeof fs.renameSync;
  let store: ArenaStore;
  try {
    store = new ArenaStore(file, { persistDebounceMs: 0 });
  } finally {
    mutableFs.renameSync = originalRename;
  }
  assert.equal(store.list().length, 0);
  store.addPick('AAA_1', '测试卡');
  store.flush();
  store.dispose();
  assert.equal(fs.readFileSync(file, 'utf8'), body, '备份失败时不得把历史轮次替换成新建轮次');
});

test('P2-15：损坏但备份成功时仍可正常写盘（保护到位才允许破坏）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-prot-ok-'));
  const file = path.join(dir, 'arena.json');
  fs.writeFileSync(file, JSON.stringify({ runs: [{ id: 'ok', startTs: 1, picks: [] }, null] }));
  const store = new ArenaStore(file, { persistDebounceMs: 0 });
  store.addPick('AAA_1', '测试卡');
  assert.equal(store.flush(), true, '已有 .corrupt- 备份时不应拒写');
  store.dispose();
  const after = JSON.parse(fs.readFileSync(file, 'utf8')) as { runs: { picks: unknown[] }[] };
  assert.equal(after.runs.length, 1);
  assert.ok(fs.readdirSync(dir).some((name) => name.includes('.corrupt-')));
});

test('P2-16：读失败 / 损坏 / 写盘失败都必须进 issues() 供状态页透出', () => {
  // (a) 读 I/O 失败
  const dirA = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-issue-read-'));
  const fileA = path.join(dirA, 'arena.json');
  fs.writeFileSync(fileA, JSON.stringify({ runs: [] }));
  const mutableFs = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableFs.readFileSync;
  mutableFs.readFileSync = ((file: fs.PathOrFileDescriptor, options?: unknown) => {
    if (String(file) === fileA) {
      const error = new Error('mock EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (originalRead as (a: unknown, b?: unknown) => unknown)(file, options);
  }) as typeof fs.readFileSync;
  let readFailed: ArenaStore;
  try {
    readFailed = new ArenaStore(fileA, { persistDebounceMs: 0 });
  } finally {
    mutableFs.readFileSync = originalRead;
  }
  const readIssue = readFailed.issues().find((issue) => issue.kind === 'read-error');
  assert.ok(readIssue, '读失败必须透出');
  assert.equal(readIssue.store, 'arena');
  readFailed.dispose();

  // (b) 损坏并已备份
  const dirB = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-issue-corrupt-'));
  const fileB = path.join(dirB, 'arena.json');
  fs.writeFileSync(fileB, '{not json');
  const corrupted = new ArenaStore(fileB, { persistDebounceMs: 0 });
  const corruptIssue = corrupted.issues().find((issue) => issue.kind === 'corrupt');
  assert.ok(corruptIssue, '损坏必须透出');
  assert.ok(corruptIssue.backup, '已备份时带上备份文件名');
  corrupted.dispose();

  // (c) 写盘失败：父路径是一个普通文件，writeJsonAtomic 必然失败
  const dirC = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-issue-persist-'));
  const blocker = path.join(dirC, 'blocked');
  fs.writeFileSync(blocker, 'not a directory');
  const store = new ArenaStore(path.join(blocker, 'arena.json'), { persistDebounceMs: 0 });
  store.addPick('AAA_1', '测试卡');
  assert.equal(store.flush(), false);
  const persistIssue = store.issues().find((issue) => issue.kind === 'persist-failed');
  assert.ok(persistIssue, '写盘失败必须透出，而不是只留一个内存 dirty 标志');
  store.dispose();
});
