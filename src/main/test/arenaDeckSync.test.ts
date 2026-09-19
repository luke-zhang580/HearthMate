import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'path';
import {
  ARENA_DECK_SOURCE_RULES,
  MAX_PENDING_ARENA_CODES,
  bindArenaQueueDeck,
  decodeArenaDeckstring,
  flushPendingArenaQueueCodes,
  rememberPendingArenaCode,
  retryPendingArenaDecks,
} from '../arenaDeckSync';
import { ArenaStore } from '../arenaStore';
import { makeCode } from './fixtures/deckstring';

test('decodeArenaDeckstring：0% / 部分 / 100% 完整度', () => {
  assert.deepEqual(
    decodeArenaDeckstring('%%%', () => 'X'),
    {
      slots: [],
      totalCards: 0,
      mappedCards: 0,
      missingDbfs: [],
      complete: false,
    },
  );
  const code = makeCode({ heroes: [7], x1: [101, 102] });
  const none = decodeArenaDeckstring(code, () => undefined);
  assert.equal(none.complete, false);
  assert.equal(none.mappedCards, 0);
  assert.equal(none.totalCards, 2);
  assert.deepEqual(none.missingDbfs, [101, 102]);
  assert.deepEqual(none.slots, []);

  const partial = decodeArenaDeckstring(code, (dbf) => (dbf === 101 ? 'AAA' : undefined));
  assert.equal(partial.complete, false);
  assert.equal(partial.mappedCards, 1);
  assert.deepEqual(partial.slots, [{ cardId: 'AAA', count: 1 }]);
  assert.deepEqual(partial.missingDbfs, [102]);

  const full = decodeArenaDeckstring(code, (dbf) =>
    dbf === 101 ? 'AAA' : dbf === 102 ? 'BBB' : undefined,
  );
  assert.equal(full.complete, true);
  assert.deepEqual(full.slots, [
    { cardId: 'AAA', count: 1 },
    { cardId: 'BBB', count: 1 },
  ]);
});

test('bindArenaQueueDeck：部分映射保持 pending 且不写入牌集（开局码仍记录，D3）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arena-qdeck-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new ArenaStore(path.join(dir, 'arena.json'), { persistDebounceMs: 0 });
  const code = makeCode({ heroes: [7], x1: [101, 102] });
  const pending = new Map<string, string>();
  store.beginRun('draft:9');

  assert.equal(
    bindArenaQueueDeck({
      store,
      deckId: '9',
      code,
      cardIdOf: (dbf) => (dbf === 101 ? 'AAA' : undefined),
      pendingCodes: pending,
    }),
    true,
    'D3：开局码本身不依赖卡库，部分解码时也要落到轮次上（返回 true 让调用方抬版本号）',
  );
  assert.equal(pending.get('9'), code);
  assert.equal(store.current()?.deck?.length ?? 0, 0, '部分解码不得提交牌集');
  assert.deepEqual(store.current()?.deckCodes, [code], '开局码已记录，供对局按指纹钉轮次');

  assert.equal(
    flushPendingArenaQueueCodes({ store, cardIdOf: () => undefined, pendingCodes: pending }),
    false,
  );
  assert.equal(pending.size, 1);

  const cardIdOf = (dbf: number) => (dbf === 101 ? 'AAA' : dbf === 102 ? 'BBB' : undefined);
  assert.equal(retryPendingArenaDecks({ store, cardIdOf, pendingCodes: pending }), true);
  assert.equal(pending.size, 0);
  assert.deepEqual(store.current()?.deck, [
    { cardId: 'AAA', count: 1 },
    { cardId: 'BBB', count: 1 },
  ]);
  store.dispose();
});

test('rememberPendingArenaCode：超过容量删最旧', () => {
  const pending = new Map<string, string>();
  for (let i = 0; i < MAX_PENDING_ARENA_CODES + 2; i++) {
    rememberPendingArenaCode(pending, String(i), `code-${i}`);
  }
  assert.equal(pending.size, MAX_PENDING_ARENA_CODES);
  assert.equal(pending.has('0'), false);
  assert.equal(pending.has('1'), false);
  assert.equal(pending.has('2'), true);
});

test('ARENA_DECK_SOURCE_RULES：部分解码不是权威来源', () => {
  const partial = ARENA_DECK_SOURCE_RULES.find((r) => r.source === 'partial-deckstring');
  const complete = ARENA_DECK_SOURCE_RULES.find((r) => r.source === 'complete-deckstring');
  assert.equal(partial?.authoritative, false);
  assert.equal(complete?.authoritative, true);
});

test('ARENA_DECK_SOURCE_RULES（X-01）：完整来源整表替换，合并只留给 contains 快照', () => {
  const rule = (source: string) => ARENA_DECK_SOURCE_RULES.find((r) => r.source === source);
  assert.equal(rule('redraft-snapshot')?.replace, true);
  assert.equal(rule('complete-deckstring')?.replace, true);
  assert.equal(
    (rule('complete-deckstring') as { redraftGuard?: boolean } | undefined)?.redraftGuard,
    true,
    '完整开局码须过重抽守卫',
  );
  assert.equal(rule('sidecar-slots')?.replace, true);
  assert.equal(rule('contains-snapshot')?.replace, false);
  assert.equal(rule('partial-deckstring')?.replace, false);
});
