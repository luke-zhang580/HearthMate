/**
 * 独立审阅 P2（悬浮层，PD 包）的入口接线用例。
 *
 * 同 overlayEntryDom：一个文件一个窗口、只建一次悬浮层——子模块是模块级单例，同一进程里起两次
 * 入口会绑在前一份 DOM 上串状态。各条按场景顺序推进，每条结束前把 state 推回基态。
 * happy-dom 不加载样式表：涉及 CSS 显隐的断言读样式源码里的选择器，用 `Element.matches`
 * 判它命不命中真 DOM；真实布局效果另列截图复核项（见 PD 交付报告）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, fakeBridge, flush, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState } from '../shared/contract/index.js';

interface OverlayModule {
  createOverlay(api: unknown): { start(): Promise<void>; render(): void };
}

interface Harness {
  bridge: FakeBridge<object>;
  /** 像宿主一样推一帧并同步渲染（不等 rAF） */
  show(next: AppState): void;
  el(sel: string): HTMLElement;
}

const ROOT = path.resolve(__dirname, '../..');

async function boot(ctx: DomContext, initial: AppState): Promise<Harness> {
  const bridge = fakeBridge<object>(initial);
  const mod = await importRenderer<OverlayModule>('overlay.js');
  const ov = mod.createOverlay(bridge.api);
  await ov.start();
  return {
    bridge,
    el: (sel) => ctx.query<HTMLElement>(sel),
    show(next) {
      bridge.push(next);
      ov.render();
    },
  };
}

/** 两份悬浮层样式里带 `display: none` 的 `body[data-phase=…]` 选择器（逐条拆开，注释剔除） */
function phaseHideSelectors(): string[] {
  const out: string[] = [];
  for (const rel of [
    'src/renderer/styles/components-overlay.css',
    'src/renderer/styles/overlay.css',
  ]) {
    const css = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!/display:\s*none/.test(m[2]!)) continue;
      for (const sel of m[1]!.split(',').map((s) => s.trim())) {
        if (sel.startsWith('body[data-phase')) out.push(sel);
      }
    }
  }
  assert.ok(out.length >= 4, `只找到 ${out.length} 条 data-phase 隐藏选择器，扫描不作数`);
  return out;
}

/** 对手打出过一张牌：对手面板 body 里一定有行 */
const oppWithPlayed = () => ({
  handSize: 4,
  deckCount: 20,
  played: [{ cardId: 'CS2_029', name: '火球术', cost: 4, count: 1 }],
  summoned: [],
  hand: [],
  mulliganCount: 0,
  deck: [],
  deckImported: false,
  deckModelReliable: false,
});

/** 今日有两局单人战棋：战棋面板的「今日战棋」一行会出 */
const bgSession = {
  wins: 0,
  losses: 0,
  tied: 0,
  bgGames: 2,
  bgAvgPlace: 3.5,
  bgTop1: 0,
  bgTop4: 1,
  bgRatingDelta: 20,
};

const bgGame = { inGame: true, turn: 3, myTurn: true, gameType: 'GT_BATTLEGROUNDS' };

const card = (cardId: string, name: string, cost: number) => ({
  cardId,
  name,
  cost,
  remaining: 1,
  initial: 1,
});

const deckOf = (cards: ReturnType<typeof card>[]) => ({
  name: '测试卡组',
  code: 'AAA',
  source: 'manual',
  unknownCount: 0,
  sideboards: [],
  createdCards: [],
  cards,
  totalRemaining: cards.length,
  handSize: 0,
  topKnown: [],
  bottomKnown: [],
});

test('悬浮层独立审阅 P2：面板显隐口径与锁定 / 热键收起', async (t) => {
  await withDom(hostBodyHtml('overlay'), async (ctx) => {
    const h = await boot(ctx, baseState());

    await t.test(
      'IR-F-04：data-phase 只藏卡组面板自己的内容，对手面板照常；战棋局不进 nodeck',
      () => {
        const sels = phaseHideSelectors();
        const hiddenBy = (el: HTMLElement): string | undefined => sels.find((s) => el.matches(s));

        // ① 构筑局、预览开着、卡组未识别：卡组面板进 nodeck 出等待卡，对手面板不受波及
        h.show(
          baseState({
            deck: null as never,
            opp: oppWithPlayed() as never,
            game: { inGame: true, turn: 3, myTurn: true, gameType: 'GT_RANKED' },
            settings: { overlayPreview: true },
          }),
        );
        assert.equal(ctx.document.body.dataset.phase, 'nodeck');
        assert.equal(h.el('#deck-waiting').classList.contains('hidden'), false, '等待卡没出');
        const oppKids = [...h.el('#opp-body').children] as unknown as HTMLElement[];
        assert.ok(oppKids.length > 0, '对手面板 body 为空，扫描不作数');
        for (const el of [...oppKids, h.el('#opp-counters')]) {
          const hit = hiddenBy(el);
          assert.equal(hit, undefined, `对手面板的 ${el.id || el.className} 被「${hit}」藏掉了`);
        }

        // ② 战棋局（卡组面板本就隐藏）：不进 nodeck，今日战棋一行 / 主区都不被阶段规则波及
        h.show(
          baseState({
            deck: null as never,
            bg: { heroes: [], availableRaces: [] } as never,
            session: bgSession as never,
            game: bgGame,
            settings: { overlayPreview: true, showSession: true, showBgPanel: true },
          }),
        );
        assert.notEqual(ctx.document.body.dataset.phase, 'nodeck', '战棋局进了 nodeck');
        for (const id of ['#bg-session', '#bg-main', '#bg-pool-host']) {
          const hit = hiddenBy(h.el(id));
          assert.equal(hit, undefined, `${id} 被「${hit}」藏掉了`);
        }
        assert.equal(h.el('#bg-session').classList.contains('hidden'), false, '今日战棋一行没出');
        h.show(baseState());
      },
    );

    await t.test('IR-F-20：战棋局全屏层不画对手面板（与卡组面板同口径），回到构筑局再出来', () => {
      h.show(
        baseState({
          opp: oppWithPlayed() as never,
          bg: { heroes: [], availableRaces: [] } as never,
          game: bgGame,
        }),
      );
      assert.equal(h.el('#bg-panel').classList.contains('hidden'), false, '战棋面板没出');
      assert.ok(h.el('#deck-panel').classList.contains('hidden'), '战棋局卡组面板应隐藏');
      // 缺省落位与战棋面板同落左侧：对手面板更高，会从战棋面板底下露出约 250 px 并继续吃点击
      assert.ok(
        h.el('#opp-panel').classList.contains('hidden'),
        '战棋局仍画了构筑口径的对手面板（压在战棋面板底下露出一截）',
      );
      // 回到构筑局：对手面板照常出来，内容按新一帧补渲染
      h.show(
        baseState({
          opp: oppWithPlayed() as never,
          game: { inGame: true, turn: 3, myTurn: true, gameType: 'GT_RANKED' },
        }),
      );
      assert.equal(h.el('#opp-panel').classList.contains('hidden'), false, '构筑局对手面板没回来');
      assert.ok(h.el('#opp-body').children.length > 0, '对手面板回来后是空壳');
      h.show(baseState());
    });

    await t.test(
      'IR-F-07：战棋局日志摄入告警进战棋面板告警行（卡组面板此时隐藏），只改告警也会刷新',
      () => {
        const bgState = (hs: Partial<AppState['hs']>, game: Partial<AppState['game']> = {}) =>
          baseState({
            bg: { heroes: [], availableRaces: [] } as never,
            game: { ...bgGame, ...game },
            hs,
          });
        const alert = (): HTMLElement => h.el('#bg-alert');
        h.show(bgState({}));
        assert.ok(alert().classList.contains('hidden'), '没有告警时告警行应收起');

        // 只有 hs.logIngestError 变了（战棋 VM 不变）：告警行也得出来
        h.show(bgState({ logIngestError: 'Power.log: 行格式无法识别' }));
        assert.equal(alert().classList.contains('hidden'), false, '战棋局日志摄入异常无任何告警');
        assert.equal(alert().dataset.state, 'err');
        assert.ok(
          (alert().getAttribute('data-tip') ?? '').includes(ZH['overlay.logIngest']!),
          `告警行提示缺日志异常文案：${alert().getAttribute('data-tip')}`,
        );

        // 本地玩家未解析 + 追赶丢事件：三条一起进同一行（最紧要一条上行，其余「+n」与提示）
        h.show(
          bgState(
            { logIngestError: 'x' },
            { localUnresolved: true, pendingOverflow: true, inGame: true },
          ),
        );
        const tip = alert().getAttribute('data-tip') ?? '';
        for (const key of [
          'overlay.logIngest',
          'overlay.localUnresolved',
          'overlay.pendingOverflow',
        ])
          assert.ok(tip.includes(ZH[key]!), `告警行提示缺 ${key}：${tip}`);
        assert.equal(alert().querySelector('.more')?.textContent, '+2');

        // 恢复正常：告警行收起
        h.show(bgState({}));
        assert.ok(alert().classList.contains('hidden'), '告警消除后告警行没收起');
        h.show(baseState());
      },
    );

    await t.test(
      'IR-F-06：锁定翻转（托盘 / 主窗 / 热键任一来源）收起已固定的卡图大图、图例与工具弹层',
      async () => {
        h.bridge.reply('getCardDetails', (cardId) =>
          Promise.resolve({
            card: { cardId, name: String(cardId), cost: 1 },
            related: [],
            parents: [],
          }),
        );
        const withDeck = (locked: boolean): AppState =>
          baseState({
            deck: deckOf([card('C_A', '甲', 1), card('C_B', '乙', 2)]) as never,
            settings: { clickThroughLocked: locked },
          });
        const pop = (): HTMLElement => h.el('#card-pop');
        const pin = async (): Promise<void> => {
          h.el('#deck-body .row[data-deck-main][data-card-id="C_A"]').click();
          await flush();
          assert.equal(pop().classList.contains('hidden'), false, '点击卡牌行没弹出大图');
          assert.ok(pop().classList.contains('is-pinned'), '点击卡牌行没固定大图');
        };
        h.show(withDeck(false));

        // ① 托盘 / 主窗锁定（宿主翻设置后推帧）：图例、工具弹层、固定的大图都要收起——
        //    锁定后窗口整体穿透，它们等不来点击，也等不来 mouseout
        h.el('#deck-panel [data-tool="legend"]').click();
        assert.equal(pop().classList.contains('hidden'), false, '图例没打开');
        h.show(withDeck(true));
        assert.ok(pop().classList.contains('hidden'), '锁定后图例还挂在游戏画面上');

        h.show(withDeck(false));
        h.el('#deck-panel [data-tool="adjust"]').click();
        assert.equal(h.el('#deck-tools-pop').classList.contains('hidden'), false, '调整弹层没开');
        h.show(withDeck(true));
        assert.ok(h.el('#deck-tools-pop').classList.contains('hidden'), '锁定后工具弹层关不掉');

        h.show(withDeck(false));
        await pin();
        h.show(withDeck(true));
        assert.ok(pop().classList.contains('hidden'), '锁定后固定的卡图大图关不掉');

        // ② 锁定热键：宿主先翻设置再推事件，事件可能先于新一帧到达——当场就要收起
        h.show(withDeck(false));
        await pin();
        h.bridge.emit('onOverlayHotkey', { action: 'toggle-lock' });
        assert.ok(pop().classList.contains('hidden'), '锁定热键没收起固定的卡图大图');
        h.show(withDeck(true));

        // ③ 没有锁定翻转的帧不收（解锁正是为了交互）
        h.show(withDeck(false));
        await pin();
        h.show(withDeck(false));
        assert.equal(pop().classList.contains('hidden'), false, '没有锁定翻转却收起了大图');
        h.show(baseState());
        await flush();
      },
    );

    await t.test(
      'IR-F-09：全屏层「显隐：竞技场面板」热键作用于三选一评分舞台，再按一次恢复',
      () => {
        const offer = (cardId: string, name: string, n: number) => ({
          cardId,
          name,
          cost: 1,
          n,
          drawnImpact: 0.5,
          pickRate: 40,
        });
        const drafting = baseState({
          hs: {
            scene: 'DRAFT',
            arenaOffer: {
              source: 'memory',
              statsMode: 'normal',
              statsContext: 'global',
              cards: [
                offer('CS2_029', '火球术', 2400),
                offer('CS2_033', '水元素', 1800),
                offer('LOOT_062', '狗头人地卜师', 900),
              ],
            } as never,
          },
        });
        const stage = (): HTMLElement => h.el('#arena-draft-stage');
        const toggleArena = (): void =>
          h.bridge.emit('onOverlayHotkey', { action: 'toggle-panel', panel: 'arena' });
        h.show(drafting);
        assert.equal(stage().classList.contains('hidden'), false, '三选一舞台没出来');

        // 全屏层里列表面板本来就是隐藏的（选秀走舞台）：热键只藏它等于什么都没发生
        toggleArena();
        assert.ok(stage().classList.contains('hidden'), '单屏按「显隐：竞技场面板」，评分舞台不动');
        // 内容不变的新一帧不得把舞台放回来
        h.show(drafting);
        assert.ok(stage().classList.contains('hidden'), '下一帧舞台又回来了');

        // 再按一次：舞台回来（内容指纹没变也要补渲染）
        toggleArena();
        assert.equal(stage().classList.contains('hidden'), false, '再按一次热键舞台没回来');
        assert.equal(
          h.el('#arena-draft-options').querySelectorAll('.arena-draft-card-widget').length,
          3,
          '舞台回来后是空的',
        );
        h.show(baseState());
      },
    );

    await t.test('IR-F-08：自动高度面板的上限按缩放与上缘折算——放大、拖低之后底栏仍在屏内', () => {
      // fixtures/dom 按值把窗口属性搬到 globalThis：渲染层读的裸 innerWidth / innerHeight
      // 不跟 setViewport 走，两边一起设（同 overlayFrameDom 的 viewport()）
      const g = globalThis as unknown as { innerWidth: number; innerHeight: number };
      const before = { width: g.innerWidth, height: g.innerHeight };
      const viewport = (width: number, height: number): void => {
        ctx.window.happyDOM.setViewport({ width, height });
        Object.assign(g, { innerWidth: width, innerHeight: height });
      };
      /** 屏上底边 = 上缘 + 缩放前上限 × 缩放（transform-origin: top left） */
      const bottom = (id: string, scale: number): number => {
        const el = h.el(id);
        const max = el.style.maxHeight;
        assert.match(max, /^\d+(\.\d+)?px$/, `${id} 自动高度没有按上缘 / 缩放写上限：「${max}」`);
        return parseFloat(el.style.top) + parseFloat(max) * scale;
      };
      const deck = deckOf([card('C_A', '甲', 1)]) as never;
      viewport(1920, 1080);

      // ① 缺省落位 + 悬浮层大小 1.6：82vh 若不除缩放，屏上占 82vh × 1.6，底栏落到屏外
      h.show(baseState({ deck, settings: { overlayScale: 1.6 } }));
      assert.equal(h.el('#deck-panel').style.transform, 'scale(1.6)');
      assert.ok(bottom('#deck-panel', 1.6) <= 1080, '缩放 1.6 时卡组面板底栏落到屏外');

      // ② 拖低到 y=500 + 缩放 1.3：卡组 / 对手面板底边都在屏内
      h.show(
        baseState({
          deck,
          opp: oppWithPlayed() as never,
          settings: {
            overlayScale: 1.3,
            overlayPosDeck: { x: 1500, y: 500 },
            overlayPosOpp: { x: 20, y: 500 },
          },
        }),
      );
      for (const id of ['#deck-panel', '#opp-panel']) {
        assert.equal(h.el(id).style.top, '500px', `${id} 没落到拖过的位置`);
        assert.ok(bottom(id, 1.3) <= 1080, `${id} 拖低后底栏落到屏外`);
      }

      // ③ 战棋面板同口径（它不走 applySize，此前只有 CSS 的 82vh 上限）
      h.show(
        baseState({
          bg: { heroes: [], availableRaces: [] } as never,
          game: bgGame,
          settings: { overlayScale: 1.3, overlayPosBg: { x: 20, y: 500 } },
        }),
      );
      assert.ok(bottom('#bg-panel', 1.3) <= 1080, '战棋面板拖低后底栏落到屏外');

      // ④ 固定高度的面板走自己的夹高路径，上限照旧解除
      h.show(baseState({ deck, settings: { overlaySizeDeck: { w: 280, h: 400 } } }));
      assert.equal(h.el('#deck-panel').style.maxHeight, 'none');

      viewport(before.width, before.height);
      h.show(baseState());
    });

    await t.test(
      'UI-07：面板实际不透明度低于 .7 时窗壳打 data-halo（文字光晕），浅色预设按钳制后的值判',
      () => {
        // --panel-alpha 只在悬浮层宿主上由皮肤模块写（html[data-host=overlay]，真实页面在 <html> 上）
        const html = ctx.document.documentElement as unknown as HTMLElement;
        html.dataset.host = 'overlay';
        try {
          h.show(baseState({ settings: { overlayOpacity: 0.55 } }));
          assert.equal(html.style.getPropertyValue('--panel-alpha'), '0.55');
          assert.equal(html.dataset.halo, 'on', '面板底 .55 时文字没加光晕');
          h.show(baseState({ settings: { overlayOpacity: 0.7 } }));
          assert.equal(html.dataset.halo, 'off', '.7 起不需要光晕');
          h.show(baseState({ settings: { overlayOpacity: 0.94 } }));
          assert.equal(html.dataset.halo, 'off');
          // 「象牙」浅色预设把 alpha 钳到 ≥ .55：设置写 .4，实际 .55，照样要光晕
          h.show(
            baseState({
              settings: {
                overlayOpacity: 0.4,
                skinPreset: 'ivory',
                skinBase: 'light',
                skinBgColor: '#f2f2f5',
              },
            }),
          );
          const alpha = Number.parseFloat(html.style.getPropertyValue('--panel-alpha'));
          assert.ok(alpha >= 0.55 && alpha < 0.7, `浅色钳制后 alpha=${alpha}`);
          assert.equal(html.dataset.halo, 'on');
        } finally {
          delete html.dataset.host;
          h.show(baseState());
        }
      },
    );

    await t.test('UX-3：锁定角标带本地化说明，窗壳按锁定态打 data-locked（CSS 据此显隐）', () => {
      const html = ctx.document.documentElement as unknown as HTMLElement;
      const badges = [
        ...(ctx.document.querySelectorAll('.panel .lock-badge') as unknown as HTMLElement[]),
      ];
      assert.equal(badges.length, 3, '卡组 / 对手 / 战棋三块面板各一枚锁定角标');
      for (const b of badges) {
        // IR2-G-04：说明改为「按住 Alt 点这枚锁即可解锁」，读屏名是「解锁悬浮层」
        assert.equal(b.getAttribute('data-tip'), ZH['overlay.lockBadge.tip'], '角标没有说明 tip');
        assert.equal(b.getAttribute('aria-label'), ZH['overlay.lockBadge.aria']);
      }
      h.show(baseState({ settings: { clickThroughLocked: true } }));
      assert.equal(html.dataset.locked, 'true');
      h.show(baseState());
      assert.equal(html.dataset.locked, 'false');
    });

    await t.test(
      'IR2-G-04：锁定后按住 Alt 点标题行的锁即解锁（写 clickThroughLocked:false），不必离开游戏',
      async () => {
        const html = ctx.document.documentElement as unknown as HTMLElement;
        h.show(baseState({ settings: { clickThroughLocked: true } }));
        // 宿主推「按住 Alt」：面板此刻接得住指针（CSS html[data-peek] 下角标 pointer-events:auto）
        h.bridge.emit('onOverlayPeek', true);
        assert.equal(html.dataset.peek, 'true');
        const badge = h.el('#deck-panel .lock-badge');
        assert.equal(badge.tagName, 'BUTTON', '锁定角标不是可点的按钮');
        const before = h.bridge.argsOf('setSetting').length;
        badge.click();
        await flush();
        const writes = h.bridge.argsOf('setSetting').slice(before);
        assert.deepEqual(writes, [[{ clickThroughLocked: false }]], '点锁没有解锁');
        // 没锁时点它什么也不做（角标本就不显示，防误触）
        h.bridge.emit('onOverlayPeek', false);
        h.show(baseState());
        const idle = h.bridge.argsOf('setSetting').length;
        h.el('#opp-panel .lock-badge').click();
        await flush();
        assert.equal(h.bridge.argsOf('setSetting').length, idle, '未锁定时点角标不该写设置');
      },
    );

    await flush();
  });
});
