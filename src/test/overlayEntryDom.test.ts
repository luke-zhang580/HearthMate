/**
 * 悬浮层入口编排的 DOM 用例（D1-14 / C3-07）：overlay.ts 拆成 `createOverlay(api)` 之后，
 * 窗壳（锁定标记）、全局热键、场景默认展开集、工具条第一次在 happy-dom 里真跑，
 * 取代「overlay.ts 引宿主桥进不了 happy-dom，只能源码锁」的旧写法。
 *
 * 同 mainAppDom：一个文件一个窗口、只建一次悬浮层（子模块是模块级单例），场景顺序推进。
 * 折叠态从工具条「区块」弹层读——每行的 chevron 就是 overlayFold 的真实投影。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import { baseState, fakeBridge, flush, sleep, ZH, type FakeBridge } from './fixtures/entry';
import type { AppState } from '../shared/contract/index.js';

interface OverlayModule {
  createOverlay(api: unknown): { start(): Promise<void>; render(): void };
}

const fill = (tpl: string, vars: Record<string, string | number>): string =>
  tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

interface Harness {
  bridge: FakeBridge<object>;
  show(next: AppState): void;
  el(sel: string): HTMLElement;
  /** 打开（必要时先关再开）卡组面板的「区块」弹层，返回 行名 → 是否折叠 */
  deckBlocks(): Map<string, boolean>;
}

const card = (cardId: string, name: string, cost: number) => ({
  cardId,
  name,
  cost,
  remaining: 1,
  initial: 1,
});

const deck = (code: string, cards: ReturnType<typeof card>[] = []) => ({
  name: '测试卡组',
  code,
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

/** 派发一次冒泡的鼠标事件（cardPop / tip 都是事件委托） */
function mouse(ctx: DomContext, target: HTMLElement, type: 'mouseover' | 'mouseout'): void {
  const Ev = (
    ctx.window as unknown as {
      MouseEvent: new (type: string, init: { bubbles: boolean }) => unknown;
    }
  ).MouseEvent;
  target.dispatchEvent(new Ev(type, { bubbles: true }) as never);
}

async function bootOverlay(ctx: DomContext, initial: AppState): Promise<Harness> {
  const bridge = fakeBridge<object>(initial);
  const mod = await importRenderer<OverlayModule>('overlay.js');
  const ov = mod.createOverlay(bridge.api);
  await ov.start();
  const el = (sel: string): HTMLElement => ctx.query<HTMLElement>(sel);
  return {
    bridge,
    el,
    show(next) {
      bridge.push(next);
      ov.render();
    },
    deckBlocks() {
      const btn = el('#deck-panel [data-tool="blocks"]');
      const pop = el('#deck-tools-pop');
      if (!pop.classList.contains('hidden')) btn.click();
      btn.click();
      assert.equal(pop.classList.contains('hidden'), false, '区块弹层没打开');
      const out = new Map<string, boolean>();
      for (const row of pop.querySelectorAll('.trow.clickable') as unknown as HTMLElement[]) {
        const label = (row.querySelector('span')?.textContent ?? '').trim();
        const href = row.querySelector('svg use')?.getAttribute('href') ?? '';
        out.set(label, href === '#i-chevron-right');
      }
      return out;
    },
  };
}

test('悬浮层入口：createOverlay 带假桥可起、热键 / 默认展开集 / 工具条按 state 工作', async (t) => {
  await withDom(hostBodyHtml('overlay'), async (ctx) => {
    const html = ctx.document.documentElement as unknown as HTMLElement;
    const h = await bootOverlay(ctx, baseState({ deck: deck('AAA') as never }));

    await t.test('启动：取一次 state、回 rendererReady、窗壳写锁定标记', () => {
      assert.equal(h.bridge.argsOf('getState').length, 1);
      assert.equal(h.bridge.argsOf('rendererReady').length, 1);
      assert.equal(html.dataset.locked, 'false');
      assert.equal(h.el('#deck-panel').classList.contains('hidden'), false);
      assert.equal(ctx.document.getElementById('overlay-fatal'), null, '启动不该落致命横幅');
    });

    await t.test(
      '热键 toggle-lock（IR-F-05）：宿主已翻转设置，悬浮层只做反馈、不再写设置',
      async () => {
        // 宿主 hotkeys.rs::run_hotkey 先 toggle_click_through_lock 再推 overlay-hotkey：
        // 悬浮层（开独立面板时还有 4 扇面板窗）若再各写一次，80 ms 广播去抖内会互相抵消
        const writes = h.bridge.argsOf('setSetting').length;
        h.bridge.emit('onOverlayHotkey', { action: 'toggle-lock' });
        assert.equal(
          h.bridge.argsOf('setSetting').length,
          writes,
          '锁定热键被执行了两次：宿主一次、悬浮层又一次',
        );
        h.show(baseState({ deck: deck('AAA') as never, settings: { clickThroughLocked: true } }));
        assert.equal(html.dataset.locked, 'true');
        // 解锁：仍不写设置，但把工具条亮出来几秒（手在键盘上，指针可能不在面板上）
        h.bridge.emit('onOverlayHotkey', { action: 'toggle-lock' });
        assert.equal(h.bridge.argsOf('setSetting').length, writes);
        assert.ok(h.el('#deck-panel .panel-tools').classList.contains('show'));
        h.show(baseState({ deck: deck('AAA') as never }));
        await flush();
      },
    );

    await t.test('热键 toggle-panel：只收起本局，不写设置；再按恢复；坏载荷忽略', () => {
      const writes = h.bridge.argsOf('setSetting').length;
      h.bridge.emit('onOverlayHotkey', { action: 'toggle-panel', panel: 'deck' });
      assert.ok(h.el('#deck-panel').classList.contains('hidden'));
      h.bridge.emit('onOverlayHotkey', { action: 'toggle-panel', panel: 'deck' });
      assert.equal(h.el('#deck-panel').classList.contains('hidden'), false);
      h.bridge.emit('onOverlayHotkey', { action: 'toggle-panel', panel: 'nope' });
      h.bridge.emit('onOverlayHotkey', 'garbage');
      assert.equal(h.bridge.argsOf('setSetting').length, writes, 'toggle-panel 不该落盘');
    });

    await t.test('热键 next-deck（IR-F-05）：宿主已换下一套，悬浮层不再各自再换一次', async () => {
      h.bridge.reply('deckLibList', () =>
        Promise.resolve([
          { id: '1', name: 'A', code: 'AAA' },
          { id: '2', name: 'B', code: 'BBB' },
          { id: '3', name: 'C', code: 'CCC' },
        ]),
      );
      // 宿主 switch_to_next_deck 已导入下一套并广播；悬浮层再 importDeck 一次，state 回包
      // 晚于广播时读到的已是新卡组 → 再前进一套（开独立面板时最多 5 扇窗各推进一次）
      const imports = h.bridge.argsOf('importDeck').length;
      h.bridge.emit('onOverlayHotkey', { action: 'next-deck' });
      await flush();
      await sleep(20);
      assert.equal(
        h.bridge.argsOf('importDeck').length,
        imports,
        '下一套热键被执行了两次：宿主换过一套，悬浮层又换一套',
      );
    });

    const HAND = ZH['overlay.hand']!;
    const FX = ZH['overlay.effects']!;
    const PO = ZH['overlay.playOrderMine']!;

    await t.test(
      '默认展开集（普通模式）：等待场景全折，手牌默认展开；开打那一帧按开关展开持续物',
      () => {
        // 换一个本局键（matchStartedAt|inGame）触发跨局重置：前面锁定过一帧，旧键下已全部自动展开过
        h.show(
          baseState({
            deck: deck('AAA') as never,
            settings: { showEffects: true },
            game: { inGame: false, matchStartedAt: 500 },
          }),
        );
        let folds = h.deckBlocks();
        assert.equal(folds.get(HAND), false, '手牌区跨局重置后应展开');
        assert.equal(folds.get(FX), true, '等待场景持续物应折叠');
        h.show(
          baseState({
            deck: deck('AAA') as never,
            settings: { showEffects: true },
            game: { inGame: true, turn: 3, myTurn: true, matchStartedAt: 1000 },
          }),
        );
        folds = h.deckBlocks();
        assert.equal(folds.get(FX), false, 'showEffects 开着：开打时持续物自动展开一次');
        assert.equal(folds.get(PO), true, 'showPlayOrder 关着：入场序保持折叠');
      },
    );

    await t.test('默认展开集（专家模式）：新一局全展开；手动折起后换场景不再被打开', () => {
      const inGame = (turn: number, myTurn: boolean): AppState =>
        baseState({
          deck: deck('AAA') as never,
          settings: { uiMode: 'expert' },
          game: { inGame: true, turn, myTurn, matchStartedAt: 2000 },
        });
      h.show(inGame(3, true));
      let folds = h.deckBlocks();
      assert.equal(folds.get(FX), false);
      assert.equal(folds.get(PO), false);
      // 手动折起持续物（点弹层里那一行）
      const pop = h.el('#deck-tools-pop');
      const fxRow = [...(pop.querySelectorAll('.trow.clickable') as unknown as HTMLElement[])].find(
        (r) => (r.querySelector('span')?.textContent ?? '').trim() === FX,
      );
      assert.ok(fxRow, '弹层里没有持续物一行');
      fxRow.click();
      h.show(inGame(4, false));
      folds = h.deckBlocks();
      assert.equal(folds.get(FX), true, '手动折叠本局优先：换到对方回合不该自己展开');
      assert.equal(folds.get(PO), false);
    });

    await t.test('预览等待卡（§6.13）：卡组面板整建之后等待卡节点仍在、预览时显示', () => {
      // 计划外缺陷：renderDeckPanel 整建 `#deck-body.innerHTML = ''` 连带删掉了静态的
      // #deck-waiting，第一帧之后 applyPhase 就再也找不到它——等待卡与教练行在生产里从未出现过
      h.show(baseState({ deck: deck('AAA') as never, settings: { overlayPreview: true } }));
      const card = ctx.document.getElementById('deck-waiting') as unknown as HTMLElement | null;
      assert.ok(card, '#deck-waiting 被卡组面板整建删掉了');
      assert.equal(card.classList.contains('hidden'), false, '预览等待态应显示等待卡');
      assert.equal(ctx.document.body.dataset.phase, 'waiting');
      h.show(baseState({ deck: deck('AAA') as never }));
    });

    await t.test(
      '教练行（F2-02）：热键说成「显示 / 隐藏整个悬浮层」并带实际按键，不再说锁定 / 解锁',
      () => {
        const coach = (): string[] =>
          [...(h.el('#deck-waiting .coach').children as unknown as HTMLElement[])].map((r) =>
            (r.textContent ?? '').trim(),
          );
        h.show(
          baseState({
            deck: deck('AAA') as never,
            settings: { overlayPreview: true, hotkeyToggleOverlay: 'Ctrl+Shift+H' },
          }),
        );
        assert.equal(h.el('#deck-waiting').classList.contains('hidden'), false, '预览等待卡没出');
        const lines = coach();
        assert.equal(lines.length, 3);
        assert.equal(lines[2], fill(ZH['waiting.coach3']!, { hotkey: 'Ctrl+Shift+H' }));
        for (const line of lines) {
          assert.ok(!/锁定或解锁|按 Alt\+H 锁定/.test(line), `教练行仍把热键说成锁定键：${line}`);
        }
        // 热键留空：不再提热键，改指托盘
        h.show(
          baseState({
            deck: deck('AAA') as never,
            settings: { overlayPreview: true, hotkeyToggleOverlay: '' },
          }),
        );
        assert.equal(coach()[2], ZH['waiting.coach3.noHotkey']);
        // 锁定提示 / 锁定 toast 同样不得再说「按 Alt+H 解锁」
        for (const key of ['tools.lockHint', 'tools.lockedToast']) {
          assert.ok(!/Alt\+H|热键解锁/.test(ZH[key]!), `${key} 仍说热键能解锁：${ZH[key]}`);
        }
        h.show(baseState({ deck: deck('AAA') as never }));
      },
    );

    await t.test('锁定按钮：首次只出提示，再点才锁并通知主窗', async () => {
      const lock = h.el('#deck-panel [data-tool="lock"]');
      const before = h.bridge.argsOf('setSetting').length;
      lock.click();
      assert.equal(h.bridge.argsOf('setSetting').length, before, '第一次点只出提示');
      assert.equal(h.el('#deck-tool-tip').classList.contains('hidden'), false);
      lock.click();
      await flush();
      assert.deepEqual(h.bridge.argsOf('setSetting').at(-1), [{ clickThroughLocked: true }]);
      assert.equal(h.bridge.argsOf('notifyMain').length, 1);
    });

    await t.test(
      '悬停卡牌：弹层高亮接线（详情到达即涂、面板重建后重涂、钉住换档、收起即清）',
      async () => {
        const three = [card('C_A', '甲', 1), card('C_B', '乙', 2), card('C_C', '丙', 3)];
        h.bridge.reply('getCardDetails', (cardId) =>
          Promise.resolve({
            card: { cardId, name: String(cardId), cost: 1 },
            related: cardId === 'C_A' ? [{ cardId: 'C_B' }] : [],
            parents: [],
          }),
        );
        h.show(baseState({ deck: deck('AAA', three.slice(0, 2)) as never }));
        const row = (id: string): HTMLElement =>
          h.el(`#deck-body .row[data-deck-main][data-card-id="${id}"]`);
        mouse(ctx, row('C_A'), 'mouseover');
        await sleep(300);
        await flush();
        assert.equal(h.bridge.argsOf('getCardDetails').at(-1)?.[0], 'C_A');
        assert.ok(row('C_A').classList.contains('synergy-src'), '悬停那张应是来源档');
        assert.ok(row('C_B').classList.contains('synergy'), 'related 那张应亮');
        // 结构变化 → 面板整建：新节点上按缓存键集合重涂（不再回 IPC 要详情）
        const detailCalls = h.bridge.argsOf('getCardDetails').length;
        h.show(baseState({ deck: deck('AAA', three) as never }));
        assert.ok(row('C_B').classList.contains('synergy'), '面板重建后高亮丢了');
        assert.equal(row('C_C').classList.contains('synergy'), false);
        assert.equal(h.bridge.argsOf('getCardDetails').length, detailCalls, '重涂不该再取详情');
        // 点击钉住：整组换成 locked 档（onPinChange → setLocked），不重取详情也照样换
        row('C_A').click();
        await flush();
        assert.ok(row('C_B').classList.contains('synergy-locked'), '钉住后应换成 locked 档');
        // 再点同一张：收起（onHide → clear）
        row('C_A').click();
        assert.equal(
          ctx.document.querySelectorAll('.synergy, .synergy-src, .synergy-locked').length,
          0,
          '弹层收起后高亮应清空',
        );
      },
    );

    await t.test('自绘 tooltip 已装：悬停带 data-tip 的工具条按钮 350ms 后出 #hm-tip', async () => {
      const btn = h.el('#deck-panel [data-tool="adjust"]');
      assert.equal(btn.getAttribute('data-tip'), ZH['tools.adjust']);
      mouse(ctx, btn, 'mouseover');
      await sleep(420);
      const tip = h.el('#hm-tip');
      assert.equal(tip.hidden, false, 'overlay 入口没装 tooltip 事件委托');
      assert.ok((tip.textContent ?? '').includes(ZH['tools.adjust']!));
      mouse(ctx, btn, 'mouseout');
    });

    await t.test(
      '锁定态 Alt 临时交互（D-12）：宿主推 overlay-peek，退出时收起 Alt 唤出的说明',
      async () => {
        h.show(baseState({ deck: deck('AAA') as never, settings: { clickThroughLocked: true } }));
        assert.equal(html.dataset.locked, 'true');
        h.bridge.emit('onOverlayPeek', true);
        assert.equal(html.dataset.peek, 'true', '进入临时交互要打窗壳标记');
        // 临时交互期间宿主已取消穿透，webview 收得到事件：悬停带 data-tip 的节点照常出说明
        const btn = h.el('#deck-panel [data-tool="adjust"]');
        mouse(ctx, btn, 'mouseover');
        await sleep(420);
        const tip = h.el('#hm-tip');
        assert.equal(tip.hidden, false, '临时交互期间应能出说明');
        // 松开 Alt：宿主已恢复穿透，webview 等不来 mouseout——只能靠这条推送收起
        h.bridge.emit('onOverlayPeek', false);
        assert.equal(tip.hidden, true, '退出临时交互必须收起 Alt 唤出的说明');
        assert.equal(html.dataset.peek, undefined);
        h.show(baseState({ deck: deck('AAA') as never }));
        await flush();
      },
    );

    await t.test(
      '自动基准缩放（UI-06）：面板按客户区高缩放，按 vh 落位的部件只吃用户倍率',
      async () => {
        // fixtures/dom 按值把窗口属性搬到 globalThis：渲染层读的裸 innerWidth / innerHeight
        // 不跟 setViewport 走，两边一起设（同 overlayFrameDom 的 viewport()）
        const g = globalThis as unknown as { innerWidth: number; innerHeight: number };
        const before = { width: g.innerWidth, height: g.innerHeight };
        const viewport = (width: number, height: number): void => {
          ctx.window.happyDOM.setViewport({ width, height });
          Object.assign(g, { innerWidth: width, innerHeight: height });
        };
        viewport(2560, 1440);
        h.show(baseState({ deck: deck('AAA') as never, settings: { overlayScale: 1.2 } }));
        // 1440 / 1080 × 1.2 = 1.6
        assert.equal(h.el('#deck-panel').style.transform, 'scale(1.6)');
        assert.equal(html.style.getPropertyValue('--overlay-scale'), '1.6');
        assert.equal(html.style.getPropertyValue('--overlay-user-scale'), '1.2');
        // 1080p 回到 1：老用户在 1080p 上看到的面板大小不变
        viewport(1920, 1080);
        h.show(baseState({ deck: deck('AAA') as never }));
        assert.equal(h.el('#deck-panel').style.transform, 'scale(1)');
        viewport(before.width, before.height);
        h.show(baseState({ deck: deck('AAA') as never }));
        await flush();
      },
    );

    await t.test('布局校准层（UX-1）：解锁态预览画出五块避让区，锁定即收', async () => {
      h.show(baseState({ deck: deck('AAA') as never, settings: { overlayPreview: true } }));
      assert.equal(html.dataset.calib, 'preview');
      const zones = [
        ...(ctx.document.querySelectorAll('#calib-zones .calib-zone') as unknown as HTMLElement[]),
      ];
      assert.equal(zones.length, 5);
      const endTurn = zones.find((z) => z.dataset.zone === 'endTurn');
      assert.ok(endTurn, '缺结束回合避让区');
      assert.equal(endTurn.textContent, ZH['overlay.zone.endTurn']);
      assert.ok(endTurn.style.left.endsWith('px') && endTurn.style.width.endsWith('px'));
      h.show(
        baseState({
          deck: deck('AAA') as never,
          settings: { overlayPreview: true, clickThroughLocked: true },
        }),
      );
      assert.equal(html.dataset.calib, 'off', '锁定态不画校准层');
      h.show(baseState({ deck: deck('AAA') as never }));
      assert.equal(html.dataset.calib, 'off');
      await flush();
    });

    await t.test(
      '独立面板窗开着（IR-F-03）：全屏层不再画卡组 / 对手面板，留牌舞台照常；主播分支同口径',
      async () => {
        h.show(baseState({ deck: deck('AAA') as never, settings: { extraWindows: true } }));
        assert.ok(
          h.el('#deck-panel').classList.contains('hidden'),
          '全屏层仍画了卡组面板（副屏独立窗里已有一份）',
        );
        assert.ok(h.el('#opp-panel').classList.contains('hidden'), '全屏层仍画了对手面板');
        // 留牌期（主播 + 独立窗）：贴在游戏画面上的舞台照常出——旧实现连舞台一起清掉
        const mullDeck = {
          ...deck('AAA'),
          mulliganHand: [
            { cardId: 'M1', name: '奥术飞弹', cost: 1, pos: 1 },
            { cardId: 'M2', name: '火球术', cost: 4, pos: 2 },
            { cardId: 'M3', name: '炎爆术', cost: 10, pos: 3 },
          ],
        };
        h.show(
          baseState({
            deck: mullDeck as never,
            game: { inGame: true, turn: 1, duringMulligan: true },
            settings: { extraWindows: true, streamerMode: true },
          }),
        );
        assert.equal(
          h.el('#mulligan-stage').classList.contains('hidden'),
          false,
          '独立窗 + 主播时留牌舞台被一起清掉了',
        );
        assert.ok(h.el('#deck-panel').classList.contains('hidden'));
        // 关掉独立窗：卡组面板回到全屏层
        h.show(baseState({ deck: deck('AAA') as never }));
        assert.equal(h.el('#deck-panel').classList.contains('hidden'), false);
        await flush();
      },
    );

    await t.test(
      '竞技场选秀没有候选（F2-10）：舞台出原因胶囊 + 主窗参考榜指引，不再整片消失',
      () => {
        const drafting = (over: Record<string, unknown>, settings: Record<string, unknown> = {}) =>
          baseState({
            hs: { scene: 'DRAFT', ...over },
            settings,
          });
        const pill = (): HTMLElement | null =>
          ctx.document.querySelector(
            '#arena-draft-stage .arena-draft-miss',
          ) as unknown as HTMLElement | null;
        h.show(drafting({ memReader: { attached: true, arenaMiss: 'DraftDisplay:noInst' } }));
        const stage = h.el('#arena-draft-stage');
        assert.equal(stage.classList.contains('hidden'), false, '没有候选时舞台整片隐藏了');
        assert.ok(pill(), '缺原因胶囊');
        const text = (pill()!.textContent ?? '').trim();
        assert.ok(text.includes(ZH['arena.missNoCandidates']!), text);
        assert.ok(text.includes(ZH['arena.missRefHint']!), `缺主窗参考榜指引：${text}`);
        h.show(drafting({ memReader: { attached: false, accessDenied: true } }));
        assert.ok((pill()?.textContent ?? '').includes(ZH['arena.missAccessDenied']!));
        h.show(drafting({}, { memoryReaderEnabled: false }));
        assert.ok((pill()?.textContent ?? '').includes(ZH['overlay.arenaDraftNeedMemory']!));
        h.show(baseState({ deck: deck('AAA') as never }));
        assert.ok(h.el('#arena-draft-stage').classList.contains('hidden'), '离开选秀要收起');
      },
    );

    await sleep(30);
  });
});
