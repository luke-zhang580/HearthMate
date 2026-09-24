/**
 * r6-archive（IR2-D-05 / C2-11）：战绩页「归档概览」——`get-archive-summary` 自 D4 起零调用的死命令
 * 接上真实消费者（createMainApp + 假桥，真 index.html）。
 *
 * 锁住：
 *   · 渲染层真的调 `getArchiveSummary`（战绩分页拉到后），且按战绩版本号去重——改筛选 / 勾「含归档」
 *     不重拉，概览内容不变（概览只描述归档本身）；版本号变了（滚动归档 / 清除）才重拉；
 *   · 三种状态：没有归档整卡隐藏不占位；有归档出「归档对局 / 其中战棋 / 非战棋胜率 / 覆盖月份」四格与
 *     按月胜负（新 → 旧，只算非战棋）；只有战棋归档只出两格，按月区换成说明（英文单数走 `.one`）；
 *   · 拉取失败保留上一份、下次版本号变化时重试；只带 `total` / `months` 的旧形状按同口径补出派生字段；
 *   · 页顶口径说明（两种范围）都提到归档概览。
 *
 * 渲染层入口是页级单例：一个文件只建一次主窗，子用例按顺序推进。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { Event } from 'happy-dom';
import type { HTMLElement, HTMLInputElement, HTMLSelectElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, EN, fakeBridge, flush, ZH } from './fixtures/entry';
import type { AppState, ArchiveSummaryReply } from '../shared/contract/index.js';

interface MainAppModule {
  createMainApp(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

const bucket = (w: number, l: number, tied = 0) => ({ w, l, tied, total: w + l + tied });

const EMPTY: ArchiveSummaryReply = { total: 0, months: {}, nonBgTotal: 0, bgTotal: 0 };

/** 天梯两个月 + 2 局战棋：非战棋 3 胜 1 负 1 平 */
const MIXED: ArchiveSummaryReply = {
  total: 7,
  months: { '2025-12': bucket(1, 1, 1), '2026-01': bucket(2, 0) },
  nonBgTotal: 5,
  bgTotal: 2,
  firstMonth: '2025-12',
  lastMonth: '2026-01',
};

const BG_ONLY: ArchiveSummaryReply = { total: 3, months: {}, nonBgTotal: 0, bgTotal: 3 };

test('r6-archive：归档概览——真实调用与去重 / 无归档不占位 / 有归档 / 只有战棋 / 失败保留 / 旧形状', async (t) => {
  await withDom(hostBodyHtml('index'), async (ctx) => {
    const { document: doc } = ctx;
    let reply: unknown = EMPTY;
    let fail = false;
    let rev = 0;
    let lang: 'zh-CN' | 'en-US' = 'zh-CN';
    const frame = (): AppState =>
      ({
        ...baseState(),
        lang,
        i18n: lang === 'en-US' ? EN : ZH,
        matchesRevision: rev,
      }) as AppState;
    const bridge = fakeBridge<object>(frame());
    bridge.reply('getArchiveSummary', () =>
      fail ? Promise.reject(new Error('store busy')) : Promise.resolve(reply),
    );
    const mod = await importRenderer<MainAppModule>('app.js');
    const app = mod.createMainApp(bridge.api);
    await app.start();
    await flush();
    ctx.query<HTMLElement>('.nav-btn[data-tab="matches"]').click();
    app.render();

    /** 宿主推一帧新的战绩版本号（滚动归档 / 清除战绩之后就是这样），等拉取落地再渲染 */
    const bump = async (): Promise<void> => {
      rev += 1;
      bridge.push(frame());
      await flush();
      app.render();
    };
    const calls = (): number => bridge.argsOf('getArchiveSummary').length;
    const card = (): HTMLElement => ctx.byId('matches-archive');
    const tiles = (): [string, string][] =>
      [...doc.querySelectorAll('#matches-archive-overview .metric.mini')].map(
        (cell): [string, string] => [
          (cell.querySelector('.label')?.textContent ?? '').trim(),
          (cell.querySelector('.value')?.textContent ?? '').trim(),
        ],
      );
    const monthRows = (): [string, string][] =>
      [...doc.querySelectorAll('#matches-archive-months .bar-row')].map((row): [string, string] => [
        (row.querySelector('.bar-label')?.textContent ?? '').trim(),
        (row.querySelector('.bar-text')?.textContent ?? '').trim(),
      ]);
    const hidden = (id: string): boolean => ctx.byId(id).classList.contains('hidden');

    await t.test('没有归档：渲染层照样问过宿主（死命令有了消费者），整卡隐藏不占位', () => {
      assert.equal(calls(), 1, '战绩分页拉到后应当问一次归档概览');
      assert.deepEqual(bridge.argsOf('getArchiveSummary')[0], [], '这条命令不带参数');
      assert.ok(card().classList.contains('hidden'), '没有归档时不该出卡');
      assert.deepEqual(tiles(), []);
    });

    await t.test(
      '有归档：四格 + 按月胜负（新 → 旧，只算非战棋），战绩版本号变了才重拉',
      async () => {
        reply = MIXED;
        await bump();
        assert.equal(calls(), 2, '战绩版本号变了应当重拉');
        assert.equal(card().classList.contains('hidden'), false, '有归档时要出卡');
        assert.deepEqual(tiles(), [
          [ZH['matches.archive.games'], '7'],
          [ZH['matches.archive.bgGames'], '2'],
          [ZH['matches.archive.winrate'], '75%'],
          [
            ZH['matches.archive.months'],
            fill(ZH['matches.archive.monthRange']!, { from: '2025-12', to: '2026-01' }),
          ],
        ]);
        const winrate = doc.querySelectorAll('#matches-archive-overview .metric.mini .value')[2];
        assert.equal(
          winrate?.getAttribute('data-tip'),
          fill(ZH['matches.archive.winrateTip']!, { n: 5, w: 3, l: 1, tied: 1 }),
          '胜率格的提示写明非战棋局数与胜负平',
        );
        assert.deepEqual(monthRows(), [
          ['2026-01', fill(ZH['matches.barLine']!, { w: 2, l: 0, rate: 100 })],
          ['2025-12', fill(ZH['matches.barLine']!, { w: 1, l: 1, rate: 50 })],
        ]);
        assert.equal(hidden('matches-archive-months-block'), false);
        assert.ok(hidden('matches-archive-bgonly'), '有非战棋归档时不出「只有战棋」说明');
        assert.equal(
          (ctx.query('#matches-archive h2').textContent ?? '').trim(),
          ZH['matches.archive.title'],
        );
      },
    );

    await t.test(
      '不随筛选与「含归档」变：改筛选不重拉、内容不变；页顶口径说明提到归档概览',
      async () => {
        const before = {
          calls: calls(),
          tiles: tiles(),
          rows: monthRows(),
          pages: bridge.argsOf('getMatchPage').length,
        };
        const archived = ctx.byId<HTMLInputElement>('match-filter-archived');
        archived.checked = true;
        archived.dispatchEvent(new Event('change'));
        await flush();
        app.render();
        const pages = bridge.argsOf('getMatchPage');
        assert.ok(pages.length > before.pages, '勾「含归档」应当重拉战绩分页');
        assert.equal(
          (pages.at(-1)?.[0] as { includeArchived?: boolean } | undefined)?.includeArchived,
          true,
          '重拉的分页带「含归档」',
        );
        const scope = ctx.query('#matches-scope span[data-i18n]');
        assert.equal(scope.dataset.i18n, 'stats.archivedScopeHint');
        assert.ok(ZH['stats.archivedScopeHint']!.includes(ZH['matches.archive.title']!));
        assert.ok(ZH['stats.activeScopeHint']!.includes(ZH['matches.archive.title']!));
        assert.ok(EN['stats.archivedScopeHint']!.includes(EN['matches.archive.title']!));
        assert.ok(EN['stats.activeScopeHint']!.includes(EN['matches.archive.title']!));
        const result = ctx.byId<HTMLSelectElement>('match-filter-result');
        result.value = 'WON';
        result.dispatchEvent(new Event('change'));
        await flush();
        app.render();
        assert.equal(calls(), before.calls, '筛选 / 范围变化不该重拉归档概览');
        assert.deepEqual(tiles(), before.tiles, '概览不随筛选变');
        assert.deepEqual(monthRows(), before.rows);
        assert.equal(card().classList.contains('hidden'), false);
        // 复原筛选，后面的子用例从「不含归档、无筛选」出发
        archived.checked = false;
        archived.dispatchEvent(new Event('change'));
        result.value = '';
        result.dispatchEvent(new Event('change'));
        await flush();
        app.render();
        assert.equal(calls(), before.calls);
      },
    );

    await t.test('拉取失败保留上一份，下一次版本号变化时重试', async () => {
      fail = true;
      await bump();
      const failedCalls = calls();
      assert.equal(card().classList.contains('hidden'), false, '失败不该把卡片清掉');
      assert.equal(tiles()[0]?.[1], '7', '失败时保留上一份');
      fail = false;
      reply = { ...MIXED, total: 8, bgTotal: 3 };
      await bump();
      assert.equal(calls(), failedCalls + 1, '下一次版本号变化要重试');
      assert.equal(tiles()[0]?.[1], '8');
      assert.equal(tiles()[1]?.[1], '3');
    });

    await t.test('只有战棋归档：只出两格，按月区换成说明；英文单数走 .one', async () => {
      reply = BG_ONLY;
      await bump();
      assert.equal(card().classList.contains('hidden'), false, '只有战棋归档也要出卡');
      assert.deepEqual(tiles(), [
        [ZH['matches.archive.games'], '3'],
        [ZH['matches.archive.bgGames'], '3'],
      ]);
      assert.ok(hidden('matches-archive-months-block'), '没有非战棋局时不出按月胜负');
      assert.deepEqual(monthRows(), [], '上一份的月份行要清掉');
      assert.equal(hidden('matches-archive-bgonly'), false);
      assert.equal(
        ctx.byId('matches-archive-bgonly').textContent,
        fill(ZH['matches.archive.bgOnly']!, { n: 3 }),
      );

      lang = 'en-US';
      reply = { total: 1, months: {}, nonBgTotal: 0, bgTotal: 1 } satisfies ArchiveSummaryReply;
      await bump();
      assert.deepEqual(tiles(), [
        [EN['matches.archive.games'], '1'],
        [EN['matches.archive.bgGames'], '1'],
      ]);
      assert.equal(
        ctx.byId('matches-archive-bgonly').textContent,
        fill(EN['matches.archive.bgOnly.one']!, { n: 1 }),
      );
      lang = 'zh-CN';
    });

    await t.test('旧形状（只有 total / months）按同口径补出；单月范围只写一次', async () => {
      reply = { total: 4, months: { '2026-02': bucket(1, 1) } };
      await bump();
      assert.deepEqual(tiles(), [
        [ZH['matches.archive.games'], '4'],
        [ZH['matches.archive.bgGames'], '2'],
        [ZH['matches.archive.winrate'], '50%'],
        [ZH['matches.archive.months'], '2026-02'],
      ]);
      assert.deepEqual(monthRows(), [
        ['2026-02', fill(ZH['matches.barLine']!, { w: 1, l: 1, rate: 50 })],
      ]);
      // 形状不对的回包不进渲染：保留上一份
      reply = { months: {} };
      await bump();
      assert.equal(tiles()[0]?.[1], '4');
    });

    await t.test('归档清空后（total = 0）整卡重新隐藏', async () => {
      reply = EMPTY;
      await bump();
      assert.ok(card().classList.contains('hidden'));
      assert.deepEqual(tiles(), []);
      assert.deepEqual(monthRows(), []);
    });

    await t.test(
      'IR2-H-05：战绩页签不可见时版本号变化只标脏，不拉分页 / 汇总；切回战绩页补拉一次',
      async () => {
        const counts = (): { pages: number; summaries: number } => ({
          pages: bridge.argsOf('getMatchPage').length,
          summaries: bridge.argsOf('getMatchSummary').length,
        });
        ctx.query<HTMLElement>('.nav-btn[data-tab="status"]').click();
        await flush();
        app.render();
        const before = counts();
        await bump();
        await bump();
        assert.deepEqual(
          counts(),
          before,
          '页签不可见：两次版本号变化都不拉（旧实现各拉一整页 + 汇总 + 矩阵）',
        );
        ctx.query<HTMLElement>('.nav-btn[data-tab="matches"]').click();
        await flush();
        app.render();
        const after = counts();
        assert.equal(after.pages, before.pages + 1, '切回战绩页补拉一次（只一次）');
        assert.ok(after.summaries > before.summaries, '汇总跟着补');
      },
    );

    // 战绩摘要等拉取是异步的：关窗前让它们落地，免得回调打到已销毁的文档上
    await flush();
  });
});
