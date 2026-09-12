const fs = require('fs'), os = require('os'), path = require('path');
const { ArenaStore } = require(process.cwd() + '/.test-dist/main/arenaStore.js');
const { applyMemoryArenaDeck, createArenaMemoryDeckApplyState } = require(process.cwd() + '/.test-dist/main/memoryReader.js');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-repro-'));
const sum = (r) => (r?.deck ?? []).reduce((n, d) => n + d.count, 0);
const ids = (n, p) => Array.from({ length: n }, (_, i) => ({ cardId: `${p}${i}`, count: 1 }));

// 场景 1：Decks.log 重放——重抽前的开局码在重抽后到达（catch-up 顺序 Arena.log → Decks.log）
{
  const s = new ArenaStore(path.join(dir, 'a1.json'), { persistDebounceMs: 0 });
  s.beginRun('draft:1', 100);
  const A = ids(30, 'A');            // 重抽前牌组
  s.applyAuthoritativeSlots(A);
  s.beginRedraft();
  const B = [...A.slice(5), ...ids(5, 'N')];  // 换掉 5 张
  s.beginContains(); for (const c of B) s.addContains(c.cardId); s.finishContains();
  console.log('S1 重抽后 deck =', sum(s.current()), 'redrafting =', s.current().redrafting);
  s.applyQueuedArenaDeck('1', A);    // 旧开局码 A 晚到（重放 / 卡库晚就绪后冲刷）
  console.log('S1 旧开局码合并后 deck =', sum(s.current()), '含已换掉的 A0:', s.current().deck.some(d => d.cardId === 'A0'), 'picks =', s.current().picks.length);
  s.dispose();
}
// 场景 2：新轮次收到一帧陈旧侧车快照（上一轮 30 张），非重抽合并后无法自愈
{
  const s = new ArenaStore(path.join(dir, 'a2.json'), { persistDebounceMs: 0 });
  s.beginRun('draft:old', 100);
  s.applyAuthoritativeSlots(ids(30, 'O'));
  s.markDone('NO_ACTIVE_DRAFT');
  s.beginRun('draft:new', 200);
  s.setCurrentMode('normal');
  const st = createArenaMemoryDeckApplyState();
  applyMemoryArenaDeck({ store: s, mem: { arenaDecks: { draft: ids(30, 'O') }, scene: 10 }, state: st, now: 1 }); // 陈旧帧
  console.log('S2 新轮吃到陈旧帧后 deck =', sum(s.current()));
  s.addPick('P0', 'p0', 300);
  applyMemoryArenaDeck({ store: s, mem: { arenaDecks: { draft: [{ cardId: 'P0', count: 1 }] }, scene: 10 }, state: st, now: 2 }); // 正确帧
  console.log('S2 正确帧到达后 deck =', sum(s.current()), 'picks =', s.current().picks.length, '(期望 1)');
  s.dispose();
}
// 场景 3（对照）：父提交语义下场景 2 会被下一帧整表替换自愈——这里只打印当前行为
fs.rmSync(dir, { recursive: true, force: true });
