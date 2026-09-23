import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

const interpolate = (key: string, vars: Record<string, string | number>): string =>
  `${key}:${Object.entries(vars)
    .map(([k, v]) => `${k}=${v}`)
    .join(',')}`;

test('卡库状态：下载中展示真实字节与百分比，未知总量不伪造百分比', async () => {
  const status = await importRenderer<{
    cardsDownloadingText(
      db: Record<string, unknown>,
      lang: string,
      t: (key: string) => string,
      fmt: typeof interpolate,
    ): string;
  }>('ui/cardsStatus.js');
  const t = (key: string): string => key;

  assert.equal(
    status.cardsDownloadingText(
      {
        status: 'downloading',
        locale: 'zhCN',
        count: 0,
        downloadedBytes: 12_345,
        totalBytes: 50_000,
      },
      'en-US',
      t,
      interpolate,
    ),
    'cards.downloadingProgress:received=12,345 B,total=50,000 B,percent=24',
  );
  assert.equal(
    status.cardsDownloadingText(
      { status: 'downloading', locale: 'zhCN', count: 0, downloadedBytes: 12_345 },
      'en-US',
      t,
      interpolate,
    ),
    'cards.downloadingBytes:received=12,345 B',
  );
  assert.equal(
    status.cardsDownloadingText(
      { status: 'downloading', locale: 'zhCN', count: 0 },
      'en-US',
      t,
      interpolate,
    ),
    'cards.downloading',
  );
});

test('战棋模拟标题：优先展示引擎实际 iterations，旧结果才回退默认值', async () => {
  const combat = await importRenderer<{
    bgEngineIterations(result: { iterations?: number } | null): number;
  }>('overlayBg/combat.js');
  assert.equal(combat.bgEngineIterations({ iterations: 1379 }), 1379);
  assert.equal(combat.bgEngineIterations({}), 2000);
});

test('对手 HUD：生命 / 攻 / 法伤 / 法力与我方对称，奥秘只认权威计数', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document: doc }) => {
    const state = {
      i18n: {
        'overlay.hudHp': '生命',
        'overlay.hudArmor': '护甲',
        'overlay.handCount': '手牌',
        'overlay.deckCount': '牌库',
        'overlay.secrets': '奥秘',
        'overlay.heroAtk': '英雄攻击',
        'overlay.spellPower': '法术伤害',
        'overlay.hudMana': '法力',
      },
      game: {
        inGame: true,
        myHeroHp: 30,
        oppHeroHp: 18,
        oppHeroArmor: 2,
        oppHeroAtk: 9,
        oppSpellPower: 2,
        oppMana: 7,
        oppManaMax: 10,
      },
      opp: { handSize: 4, deckCount: 21 },
      secrets: { count: 2, candidates: [] },
      counters: { oppMaxResources: 10 },
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const hud = await importRenderer<{
      initOverlayHud(host: Record<string, unknown>): void;
      patchHeroHp(): void;
    }>('overlayHud.js');
    hud.initOverlayHud({
      soloPanel: null,
      $: (sel: string) => doc.querySelector(sel),
      overlayFold: {},
      streamerMask: null,
      streamerMaskBg: null,
    });
    hud.patchHeroHp();

    const opp = doc.getElementById('opp-hp')!;
    assert.match(opp.textContent ?? '', /18\+2/);
    assert.match(opp.textContent ?? '', /手牌 4/);
    assert.match(opp.textContent ?? '', /牌库 21/);
    assert.match(opp.textContent ?? '', /奥秘 2/);
    /* WP-4b #3：对手英雄的攻 / 法伤 / 法力与我方对称。
       「他这回合能打出多少」正是决定我方留不留嘲讽的那个数，
       只给我方一侧等于让人自己去数对面的水晶。 */
    assert.equal(
      opp.querySelector('.hud-pill.atk')?.textContent,
      '9',
      '对手英雄攻击（武器 / buff）没上 HUD',
    );
    assert.equal(opp.querySelector('.hud-pill.spell')?.textContent, '+2', '对手法伤没上 HUD');
    assert.equal(opp.querySelector('.hud-pill.mana')?.textContent, '7/10', '对手法力没上 HUD');
    // 胶囊顺序与我方一致：生命 → 攻 → 法伤 → 法力 → 手牌 → 牌库 → 奥秘
    assert.deepEqual(
      [...opp.querySelectorAll('.hud-pill')].map((el) =>
        (el as unknown as HTMLElement).className.replace('hud-pill ', ''),
      ),
      ['hp', 'atk', 'spell', 'mana', 'hand', 'deck', 'secret'],
    );
  });
});

test('对手 HUD：法力上限缺省时回退 counters.oppMaxResources，无数据不造胶囊', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document: doc }) => {
    const state = {
      i18n: { 'overlay.hudHp': '生命', 'overlay.hudMana': '法力' },
      game: { inGame: true, oppHeroHp: 30 },
      opp: { handSize: 0, deckCount: 0 },
      secrets: null,
      counters: { oppMaxResources: 8 },
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const hud = await importRenderer<{
      initOverlayHud(host: Record<string, unknown>): void;
      patchHeroHp(): void;
    }>('overlayHud.js');
    hud.initOverlayHud({
      soloPanel: null,
      $: (sel: string) => doc.querySelector(sel),
      overlayFold: {},
      streamerMask: null,
      streamerMaskBg: null,
    });
    hud.patchHeroHp();
    const opp = doc.getElementById('opp-hp')!;
    // oppMana 缺省 + oppManaMax 缺省 → 回退 counters.oppMaxResources，只写上限
    assert.equal(opp.querySelector('.hud-pill.mana')?.textContent, '8');
    assert.equal(opp.querySelector('.hud-pill.atk'), null, '攻击为 0 / 缺省时不造胶囊');
    assert.equal(opp.querySelector('.hud-pill.spell'), null, '法伤为 0 / 缺省时不造胶囊');
  });
});

test('计数器 hover：复用唯一 #card-pop 的文字模式', async () => {
  await withDom(
    '<span id="counter" class="counter-badge"></span><div id="card-pop" class="hidden"></div>',
    async ({ document: doc, window }) => {
      const cardPop = await importRenderer<{
        createCardPop(config: Record<string, unknown>): unknown;
      }>('shared/cardPop.js');
      cardPop.createCardPop({
        pop: doc.getElementById('card-pop'),
        popSelector: '#card-pop',
        position: () => {},
        findAnchor: () => null,
        getCardDetails: async () => {
          throw new Error('文字模式不得请求卡牌详情');
        },
        hideWhenDetailAnchorLost: true,
        mouseCtrlPin: false,
      });
      const hud = await importRenderer<{
        syncCounterTextPop(el: HTMLElement, title: string, body: string): void;
      }>('overlayHud.js');
      const counter = doc.getElementById('counter') as unknown as HTMLElement;
      hud.syncCounterTextPop(counter, '疲劳', '下次受到 3 点伤害');
      counter.dispatchEvent(new window.MouseEvent('mouseenter'));

      const pop = doc.getElementById('card-pop')!;
      assert.equal(doc.querySelectorAll('#card-pop').length, 1);
      assert.equal(pop.classList.contains('text-mode'), true);
      assert.equal(pop.classList.contains('hidden'), false);
      assert.match(pop.textContent ?? '', /疲劳/);
      assert.match(pop.textContent ?? '', /下次受到 3 点伤害/);
      counter.dispatchEvent(new window.MouseEvent('mouseleave'));
      assert.equal(pop.classList.contains('hidden'), true);
    },
  );
});

test('overlay 竞技场空态：使用 waiting-card 统一骨架', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document: doc }) => {
    const state = {
      i18n: {
        'overlay.arenaDraft': '竞技场选牌',
        'arena.offerWaiting': '等待候选牌',
      },
      settings: { memoryReaderEnabled: true },
      game: { inGame: false },
      hs: { scene: 'DRAFT', arenaDraftMode: 'DRAFTING' },
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const constructed = await importRenderer<{
      initOverlayConstructed(host: Record<string, unknown>): void;
      renderArenaDraftPanel(): { drafting: boolean; dirty: boolean };
    }>('overlayConstructed.js');
    constructed.initOverlayConstructed({
      soloPanel: 'arena',
      deckPanel: doc.getElementById('deck-panel'),
      oppPanel: doc.getElementById('opp-panel'),
      bgPanel: doc.getElementById('bg-panel'),
      arenaDraftPanel: doc.getElementById('arena-draft-panel'),
      arenaDraftStage: doc.getElementById('arena-draft-stage'),
      $: (sel: string) => doc.querySelector(sel),
    });
    assert.equal(constructed.renderArenaDraftPanel().drafting, true);
    const empty = doc.querySelector('#arena-draft-body > .waiting-card');
    assert.ok(empty);
    assert.ok(empty.querySelector('.head .ic'));
    assert.equal(empty.querySelector('.state')?.textContent, '等待候选牌');
    assert.equal(doc.querySelector('#arena-draft-body > .empty-state'), null);
  });
});

test('overlay 竞技场：地下竞技场输后重抽（SetDraftMode REDRAFTING）仍是选秀态（B3-12）', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document: doc }) => {
    const state: Record<string, unknown> = {
      i18n: { 'overlay.arenaDraft': '竞技场选牌', 'arena.offerWaiting': '等待候选牌' },
      settings: { memoryReaderEnabled: true },
      game: { inGame: false },
      hs: { scene: 'DRAFT', arenaDraftMode: 'REDRAFTING' },
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const constructed = await importRenderer<{
      initOverlayConstructed(host: Record<string, unknown>): void;
      renderArenaDraftPanel(): { drafting: boolean; dirty: boolean };
    }>('overlayConstructed.js');
    constructed.initOverlayConstructed({
      soloPanel: 'arena',
      deckPanel: doc.getElementById('deck-panel'),
      oppPanel: doc.getElementById('opp-panel'),
      bgPanel: doc.getElementById('bg-panel'),
      arenaDraftPanel: doc.getElementById('arena-draft-panel'),
      arenaDraftStage: doc.getElementById('arena-draft-stage'),
      $: (sel: string) => doc.querySelector(sel),
    });
    assert.equal(constructed.renderArenaDraftPanel().drafting, true, '重抽的 5 抓也要评分');
    // 做好准备（ACTIVE_DRAFT_DECK）等其它 mode 仍然隐藏
    state.hs = { scene: 'DRAFT', arenaDraftMode: 'ACTIVE_DRAFT_DECK' };
    assert.equal(constructed.renderArenaDraftPanel().drafting, false);
  });
});

test('战棋环境信息：每个环境项是 bg-chip，生命曲线独立于两行网格', async () => {
  await withDom(
    '<span id="bg-title"></span><span id="bg-sub"></span><div id="bg-main"></div>',
    async ({ document: doc }) => {
      const bg = {
        heroes: [],
        gold: 8,
        goldNext: 10,
        bloodGemAtk: 2,
        bloodGemHealth: 3,
        hpCurve: [{ turn: 1, mine: 40, opp: 38 }],
        anomaly: { cardId: 'ANOMALY', name: '异常' },
        myTrinkets: [{ cardId: 'TRINKET', name: '饰品' }],
        availableRaces: ['BEAST', 'MURLOC'],
      };
      const ctx = await importRenderer<ContextModule>('shared/context.js');
      ctx.initSharedState(() => ({
        i18n: {},
        settings: { showBgSim: false },
        game: { inGame: true },
        bg,
      }));
      const state = await importRenderer<{
        setHost(host: Record<string, unknown>): void;
      }>('overlayBg/state.js');
      state.setHost({
        soloPanel: null,
        bgPanel: null,
        $: (sel: string) => doc.querySelector(sel),
        mkRow: () => doc.createElement('div'),
        render: () => {},
        makeKeyboardClickable: () => {},
        tEnum: (_prefix: string, raw: string) => raw,
        api: {},
      });
      const main = await importRenderer<{ renderBgMain(value: Record<string, unknown>): void }>(
        'overlayBg/main.js',
      );
      main.renderBgMain(bg);

      const env = doc.querySelector('.bg-env')!;
      const items = [...env.children];
      assert.ok(items.length >= 4, '环境网格扫描面为空');
      assert.equal(
        items.every((el) => el.classList.contains('bg-chip')),
        true,
      );
      assert.equal(env.querySelector('.bg-hp-curve'), null);
      assert.ok(doc.querySelector('#bg-main > .bg-hp-curve'));
    },
  );
});
