/**
 * 卡组库列表渲染的行为测试（docs/12 §5.2 Q3：把 `[LOCK]` 正则锁换成 DOM 断言）。
 *
 * 覆盖 renderDeckLib 的四种形态（骨架 / 空态 / 列表 / 加载失败）、职业 tile 的取值口径、
 * 战绩三态（加载中 `.skel` / 失败 + 重试 / 有数），以及 U8 改口径后的
 * 「按卡组名 + 卡组码取统计」这条 IPC 入参。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

type Doc = DomContext['document'];

interface DeckLibModule {
  initAppDeckLib(host: Record<string, unknown>): void;
  renderDeckLib(): void;
  reloadDeckLib(opts?: { force?: boolean }): Promise<void>;
  deckLibLoadState(): string;
}

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

/** 只给会被断言到的几个模板真值，其余回显键名 */
const I18N = new Proxy({} as Record<string, string>, {
  get: (_t, k: string) =>
    k === 'arena.record'
      ? '{w}-{l}'
      : k === 'cloud.wr'
        ? '{n}%'
        : k === 'state.sampleN'
          ? '样本 {n}'
          : k,
});

interface Harness {
  decks: Record<string, unknown>[];
  /** deckLibList 是否拒绝 */
  fail: boolean;
  statsCalls: { code: string; name?: string }[];
  /** 未决的 getDeckStats：测试自己决定什么时候回包（在途 = 骨架态） */
  statsResolvers: ((res: unknown) => void)[];
}

async function setupDeckLib(doc: Doc, h: Harness): Promise<DeckLibModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    i18n: I18N,
    lang: 'zh-CN',
    settings: {},
    hs: {},
    game: {},
    matchesRevision: 1,
  }));
  const mod = await importRenderer<DeckLibModule>('appDeckLib.js', { fresh: true });
  mod.initAppDeckLib({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      deckLibList: () => (h.fail ? Promise.reject(new Error('boom')) : Promise.resolve(h.decks)),
      getDeckStats: (code: string, name?: string) => {
        h.statsCalls.push({ code, name });
        // 在途 = 骨架态；什么时候回包由用例自己决定
        return new Promise((resolve) => h.statsResolvers.push(resolve as (r: unknown) => void));
      },
      analyzeDeck: () => Promise.resolve(null),
    },
    scheduleRender: () => {},
    syncActionButtons: () => {},
  });
  return mod;
}

const deck = (patch: Record<string, unknown> = {}): Record<string, unknown> => ({
  id: 'd1',
  name: '快攻猎',
  code: 'AAECAR8=',
  klass: 'HUNTER',
  tags: [],
  notes: '',
  createdAt: 1,
  updatedAt: 1,
  ...patch,
});

const items = (doc: Doc): HTMLElement[] =>
  [...doc.querySelectorAll('#decklib-list .decklib-item')] as HTMLElement[];

test('renderDeckLib：首次加载出 3 条骨架行，不闪空态', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    // 拉取在途：onStart 已经把状态置 loading，缓存还空
    let resolveList!: (v: Record<string, unknown>[]) => void;
    mod.initAppDeckLib({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        deckLibList: () => new Promise((r) => (resolveList = r)),
        getDeckStats: () => new Promise(() => {}),
        analyzeDeck: () => Promise.resolve(null),
      },
      scheduleRender: () => {},
      syncActionButtons: () => {},
    });
    const pending = mod.reloadDeckLib({ force: true });
    mod.renderDeckLib();
    assert.equal(doc.querySelectorAll('#decklib-list .skel-row').length, 3);
    assert.equal(
      doc.getElementById('decklib-empty')!.classList.contains('hidden'),
      true,
      '骨架期间不得同时显示空态',
    );
    resolveList([]);
    await pending;
  });
});

test('renderDeckLib：拉回空列表 → 空态；有卡组 → 列表，职业 tile 取 data-klass 大写', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);

    await mod.reloadDeckLib({ force: true });
    assert.equal(items(doc).length, 0);
    assert.equal(doc.getElementById('decklib-empty')!.classList.contains('hidden'), false);

    h.decks = [
      deck(),
      deck({ id: 'd2', name: '奇迹贼', klass: 'rogue' }),
      deck({ id: 'd3', name: '无职业', klass: undefined }),
    ];
    await mod.reloadDeckLib({ force: true });
    const rows = items(doc);
    assert.equal(rows.length, 3);
    assert.equal(doc.getElementById('decklib-empty')!.classList.contains('hidden'), true);
    // 列表按加入顺序倒序（最新在前）
    assert.deepEqual(
      rows.map((r) => r.querySelector('.decklib-name')!.textContent),
      ['无职业', '奇迹贼', '快攻猎'],
    );
    assert.deepEqual(
      rows.map((r) => (r.querySelector('.decklib-klass-bar') as HTMLElement).dataset.klass),
      ['NEUTRAL', 'ROGUE', 'HUNTER'],
      '职业色一律走 [data-klass] 且大写；缺职业按中立',
    );
  });
});

test('renderDeckLib：战绩三态——在途出 .skel，有数出 W-L 胶囊', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [deck()], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    await mod.reloadDeckLib({ force: true });

    const rec = () => items(doc)[0]!.querySelector('.decklib-record') as HTMLElement;
    assert.ok(rec().querySelector('.skel'), '统计在途时应当是骨架条');
    // U8：取统计要连卡组名一起带上，否则改一张牌统计归零
    assert.deepEqual(h.statsCalls.at(-1), { code: 'AAECAR8=', name: '快攻猎' });

    h.statsResolvers.pop()!({
      ok: true,
      stats: {
        scope: 'active',
        activeLimit: 2000,
        listKey: 'k',
        w: 7,
        l: 3,
        tied: 0,
        total: 10,
        rate: 70,
        byOpp: {},
        byNameCount: 0,
      },
    });
    await new Promise((r) => setTimeout(r, 10));
    mod.renderDeckLib();
    assert.ok(rec().querySelector('.pill'), '有数时应当是 W-L 胶囊');
    assert.match(rec().textContent ?? '', /7-3/);
    // 样本 <200：叠「样本 n」标记，数值本身不变灰（§3.6）
    assert.ok(rec().querySelector('.shape.pre.sample'));
  });
});

test('renderDeckLib：单套卡组的统计失败会被记住，行上给「统计失败」+ 重试，不再空转重发', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [deck()], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    await mod.reloadDeckLib({ force: true });
    assert.equal(h.statsCalls.length, 1);

    h.statsResolvers.pop()!({ ok: false, error: 'boom' });
    await new Promise((r) => setTimeout(r, 10));
    mod.renderDeckLib();

    const rec = items(doc)[0]!.querySelector('.decklib-record') as HTMLElement;
    assert.match(rec.textContent ?? '', /state\.statsFailed/, '失败态要有文案，不能只剩空白');
    assert.ok(rec.querySelector('button'), '失败态必须给重试按钮');
    // 失败已记住：同一修订内不再自动重发（否则每帧一次 IPC）
    mod.renderDeckLib();
    assert.equal(h.statsCalls.length, 1, '失败没被记住，又发了一次');
  });
});

test('renderDeckLib：拉取失败进 error 态并露出重试按钮', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [], fail: true, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    await mod.reloadDeckLib({ force: true });
    assert.equal(mod.deckLibLoadState(), 'error');
    assert.equal(
      doc.getElementById('btn-decklib-retry')!.classList.contains('hidden'),
      false,
      '加载失败必须露出重试入口',
    );
  });
});

test('renderDeckLib：指纹未变时不重建（节点同一性）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [deck()], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    await mod.reloadDeckLib({ force: true });
    const before = items(doc)[0]!;
    mod.renderDeckLib();
    assert.equal(items(doc)[0], before, '指纹未变还重建了整表');
  });
});

test('renderDeckLib：四个次级动作收进 i-more 菜单，主操作保持直出', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [deck()], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    await mod.reloadDeckLib({ force: true });

    const actions = items(doc)[0]!.querySelector('.decklib-actions') as HTMLElement;
    assert.equal(actions.querySelectorAll(':scope > button').length, 1, '顶层只应保留「使用」');
    assert.equal(actions.querySelectorAll('.decklib-more > summary use[href="#i-more"]').length, 1);
    assert.equal(actions.querySelectorAll('.decklib-more > .menu > .item').length, 4);
    assert.equal(actions.querySelectorAll('.decklib-more > .menu > .item use').length, 4);
  });
});

test('D2-30 #2：条目改单行——「使用」+「更多」并入头行，标签 / 备注不再单独占行、折进名称 tip', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = {
      decks: [deck({ tags: ['天梯', '标准'], notes: '后手留寒冰箭' })],
      fail: false,
      statsCalls: [],
      statsResolvers: [],
    };
    const mod = await setupDeckLib(doc, h);
    await mod.reloadDeckLib({ force: true });

    const item = items(doc)[0]!;
    const head = item.querySelector('.decklib-head') as HTMLElement;
    assert.ok(head, '缺 .decklib-head');
    // 「使用」+「更多」现在是头行本身的子节点（而不是 body 的另一行）
    assert.ok(
      head.querySelector(':scope > .decklib-actions'),
      'D2-30 #2：.decklib-actions 应该并入 .decklib-head，形成单行',
    );
    // 标签 / 备注不再渲染成独立元素
    assert.equal(item.querySelector('.decklib-tags'), null, '标签不该再单独占一行');
    assert.equal(item.querySelector('.decklib-notes'), null, '备注不该再单独占一行');
    // 折进名称的 tooltip
    const nameEl = item.querySelector('.decklib-name') as HTMLElement;
    const tip = nameEl.getAttribute('data-tip') ?? '';
    assert.match(tip, /天梯/);
    assert.match(tip, /标准/);
    assert.match(tip, /后手留寒冰箭/);
  });
});

test('#decklib-nav：点击锚点会滚动目标并切换当前区高亮；避让量按页头是否 sticky 定（IR-E2-10）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [], fail: false, statsCalls: [], statsResolvers: [] };
    await setupDeckLib(doc, h);
    const target = doc.getElementById('decklib-form') as unknown as HTMLElement & {
      scrollIntoView(options?: unknown): void;
    };
    let scrollOptions: unknown;
    target.scrollIntoView = (options?: unknown) => {
      scrollOptions = options;
    };

    const button = doc.querySelector(
      '#decklib-nav [data-anchor="decklib-form"]',
    ) as unknown as HTMLElement;
    const head = doc.querySelector('#tab-decklib .page-head') as unknown as HTMLElement;

    // 页头仍 sticky（≥640 宽常态）：避让 56+16=72px，不再是硬编码的裸 72
    head.style.position = 'sticky';
    button.click();
    assert.deepEqual(scrollOptions, { behavior: 'smooth', block: 'start' });
    assert.ok(button.classList.contains('active'));
    assert.equal(button.getAttribute('aria-current'), 'true');
    assert.equal(target.style.scrollMarginTop, '72px');

    // 页头已改 position:relative（≤640 宽，§2.3）：只留 16px 呼吸位
    head.style.position = 'relative';
    button.click();
    assert.equal(target.style.scrollMarginTop, '16px', 'IR-E2-10：窄宽下不该还避让 72px');
  });
});

test('D1-16：卡库未就绪时的分析结果不跨卡库代次命中——卡库就绪后重新分析', async () => {
  await withDom('<div></div>', async () => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const state = {
      i18n: {},
      lang: 'zh-CN',
      settings: {},
      hs: {},
      game: {},
      cardsDb: { status: 'downloading', locale: 'zhCN', count: 0 },
    };
    ctx.initSharedState(() => state);
    const mod = await importRenderer<{
      hasDeckAnalysis(code: string): boolean;
      peekDeckAnalysis(code: string): unknown;
      rememberDeckAnalysis(code: string, value: unknown): void;
    }>('appDeckLib.js', { fresh: true });
    const empty = {
      curve: [0, 0, 0, 0, 0, 0, 0, 0],
      types: { minion: 0, spell: 0, weapon: 0, location: 0 },
      rarity: { common: 0, rare: 0, epic: 0, legendary: 0 },
      dust: 0,
      runes: { blood: 0, frost: 0, unholy: 0 },
      unknownCards: 30,
    };
    mod.rememberDeckAnalysis('AAE', empty);
    assert.equal(mod.hasDeckAnalysis('AAE'), true, '同一卡库代次内照常命中，不每帧重发');
    state.cardsDb = { status: 'ready', locale: 'zhCN', count: 36022 };
    assert.equal(
      mod.hasDeckAnalysis('AAE'),
      false,
      '卡库就绪后空库分析（尘 0、无符文）不得继续命中',
    );
    assert.equal(mod.peekDeckAnalysis('AAE'), undefined);
  });
});

test('D2-20：「本套对阵」没有卡组 / 没有对局时给空态 note，不只剩一个标题', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = (await setupDeckLib(doc, h)) as DeckLibModule & {
      renderDeckMatchup(deck: Record<string, unknown>): void;
    };
    const host = doc.getElementById('deck-matchup') as unknown as HTMLElement;
    mod.renderDeckMatchup({ name: '', cards: [] });
    assert.ok(host.querySelector('.note'), '无卡组码时应给空态 note');
    assert.match(host.textContent, /deck\.matchupEmpty/);

    mod.renderDeckMatchup({ name: '快攻猎', code: 'AAECAR8=', cards: [] });
    assert.equal(host.querySelector('.note'), null, '统计在途时不抢先给「无数据」');
    h.statsResolvers[0]!({
      ok: true,
      stats: { byOpp: {}, total: 0, w: 0, l: 0, tied: 0, rate: 0, byNameCount: 0 },
    });
    await new Promise((r) => setTimeout(r, 0));
    mod.renderDeckMatchup({ name: '快攻猎', code: 'AAECAR8=', cards: [] });
    assert.ok(host.querySelector('.note'), '本套还没有对局时应给空态 note');
  });
});

test('卡组分析：卡库查不到的牌（unknownCards）在分析面板里明示，数字偏少不再静默（IR-G1c-11）', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const h: Harness = { decks: [deck()], fail: false, statsCalls: [], statsResolvers: [] };
    const mod = await setupDeckLib(doc, h);
    const analysis = {
      curve: [0, 2, 4, 6, 4, 2, 1, 1],
      types: { minion: 14, spell: 12, weapon: 2, location: 0 },
      rarity: { common: 10, rare: 10, epic: 4, legendary: 4 },
      dust: 4800,
      runes: { blood: 0, frost: 0, unholy: 0 },
      unknownCards: 2,
    };
    mod.initAppDeckLib({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        deckLibList: () => Promise.resolve(h.decks),
        getDeckStats: () => new Promise(() => {}),
        analyzeDeck: () => Promise.resolve(analysis),
      },
      scheduleRender: () => {},
      syncActionButtons: () => {},
    });
    await mod.reloadDeckLib({ force: true });
    const btn = doc.querySelector(
      '#decklib-list .decklib-item button[aria-label="decklib.analyze"]',
    ) as unknown as { click(): void } | null;
    assert.ok(btn, '前置：卡组行有「分析」按钮');
    btn!.click();
    for (let i = 0; i < 10 && !doc.querySelector('.deck-analysis'); i += 1) {
      await new Promise((r) => setTimeout(r, 5));
    }
    const panel = doc.querySelector('.deck-analysis');
    assert.ok(panel, '分析面板展开了');
    const warn = panel!.querySelector('.note.warn');
    assert.ok(warn, '有未识别牌时出一条警示');
    assert.ok(warn!.textContent!.includes('analysis.unknownCards'));
  });
});

/**
 * IR2-H-02：matchesRevision 变了（每局落库）卡组库照旧显示数字（不回骨架条、不重建），后台逐套重取；
 * 回包与旧值相同的不触发重建，数字真变了的那一套才让整表重建一次。
 * 旧实现：版本号一变清空统计 → 整表回骨架 → 每个回包各清一次指纹 → 反复整表重建。
 */
test('IR2-H-02：版本号变化后卡组库显示旧值，只在数字真变了时重建一次', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const live: Record<string, unknown> = {
      i18n: I18N,
      lang: 'zh-CN',
      settings: {},
      hs: {},
      game: {},
      matchesRevision: 1,
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => live);
    const mod = await importRenderer<DeckLibModule>('appDeckLib.js', { fresh: true });
    const calls: { code: string; resolve: (r: unknown) => void }[] = [];
    mod.initAppDeckLib({
      $: (sel: string) => doc.querySelector(sel),
      api: {
        deckLibList: () =>
          Promise.resolve([
            deck(),
            deck({ id: 'd2', name: '奇迹贼', code: 'AAECAaIH', klass: 'ROGUE' }),
            deck({ id: 'd3', name: '控制法', code: 'AAECAf0E', klass: 'MAGE' }),
          ]),
        getDeckStats: (code: string) =>
          new Promise((resolve) => calls.push({ code, resolve: resolve as (r: unknown) => void })),
        analyzeDeck: () => Promise.resolve(null),
      },
      scheduleRender: () => {},
      syncActionButtons: () => {},
    });
    const stats = (w: number): unknown => ({
      ok: true,
      error: null,
      stats: {
        scope: 'active',
        activeLimit: 2000,
        listKey: 'k',
        w,
        l: 1,
        tied: 0,
        total: w + 1,
        rate: 50,
        byOpp: {},
        byNameCount: 0,
      },
    });
    const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 10));
    const sameNodes = (a: HTMLElement[], b: HTMLElement[]): boolean =>
      a.length === b.length && a.every((el, i) => el === b[i]);

    await mod.reloadDeckLib({ force: true });
    assert.equal(calls.length, 3, '三套卡组各取一次');
    for (const c of calls.splice(0)) c.resolve(stats(5));
    await settle();
    mod.renderDeckLib();
    const before = items(doc);
    assert.equal(before.length, 3);
    assert.equal(doc.querySelectorAll('#decklib-list .pill').length, 3, '三套都有数');

    // 一局落库：版本号 +1
    live.matchesRevision = 2;
    mod.renderDeckLib();
    assert.equal(calls.length, 3, '版本号变了逐套重取');
    assert.ok(sameNodes(items(doc), before), '版本号变化本身不重建');
    assert.equal(doc.querySelectorAll('#decklib-list .skel').length, 0, '重取期间不回骨架条');

    // 两套回包数字没变、一套变了
    const [a, b, c] = calls.splice(0);
    a!.resolve(stats(5));
    b!.resolve(stats(5));
    await settle();
    mod.renderDeckLib();
    assert.ok(sameNodes(items(doc), before), '数字没变的回包不触发重建');
    c!.resolve(stats(6));
    await settle();
    mod.renderDeckLib();
    const after = items(doc);
    assert.ok(!sameNodes(after, before), '数字变了重建一次');
    mod.renderDeckLib();
    assert.ok(sameNodes(items(doc), after), '之后不再重建');
    assert.equal(calls.length, 0, '同一修订内不重复发');
  });
});
