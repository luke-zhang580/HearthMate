import test from 'node:test';
import assert from 'node:assert/strict';
import { DecksLogParser } from '../hs/decksLog';

const D = (s: string) => `I 12:00:00.0000000 ${s}`;
const CODE = 'AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==';

test('LIBRARY 模式产出 trigger:library，不走 queue/edit', () => {
  const p = new DecksLogParser();
  const libs: string[] = [];
  p.onLibrary = (b) => libs.push(b.name);
  p.handleLine(D('Deck Contents Received:'));
  p.handleLine(D('### 收藏甲'));
  p.handleLine(D('# Deck ID: 1'));
  p.handleLine(D(CODE));
  p.handleLine(D('### 收藏乙'));
  p.handleLine(D('# Deck ID: 2'));
  p.handleLine(D(CODE));
  assert.deepEqual(libs, ['收藏甲', '收藏乙']);
  assert.equal(p.lastLibrary?.trigger, 'library');
  assert.equal(p.lastLibrary?.name, '收藏乙');
  assert.equal(p.lastQueued, undefined);
  assert.equal(p.lastEdited, undefined);
});

test('reset 标记 queued stale，保留 lastQueued.seq，清 lastEdited', () => {
  const p = new DecksLogParser();
  p.handleLine(D('Finding Game With Deck:'));
  p.handleLine(D('### 排队'));
  p.handleLine(D('# Deck ID: 8'));
  p.handleLine(D(CODE));
  p.handleLine(D('Finished Editing Deck:'));
  p.handleLine(D('### 编辑'));
  p.handleLine(D('# Deck ID: 9'));
  p.handleLine(D(CODE));
  const seq = p.lastQueued!.seq;
  p.reset();
  assert.equal(p.lastQueued?.seq, seq);
  assert.equal(p.bindableQueued == null, true);
  assert.equal(p.lastEdited, undefined);
  p.handleLine(D('Finding Game With Deck:'));
  p.handleLine(D('### 新排队'));
  p.handleLine(D('# Deck ID: 10'));
  p.handleLine(D(CODE));
  assert.equal(p.bindableQueued?.name, '新排队');
  assert.ok((p.bindableQueued?.seq ?? 0) > seq);
});

test('L-13 带 BOM 的首行仍能识别触发行', () => {
  const p = new DecksLogParser();
  p.handleLine('\uFEFF' + D('Finding Game With Deck:'));
  p.handleLine(D('### 排队'));
  p.handleLine(D('# Deck ID: 8'));
  p.handleLine(D(CODE));
  assert.equal(p.bindableQueued?.name, '排队');
});

test('Starting Arena Game 标记 queueKind=arena，构筑排队为 constructed', () => {
  const p = new DecksLogParser();
  p.handleLine(D('Finding Game With Deck:'));
  p.handleLine(D('### 构筑'));
  p.handleLine(D('# Deck ID: 1'));
  p.handleLine(D(CODE));
  assert.equal(p.lastQueued?.queueKind, 'constructed');
  p.handleLine(D('Starting Arena Game With Deck:'));
  p.handleLine(D('### '));
  p.handleLine(D('# Deck ID: 1000000003'));
  p.handleLine(D(CODE));
  assert.equal(p.lastQueued?.queueKind, 'arena');
  assert.equal(p.lastQueued?.deckId, '1000000003');
});
