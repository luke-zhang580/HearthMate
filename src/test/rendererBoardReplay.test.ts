/**
 * 战绩明细行「逐回合复盘」（WP-4E / F1-10，`appMatches/boardReplay.ts`）的 DOM 行为。
 *
 * 数据由主进程 `get-match-replay` 给出（本机 Power.log 片段经 hm-core 重放）；这里锁住：
 *   · 点开合按钮才发一次 IPC，入参是战绩键原文；
 *   · 就绪后按快照渲染（构筑两列 / 战棋一列）、上一步 / 下一步 / 下拉跳转、文字战报整段显示；
 *   · 没有片段 / 片段损坏走 role=alert 的失败文案；
 *   · 收起后到达的回包丢弃，不把复盘区又画回来。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

interface BoardReplayModule {
  makeBoardReplayButton(recordKey: string): HTMLElement;
  toggleBoardReplay(recordKey: string): Promise<void>;
  renderBoardReplaySection(recordKey: string): HTMLElement | null;
  replayTurnLabel(turn: unknown): string;
  replayHeroText(side: unknown): string;
  replayCardText(card: unknown): string;
}

interface StateModule {
  setHost(h: Record<string, unknown>): void;
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

/** 断言用到的几条模板给真值，其余回显键名 */
const TEMPLATES: Record<string, string> = {
  'matches.replayReport.turnMe': '第 {round} 回合 · 我方',
  'matches.replayReport.turnOpp': '第 {round} 回合 · 对手',
  'matches.replayReport.bgRound': '第 {round} 轮',
  'matches.boardReplay.stats': '生命 {hp}｜手牌 {hand}｜牌库 {deck}｜法力 {mana}',
};
const I18N = new Proxy({} as Record<string, string>, {
  get: (_t, k: string) => TEMPLATES[k] ?? k,
});

const side = (patch: Record<string, unknown> = {}): Record<string, unknown> => ({
  hand: 4,
  deck: 25,
  board: [],
  played: [],
  ...patch,
});

function constructedVm(): Record<string, unknown> {
  return {
    bgMode: false,
    lines: 100,
    result: 'WON',
    turns: [
      {
        turn: 1,
        round: 1,
        side: 'opp',
        me: side({ heroHp: 30 }),
        opp: side({ heroHp: 30, played: [{ cardId: 'CS2_231', name: '小精灵' }] }),
      },
      {
        turn: 2,
        round: 1,
        side: 'me',
        me: side({
          heroHp: 28,
          heroArmor: 2,
          manaMax: 1,
          board: [{ cardId: 'CS2_168', name: '鱼人袭击者', atk: 2, health: 1 }],
          played: [{ cardId: 'CS2_168', name: '鱼人袭击者' }],
        }),
        opp: side({ heroHp: 30 }),
      },
    ],
    report: ['第 1 回合 · 对手', '  打出：小精灵', '结果：胜利'],
  };
}

async function setup(api: Record<string, unknown>): Promise<BoardReplayModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({ i18n: I18N, lang: 'zh-CN', settings: {}, hs: {}, game: {} }));
  const state = await importRenderer<StateModule>('appMatches/state.js');
  state.setHost({ api });
  return importRenderer<BoardReplayModule>('appMatches/boardReplay.js');
}

/** 明细行骨架：`tr.match-detail-row[data-match-key] > td.match-detail > .btn-row` */
function detailRow(key: string): string {
  return `<table><tbody><tr class="match-detail-row" data-match-key="${key}"><td class="match-detail"><div class="btn-row"></div></td></tr></tbody></table>`;
}

const tick = async (n = 5): Promise<void> => {
  for (let i = 0; i < n; i += 1) await Promise.resolve();
};

test('逐回合复盘：点开发一次 IPC，就绪后按快照渲染、步进与下拉跳转，文字战报整段显示', async () => {
  const key = 'source:board-replay-ready';
  await withDom(detailRow(key), async ({ document: doc }) => {
    const calls: string[] = [];
    const mod = await setup({
      getMatchReplay: (k: string) => {
        calls.push(k);
        return Promise.resolve({ ok: true, error: null, replay: constructedVm() });
      },
    });
    const btn = mod.makeBoardReplayButton(key);
    doc.querySelector('.btn-row')!.append(btn);
    assert.equal(btn.getAttribute('aria-expanded'), 'false');
    btn.click();
    assert.ok(doc.querySelector('.match-board-replay'), '点开立刻出加载态');
    await tick();
    assert.deepEqual(calls, [key], '战绩键原文传给主进程，只发一次');
    assert.equal(btn.getAttribute('aria-expanded'), 'true');
    assert.equal(btn.querySelector('span')?.textContent, 'matches.boardReplay.close');

    const section = doc.querySelector('.match-board-replay')!;
    const jump = section.querySelector('select[data-board-replay="jump"]') as unknown as {
      value: string;
      options: { textContent: string }[];
      dispatchEvent(e: unknown): void;
    };
    assert.deepEqual(
      [...jump.options].map((o) => o.textContent),
      ['第 1 回合 · 对手', '第 1 回合 · 我方'],
    );
    const cols = [...section.querySelectorAll('.match-board-replay-side')];
    assert.equal(cols.length, 2, '构筑：我方 / 对手两列');
    assert.equal(
      cols[1]!.querySelector('.match-board-replay-stat')?.textContent,
      '生命 30｜手牌 4｜牌库 25｜法力 ?',
    );
    assert.equal(
      section.querySelector('.match-replay-report')?.textContent,
      '第 1 回合 · 对手\n  打出：小精灵\n结果：胜利',
    );
    const prev = () =>
      doc.querySelector('[data-board-replay="prev"]') as unknown as HTMLElement & {
        disabled: boolean;
      };
    const next = () =>
      doc.querySelector('[data-board-replay="next"]') as unknown as HTMLElement & {
        disabled: boolean;
      };
    assert.equal(prev().disabled, true, '第一个快照没有上一步');

    next().click();
    const mine = [...doc.querySelectorAll('.match-board-replay-side')][0]!;
    assert.equal(
      mine.querySelector('.match-board-replay-stat')?.textContent,
      '生命 28+2｜手牌 4｜牌库 25｜法力 1',
    );
    assert.match(mine.textContent ?? '', /鱼人袭击者 2\/1/, '场面带身材');
    assert.equal(next().disabled, true, '最后一个快照没有下一步');
    assert.equal(prev().disabled, false);

    // 收起：复盘区摘掉、按钮文案复原
    btn.click();
    await tick();
    assert.equal(doc.querySelector('.match-board-replay'), null);
    assert.equal(btn.getAttribute('aria-expanded'), 'false');
    assert.equal(mod.renderBoardReplaySection(key), null);
  });
});

test('逐回合复盘：没有片段 / 片段损坏走失败文案（role=alert）；战棋快照一列', async () => {
  const missing = 'source:board-replay-missing';
  const bg = 'source:board-replay-bg';
  await withDom(detailRow(missing) + detailRow(bg), async ({ document: doc }) => {
    const mod = await setup({
      getMatchReplay: (k: string) =>
        Promise.resolve(
          k === missing
            ? { ok: false, error: 'notfound' }
            : {
                ok: true,
                error: null,
                replay: {
                  bgMode: true,
                  lines: 10,
                  bgPlace: 4,
                  report: [],
                  turns: [
                    {
                      turn: 2,
                      round: 1,
                      side: 'me',
                      me: side(),
                      opp: side(),
                      bg: { health: 30, techLevel: 2, place: 3, board: [], opponent: '雷诺' },
                    },
                  ],
                },
              },
        ),
    });
    await mod.toggleBoardReplay(missing);
    const alert = doc.querySelector('.match-board-replay [role="alert"]');
    assert.equal(alert?.textContent, 'matches.boardReplay.notFound');

    await mod.toggleBoardReplay(bg);
    const sections = [...doc.querySelectorAll('.match-board-replay')];
    assert.equal(sections.length, 2);
    const bgSection = sections[1]!;
    assert.equal(bgSection.querySelectorAll('.match-board-replay-side').length, 1, '战棋一列');
    const opt = bgSection.querySelector('select[data-board-replay="jump"] option');
    assert.equal(opt?.textContent, '第 1 轮');
    assert.match(bgSection.textContent ?? '', /matches\.replayReport\.boardEmpty/, '空阵容给占位');
  });
});

test('逐回合复盘：收起后才到的回包丢弃，不把复盘区画回来', async () => {
  const key = 'source:board-replay-late';
  await withDom(detailRow(key), async ({ document: doc }) => {
    let resolve!: (v: unknown) => void;
    const mod = await setup({
      getMatchReplay: () => new Promise((r) => (resolve = r)),
    });
    const pending = mod.toggleBoardReplay(key);
    assert.ok(doc.querySelector('.match-board-replay'), '加载态');
    await mod.toggleBoardReplay(key);
    assert.equal(doc.querySelector('.match-board-replay'), null);
    resolve({ ok: true, error: null, replay: constructedVm() });
    await pending;
    assert.equal(doc.querySelector('.match-board-replay'), null, '收起后的回包不渲染');
  });
});

test('逐回合复盘：展示小函数（英雄血甲、随从身材、名字缺省回落 cardId）', async () => {
  await withDom('<div></div>', async () => {
    const mod = await setup({});
    assert.equal(mod.replayHeroText({ heroHp: 24, hand: 0, deck: 0, board: [], played: [] }), '24');
    assert.equal(
      mod.replayHeroText({ heroHp: 24, heroArmor: 5, hand: 0, deck: 0, board: [], played: [] }),
      '24+5',
    );
    assert.equal(mod.replayHeroText({ hand: 0, deck: 0, board: [], played: [] }), '?');
    assert.equal(mod.replayCardText({ cardId: 'X', name: '甲', atk: 3, health: 2 }), '甲 3/2');
    assert.equal(mod.replayCardText({ cardId: 'X', name: '' }), 'X');
  });
});
