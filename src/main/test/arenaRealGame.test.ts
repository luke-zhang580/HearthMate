/**
 * 2026-09-10 地下竞技场真机局回归：起手先于名字仍记战绩，REV_COIN2 判后手，
 * 套牌包复份写入轮次牌集且不被 Arena.log 二次快照压低。
 * 日志原件在 fixtures/arena-underground-2026-09-10/。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { ArenaStore, arenaRunPickRows } from '../arenaStore';
import { ArenaLogParser, arenaDraftModeEndsRun, arenaEventIs } from '../hs/arenaLog';

/** 编译产物在 .test-dist/；日志原件只在 src/（tsc 不拷 .log） */
const FIXTURE = path.resolve(
  __dirname,
  '../../../src/main/test/fixtures/arena-underground-2026-09-10',
);

function readLogLines(name: string): string[] {
  return fs
    .readFileSync(path.join(FIXTURE, name), 'utf8')
    .split('\n')
    .filter((line) => line.length > 0)
    .map((line) => (line.endsWith('\r') ? line.slice(0, -1) : line));
}

test('真机地下竞技场：战绩落库 + REV_COIN2 后手 + 牌库剩余 20', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  const recorded: {
    result: string;
    gameType?: string;
    myName?: string;
    oppName?: string;
    coinPlay?: string;
    turns: number;
  }[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedDecks(readLogLines('Decks.log'));
  tracker.feedPower(readLogLines('Power.log'), false);

  assert.equal(recorded.length, 1, '应写入一局战绩');
  assert.equal(recorded[0]!.result, 'WON');
  assert.equal(recorded[0]!.gameType, 'GT_UNDERGROUND_ARENA');
  assert.equal(recorded[0]!.myName, 'PlayerOne#1001');
  assert.equal(recorded[0]!.oppName, 'PlayerTwo#1002');
  assert.equal(recorded[0]!.coinPlay, 'coin');
  assert.equal(recorded[0]!.turns, 12);
  assert.equal(tracker.gameVM().coinPlay, 'coin');
  assert.equal(tracker.gameVM().result, 'WON');
  assert.equal(tracker.deckVM()?.source, 'auto');
  assert.equal(tracker.deckVM()?.totalRemaining, 20);
  tracker.dispose();
});

type FixtureSlots = {
  deckId: string;
  total: number;
  slots: { cardId: string; count: number }[];
};

function fixtureSlots(): FixtureSlots {
  return JSON.parse(fs.readFileSync(path.join(FIXTURE, 'deck-slots.json'), 'utf8')) as FixtureSlots;
}

function deckSum(run: { deck?: readonly { count: number }[] } | undefined): number {
  return (run?.deck ?? []).reduce((n, d) => n + d.count, 0);
}

function feedArenaLive(store: ArenaStore, file: string): void {
  const parser = new ArenaLogParser();
  parser.reset(path.dirname(file));
  parser.onEvent = (ev) => {
    if (arenaEventIs(ev, 'begin')) store.beginRun(ev.runKey, ev.ts);
    else if (arenaEventIs(ev, 'redraftBegin')) store.beginRedraft(ev.ts);
    else if (arenaEventIs(ev, 'hero')) store.setHero(ev.heroCardId, ev.snapshot, ev.ts);
    else if (arenaEventIs(ev, 'pick')) store.addPick(ev.cardId, ev.name, ev.ts);
    else if (arenaEventIs(ev, 'containsBegin'))
      store.beginContains(ev.runKey, ev.relatedRunKey, ev.ts);
    else if (arenaEventIs(ev, 'contains')) store.addContains(ev.cardId);
    else if (arenaEventIs(ev, 'mode')) {
      store.setDraftMode(ev.mode);
      if (arenaDraftModeEndsRun(ev.mode)) store.markDone(ev.mode);
    }
  };
  for (const line of readLogLines('Arena.log')) parser.handleLine(line, true);
  store.finishContains();
}

test('真机地下竞技场：套牌包复份 30 张写入轮次，二次 contains 不得压回 26', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-pack-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const slots = fixtureSlots();
  assert.equal(
    slots.slots.reduce((n, s) => n + s.count, 0),
    30,
  );

  feedArenaLive(store, path.join(FIXTURE, 'Arena.log'));
  const afterLog = store.current();
  assert.equal(afterLog?.runKey, `draft:${slots.deckId}`);
  assert.equal(deckSum(afterLog), 26, 'Arena.log contains 只有 26 行');

  assert.equal(store.applyQueuedArenaDeck(slots.deckId, slots.slots), true);
  assert.equal(deckSum(store.current()), 30);
  assert.equal(store.current()?.deck?.find((d) => d.cardId === 'CAP_105')?.count, 3);
  assert.equal(store.current()?.deck?.find((d) => d.cardId === 'CAP_103')?.count, 2);
  assert.equal(store.current()?.deck?.find((d) => d.cardId === 'CAP_107')?.count, 2);

  feedArenaLive(store, path.join(FIXTURE, 'Arena.log'));
  assert.equal(deckSum(store.current()), 30, '对局后二次快照不得抹掉套牌包复份');
  assert.equal(
    arenaRunPickRows({
      picks: store.current()!.picks,
      deck: store.current()!.deck,
      rowOf: (id) => id,
    }).length,
    30,
  );
  store.dispose();
});

test('真机地下竞技场：开局码先于 Arena.log 到达，快照仍合并为 30 张', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-pack-early-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const slots = fixtureSlots();
  assert.equal(store.applyQueuedArenaDeck(slots.deckId, slots.slots), false, '轮次未出现则挂起');
  assert.equal(store.list().length, 0);
  feedArenaLive(store, path.join(FIXTURE, 'Arena.log'));
  assert.equal(deckSum(store.current()), 30);
  assert.equal(store.current()?.deck?.find((d) => d.cardId === 'CAP_105')?.count, 3);
  store.dispose();
});
