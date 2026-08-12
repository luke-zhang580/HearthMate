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
  parser.handleLine(L('DraftManager.OnChoicesAndContents - Draft Deck ID: 999, Hero Card = HERO_09'));
  parser.handleLine(L('DraftManager.OnChoicesAndContents - Draft deck contains card AAA_1'));
  // 重抽后新快照
  parser.handleLine(L('DraftManager.OnRedraftBegin - Got new redraft deck with ID: 1000'));
  parser.handleLine(L('DraftManager.OnChoicesAndContents - Draft Deck ID: 999, Hero Card = HERO_09'));
  parser.handleLine(L('DraftManager.OnChoicesAndContents - Draft deck contains card BBB_2'));
  parser.handleLine(L('SetDraftMode - IN_REWARDS'));

  assert.deepEqual(events, [
    { type: 'begin' },
    { type: 'mode', mode: 'DRAFTING' },
    { type: 'hero', heroCardId: 'HERO_06' },
    { type: 'pick', cardId: 'WW_818', name: '荒野新星' },
    { type: 'mode', mode: 'ACTIVE_DRAFT_DECK' },
    { type: 'pick', cardId: 'WW_818', name: '荒野新星' },
    { type: 'hero', heroCardId: 'HERO_09' },
    { type: 'containsBegin' },
    { type: 'contains', cardId: 'AAA_1' },
    { type: 'redraftBegin' },
    { type: 'hero', heroCardId: 'HERO_09' },
    { type: 'containsBegin' },
    { type: 'contains', cardId: 'BBB_2' },
    { type: 'mode', mode: 'IN_REWARDS' },
  ]);
});

test('ArenaStore: 重抽快照整体替换 + markDone 结束当前轮', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena2-'));
  const store = new ArenaStore(path.join(dir, 'arena.json'));
  store.beginRun();
  store.beginContains();
  store.addContains('OLD_1');
  store.addContains('OLD_2');
  store.list();
  assert.equal(store.current()!.deck?.length, 2);

  // 重抽后的新快照整体替换旧牌集
  store.beginContains();
  store.addContains('REDRAFTED');
  store.list();
  assert.deepEqual(store.current()!.deck, [{ cardId: 'REDRAFTED', count: 1 }]);

  // IN_REWARDS → 当前轮结束
  store.markDone();
  assert.equal(store.current(), undefined);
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
