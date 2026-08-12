import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ArenaStore } from '../arenaStore';
import { ArenaLogParser, ArenaEvent } from '../hs/arenaLog';

const L = (s: string) => `D 12:34:56.0000000 ${s}`;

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

  assert.deepEqual(events, [
    { type: 'begin' },
    { type: 'hero', heroCardId: 'HERO_08' },
    { type: 'pick', cardId: 'CS2_029', name: '火球术' },
    { type: 'hero', heroCardId: 'HERO_08' },
    { type: 'containsBegin' },
    { type: 'contains', cardId: 'EX1_116' },
    { type: 'contains', cardId: 'CS2_029' },
  ]);

  parser.reset();
  events.length = 0;
  // reset 后 contains 在未进入重放模式前应忽略
  parser.handleLine(L('Draft deck contains card EX1_001'));
  assert.equal(events.length, 0);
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

  // OnChoicesAndContents 快照：整体替换为权威牌集
  store.beginContains();
  store.addContains('CS2_029');
  store.addContains('CS2_029');
  store.addContains('NEW_CARD');
  store.list(); // flush 暂存快照
  const deck = store.current()!.deck;
  assert.ok(deck);
  assert.equal(deck!.find((c) => c.cardId === 'CS2_029')?.count, 2);
  assert.equal(deck!.find((c) => c.cardId === 'NEW_CARD')?.count, 1);
  assert.equal(store.current()!.picks.length, 2);

  // 新 begin 应把旧 run 标 done
  const run2 = store.beginRun();
  assert.notEqual(run2.id, run1.id);
  assert.equal(store.list().find((r) => r.id === run1.id)?.done, true);
  assert.equal(store.current()?.id, run2.id);

  // 落盘重载
  assert.ok(fs.existsSync(file));
  const reloaded = new ArenaStore(file);
  assert.equal(reloaded.list().length, 2);
  assert.equal(reloaded.list()[0].id, run1.id);
  assert.equal(reloaded.list()[0].picks.length, 2);
  assert.equal(reloaded.list()[0].deck?.length, 2);
  assert.equal(reloaded.current()?.id, run2.id);
});
