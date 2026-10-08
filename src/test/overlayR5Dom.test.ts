/**
 * 第三波（r5）悬浮层包的入口接线用例：起**真正的悬浮层入口**（fixtures/overlayHost.ts，Tauri 替身），
 * 像宿主一样推 state 帧 / 热键事件，断言真 DOM。
 *
 * 一个文件一个入口（入口是页级单例，同进程二次 import 会串状态）：各条按场景顺序推进，每条开头
 * 整帧推一份自己的 state（不依赖上一条留下的数据），结束前把热键收起的面板放回来。
 * happy-dom 不加载样式表：涉及 CSS 的断言另见 overlayUiLocks / tokens 等样式锁。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import type {
  AppSettings,
  AppState,
  BgVM,
  CardVM,
  DeckVM,
  GameVM,
  OppVM,
  SettingRowSchema,
} from '../shared/contract/index.js';

/**
 * 设置页行表：r15 起唯一来源是宿主 `settings_ui_schema().rows`（TS `settingsMeta.SETTING_ROWS` 随主窗删除），
 * 经 ts_contract 生成的对拍向量读（宿主改行表不 bless 即红）。
 */
const SETTING_ROWS = (CONTRACT_VECTORS as unknown as { settingsUiRows: SettingRowSchema[] })
  .settingsUiRows;

const ZH = zhDict();
/** 取中文文案并填占位；键不存在直接判失败（新文案漏收录时报在这里，而不是比对出一串 undefined） */
function fill(key: string, vars: Record<string, string | number> = {}): string {
  const tpl = ZH[key];
  assert.ok(tpl, `zh-CN 缺文案键 ${key}`);
  return tpl.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));
}

const MATCH_AT = 1_758_600_000_000;

function game(p: Partial<GameVM> = {}): GameVM {
  return {
    inGame: true,
    turn: 7,
    myTurn: true,
    myThinkSec: 0,
    oppThinkSec: 0,
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    matchStartedAt: MATCH_AT,
    ...p,
  } as GameVM;
}

function deck(): DeckVM {
  const cards = [
    { cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 },
    { cardId: 'CS2_024', cost: 2, name: '寒冰箭', remaining: 1, initial: 2 },
  ] as CardVM[];
  return {
    name: '冰法',
    code: 'AAA',
    source: 'manual',
    unknownCount: 0,
    sideboards: [],
    createdCards: [],
    cards,
    totalRemaining: 3,
    handSize: 3,
    topKnown: [],
    bottomKnown: [],
  } as unknown as DeckVM;
}

function opp(p: Partial<OppVM> = {}): OppVM {
  return {
    handSize: 4,
    deckCount: 20,
    played: [{ cardId: 'CS2_032', name: '烈焰风暴', cost: 7, count: 1 }],
    summoned: [],
    hand: [],
    mulliganCount: 0,
    deck: [],
    deckImported: false,
    deckModelReliable: false,
    ...p,
  } as unknown as OppVM;
}

interface StateOver {
  settings?: Partial<AppSettings>;
  game?: Partial<GameVM>;
  hs?: Partial<AppState['hs']>;
  extra?: Partial<AppState>;
}

/** 一局构筑（天梯标准第 7 回合）：卡组两种牌、对手打出过一张 */
function constructed(over: StateOver = {}): AppState {
  const base = baseOverlayState(over.settings ?? {});
  return {
    ...base,
    hs: { ...base.hs, scene: 'GAMEPLAY', ...(over.hs ?? {}) },
    deck: deck(),
    opp: opp(),
    game: game(over.game),
    ...(over.extra ?? {}),
  } as AppState;
}

const BG_HEROES = [
  {
    heroCardId: 'TB_BaconShop_HERO_01',
    name: '我方英雄',
    health: 30,
    armor: 0,
    techLevel: 4,
    isMine: true,
    place: 2,
  },
  { heroCardId: 'TB_BaconShop_HERO_02', name: '对手甲', health: 25, armor: 2, techLevel: 3 },
];

/** 一局战棋（第 7 回合）：卡组 / 对手面板按 deckPanelHiddenForBg / oppPanelHiddenForBg 隐藏 */
function battlegrounds(over: StateOver & { bg?: Partial<BgVM> } = {}): AppState {
  const base = baseOverlayState(over.settings ?? {});
  return {
    ...base,
    hs: { ...base.hs, scene: 'GAMEPLAY', ...(over.hs ?? {}) },
    game: game({ gameType: 'GT_BATTLEGROUNDS', formatType: undefined, ...(over.game ?? {}) }),
    bg: { heroes: BG_HEROES, availableRaces: [], ...(over.bg ?? {}) } as unknown as BgVM,
    ...(over.extra ?? {}),
  } as AppState;
}

test('r5 悬浮层：面板显隐 / 告警出口 / 战棋头部等入口接线', async (t) => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const host = await bootOverlay(window, constructed());
    const el = (sel: string): HTMLElement => {
      const node = document.querySelector(sel) as HTMLElement | null;
      assert.ok(node, `文档里没有 ${sel}`);
      return node;
    };
    const hidden = (sel: string): boolean => el(sel).classList.contains('hidden');
    const tipOf = (sel: string): string => el(sel).getAttribute('data-tip') ?? '';
    const hotkey = (panel: string): Promise<void> =>
      host.emit('overlay-hotkey', { action: 'toggle-panel', panel });

    try {
      await t.test(
        'IR-F-07-r1：卡组面板被热键收起时整局告警转到对手面板告警行，卡组面板可见时不重复',
        async () => {
          const ALERT_KEYS = [
            'overlay.localUnresolved',
            'overlay.pendingOverflow',
            'overlay.logIngest',
          ];
          const alerting: StateOver = {
            game: { localUnresolved: true, pendingOverflow: true },
            hs: { logIngestError: 'bad line format' },
          };
          await host.push(() => constructed(alerting));
          assert.equal(hidden('#deck-panel'), false, '前置：卡组面板可见');
          assert.equal(hidden('#opp-panel'), false, '前置：对手面板可见');
          // ① 卡组面板可见：告警在卡组面板告警行，对手面板不重复
          assert.equal(hidden('#deck-alert'), false, '卡组面板告警行没出');
          for (const key of ALERT_KEYS)
            assert.ok(tipOf('#deck-alert').includes(ZH[key]!), `卡组面板告警缺 ${key}`);
          assert.ok(hidden('#opp-alert'), '卡组面板可见时对手面板不该重复整局告警');

          // ② 热键收起卡组面板：三条告警转到对手面板告警行（最紧要的 err 上行，其余进 +n 与提示）
          await hotkey('deck');
          assert.ok(hidden('#deck-panel'), '前置：卡组面板被热键收起');
          assert.equal(hidden('#opp-alert'), false, '卡组面板收起后整局告警没有出口');
          assert.equal(el('#opp-alert').dataset.state, 'err');
          for (const key of ALERT_KEYS)
            assert.ok(tipOf('#opp-alert').includes(ZH[key]!), `对手面板告警缺 ${key}`);
          assert.equal(el('#opp-alert .more').textContent, '+2');

          // ③ 放回卡组面板：告警回到卡组面板，对手面板不再重复
          await hotkey('deck');
          assert.equal(hidden('#deck-panel'), false);
          assert.equal(hidden('#deck-alert'), false);
          assert.ok(hidden('#opp-alert'), '卡组面板放回后对手面板仍重复显示告警');

          // ④ 战棋局：卡组 / 对手面板按战棋口径隐藏，告警走战棋面板告警行（IR-F-07 已接，这里一并锁口径）
          await host.push(() => battlegrounds(alerting));
          assert.ok(hidden('#deck-panel') && hidden('#opp-panel'));
          assert.equal(hidden('#bg-alert'), false, '战棋局整局告警没进战棋面板');
          for (const key of ALERT_KEYS)
            assert.ok(tipOf('#bg-alert').includes(ZH[key]!), `战棋面板告警缺 ${key}`);

          // ⑤ 无告警：各告警行都收起
          await host.push(() => constructed());
          assert.ok(hidden('#deck-alert') && hidden('#opp-alert'));
        },
      );

      await t.test(
        'D2-30 #4：战棋面板 #bg-sub 放「回合 N · 酒馆 T · 金币 g」三枚胶囊，金币行移出环境区；生命曲线改折线 + 两色图例',
        async () => {
          const HP_CURVE = [
            { turn: 1, mine: 40, opp: 40 },
            { turn: 3, mine: 34, opp: 38 },
            { turn: 5, mine: 28, opp: 30 },
          ];
          const bgOf = (turn: number, gold: number): AppState =>
            battlegrounds({
              game: { turn },
              bg: {
                gold,
                goldNext: 2,
                bloodGemAtk: 2,
                bloodGemHealth: 3,
                availableRaces: ['BEAST', 'MURLOC'],
                hpCurve: HP_CURVE,
              },
            });
          await host.push(() => bgOf(13, 7));
          assert.equal(hidden('#bg-panel'), false, '前置：战棋面板可见');
          const subChips = (): string[] =>
            [...document.querySelectorAll('#bg-sub .sub-chip')].map((e) => e.textContent ?? '');
          // ① 头部三枚胶囊，次序即拍板口径：回合（半回合 13 → 第 7 轮）· 酒馆（我方英雄等级）· 金币
          assert.deepEqual(subChips(), [
            fill('bg.turnLabel', { n: 7 }),
            fill('bg.subTavern', { n: 4 }),
            fill('bg.gold', { n: 7 }),
          ]);
          // 下回合金币 / 血宝石放不进胶囊：完整一句进金币胶囊的说明
          assert.equal(
            tipOf('#bg-sub .bg-sub-gold'),
            [
              fill('bg.gold', { n: 7 }),
              fill('bg.goldNext', { n: 2 }),
              fill('bg.bloodGem', { atk: 2, hp: 3 }),
            ].join(' · '),
          );
          // ② 金币行从环境区移除（环境区只剩部落等行；金币不再出现两处）
          assert.equal(document.querySelector('#bg-main .bg-gold-row'), null, '环境区仍有金币行');
          const env = el('#bg-main .bg-env');
          assert.ok(!(env.textContent ?? '').includes(fill('bg.gold', { n: 7 })), '金币仍在环境区');
          // ③ 生命曲线：折线（我方 / 对手两条 polyline），不再是柱对；两色图例带最新值
          const curve = el('#bg-main .bg-hp-curve');
          assert.equal(curve.querySelectorAll('.bg-hp-col').length, 0, '仍是柱对（像条形码）');
          const mine = curve.querySelector('svg polyline.me');
          const oppLine = curve.querySelector('svg polyline.opp');
          assert.ok(mine && oppLine, '生命曲线不是我方 / 对手两条折线');
          assert.equal((mine.getAttribute('points') ?? '').trim().split(/\s+/).length, 3);
          assert.equal((oppLine.getAttribute('points') ?? '').trim().split(/\s+/).length, 3);
          const legend = curve.querySelector('.bg-hp-legend');
          assert.ok(legend, '生命曲线没有图例');
          const legendText = legend.textContent ?? '';
          assert.ok(
            legendText.includes(`${ZH['bg.myBoard']} 28`),
            `图例缺我方最新值：${legendText}`,
          );
          assert.ok(
            legendText.includes(`${ZH['bg.oppBoard']} 30`),
            `图例缺对手最新值：${legendText}`,
          );
          assert.ok(legend.querySelector('.k-me') && legend.querySelector('.k-opp'), '图例缺色标');

          // ④ 只变金币：胶囊跟着变，英雄列表不整建（同一个节点）
          const heroRow = el('#bg-main .bg-hero-row');
          await host.push(() => bgOf(13, 9));
          assert.equal(el('#bg-sub .bg-sub-gold').textContent, fill('bg.gold', { n: 9 }));
          assert.equal(el('#bg-main .bg-hero-row'), heroRow, '金币变化整建了英雄列表');
          // ⑤ 只变回合：回合不在战棋主区指纹里，头部胶囊也要跟上
          await host.push(() => bgOf(15, 9));
          assert.equal(subChips()[0], fill('bg.turnLabel', { n: 8 }));
          // ⑥ 没有数据的那一枚不出（不留空胶囊）
          await host.push(() =>
            battlegrounds({ game: { turn: 3 }, bg: { heroes: [BG_HEROES[1]!] } as Partial<BgVM> }),
          );
          assert.deepEqual(subChips(), [fill('bg.turnLabel', { n: 2 })]);
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-F-13：卡组面板里「今日 W-L」只出现一处（底栏「今日」胶囊，§6.1 槽⑦）',
        async () => {
          const session = {
            wins: 5,
            losses: 3,
            tied: 0,
            bgGames: 2,
            bgAvgPlace: 3.5,
            bgTop1: 0,
            bgTop4: 1,
            bgRatingDelta: 20,
          };
          await host.push(() =>
            constructed({
              settings: { showSession: true },
              extra: { session } as Partial<AppState>,
            }),
          );
          const today = fill('session.today', { w: 5, l: 3 });
          const panelText = el('#deck-panel').textContent ?? '';
          assert.equal(
            panelText.split(today).length - 1,
            1,
            `「${today}」在卡组面板里出现了不止一次`,
          );
          // 留下的是底栏胶囊：战棋四项进它的键值表说明（§6.1 槽⑦）
          const pill = el('#deck-footer .foot-pill.today');
          assert.equal(pill.textContent, today);
          assert.ok(
            (pill.getAttribute('data-tip-kv') ?? '').includes(ZH['session.bgAvg']!.split(' ')[0]!),
          );
          assert.equal(
            document.querySelector('#deck-body .session-recap'),
            null,
            '正文里仍有今日会话行',
          );
          // 关掉会话摘要：一处都不出
          await host.push(() =>
            constructed({
              settings: { showSession: false },
              extra: { session } as Partial<AppState>,
            }),
          );
          assert.ok(!(el('#deck-panel').textContent ?? '').includes(today));
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-F-15：窗壳每帧注入 --overlay-font-scale（奥秘浮窗 / 手牌标记层 / 卡牌弹层的字号跟着「字号」走）',
        async () => {
          const rootVar = (): string =>
            document.documentElement.style.getPropertyValue('--overlay-font-scale').trim();
          await host.push(() => constructed({ settings: { overlayFontScale: 1.15 } }));
          assert.equal(rootVar(), '1.15', '字号倍率没注入：浮窗与标记层吃不到「字号」');
          // 面板本身走行内 px（overlayFontPx），与注入值同源
          assert.equal(el('#deck-panel').style.fontSize, `${Math.round(13 * 1.15)}px`);
          await host.push(() => constructed({ settings: { overlayFontScale: 0.9 } }));
          assert.equal(rootVar(), '0.9');
          await host.push(() => constructed());
          assert.equal(rootVar(), '1');
        },
      );

      await t.test(
        'IR-F-18：热键收起的面板只管本局——同一局内保持收起，下一局开始时复位（不跨局、不跨天残留）',
        async () => {
          await host.push(() => constructed());
          await hotkey('opp');
          await hotkey('deck');
          assert.ok(hidden('#opp-panel') && hidden('#deck-panel'), '前置：两块面板被热键收起');
          // 同一局的后续帧：保持收起（热键收起不落盘，也不因为推了新帧就弹回来）
          await host.push(() => constructed({ game: { turn: 9, myTurn: false } }));
          assert.ok(hidden('#opp-panel') && hidden('#deck-panel'), '同一局内热键收起被复位了');
          // 这一局结束（结算画面）：仍算本局
          await host.push(() => constructed({ game: { inGame: false, turn: 9, result: 'WON' } }));
          assert.ok(hidden('#opp-panel'), '结算画面就把热键收起复位了');
          // 下一局开局：复位，面板按设置照常显示（此前整个进程生命周期都不复位，设置页却显示开启）
          await host.push(() =>
            constructed({ game: { turn: 1, matchStartedAt: MATCH_AT + 900_000 } }),
          );
          assert.equal(hidden('#opp-panel'), false, '下一局对手面板仍被上一局的热键收着');
          assert.equal(hidden('#deck-panel'), false, '下一局卡组面板仍被上一局的热键收着');
          // 新一局里再按，照样只收这一局
          await hotkey('opp');
          assert.ok(hidden('#opp-panel'));
          await hotkey('opp');
          assert.equal(hidden('#opp-panel'), false);
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-G1c-07：工具条「不透明度」档位落在设置页滑杆的 step 栅格上（点选后设置页回显不再被吸附走样）',
        async () => {
          await host.push(() => constructed());
          const ctl = SETTING_ROWS.find((r) => r.key === 'overlayOpacity')?.control;
          assert.ok(ctl && ctl.kind === 'range', '设置页没有不透明度滑杆行');
          const { min, max, step } = ctl;
          const onGrid = (v: number): boolean => {
            const k = (v - min) / step;
            return v >= min - 1e-9 && v <= max + 1e-9 && Math.abs(k - Math.round(k)) < 1e-6;
          };
          const btn = el('#deck-panel [data-tool="adjust"]');
          const pop = el('#deck-tools-pop');
          if (!pop.classList.contains('hidden')) btn.click();
          btn.click();
          assert.equal(pop.classList.contains('hidden'), false, '「调整」弹层没打开');
          const cells = [
            ...pop.querySelectorAll('.trow:first-child .steps > span'),
          ] as unknown as HTMLElement[];
          assert.ok(cells.length >= 3, `不透明度档位只扫到 ${cells.length} 格，扫描不作数`);
          const values = cells.map((c) => Number(c.textContent) / 100);
          const off = values.filter((v) => !onGrid(v));
          assert.deepEqual(
            off,
            [],
            `这些档位不在设置页 step ${step} 的栅格上（选中后滑杆吸附到别的值）`,
          );
          // 两端与设置页一致；点一格写的就是那一格的值
          assert.equal(values[0], min);
          assert.equal(values.at(-1), max);
          const before = host.count('set_setting');
          cells[1]!.click();
          await host.settle();
          assert.equal(host.count('set_setting'), before + 1);
          const patch = host.calls.filter((c) => c.cmd === 'set_setting').at(-1)?.args?.patch as
            Record<string, number> | undefined;
          assert.ok(
            patch && onGrid(patch.overlayOpacity!),
            `写入的不透明度不在栅格上：${JSON.stringify(patch)}`,
          );
          btn.click();
          assert.ok(pop.classList.contains('hidden'));
        },
      );

      await t.test(
        'IR-F-16：「已预备」进手牌标记层与图例（与对手面板行同一枚图标，且不再借用 HUD 的法力图标），具名池进标记说明',
        async () => {
          const hand = [
            {
              turn: 4,
              origin: 'drawn',
              pos: 1,
              cardId: 'CS2_029',
              name: '火球术',
              cost: 4,
              prepared: true,
            },
            {
              turn: 6,
              origin: 'created',
              pos: 2,
              creatorCardId: 'EX1_050',
              poolKey: 'CONCOCTIONS',
            },
          ] as unknown as OppVM['hand'];
          await host.push(() =>
            constructed({ extra: { opp: opp({ handSize: 2, hand }) } as Partial<AppState> }),
          );
          const hrefs = (root: Element | null, sel: string): string[] =>
            [...(root?.querySelectorAll(sel) ?? [])].map((u) => u.getAttribute('href') ?? '');
          // ① 对手面板行：预备标记不再是 i-mana（那是 HUD 法力胶囊的图标，语义撞车）
          const rows = [...document.querySelectorAll('#opp-body .row[data-opp-hand]')];
          assert.equal(rows.length, 2, '前置：对手手牌两行');
          const rowMarks = hrefs(rows[0]!, '.marks svg use');
          assert.equal(rowMarks.length, 1, `预备牌行应只有一枚标记：${rowMarks.join(',')}`);
          const prepIcon = rowMarks[0]!;
          assert.notEqual(prepIcon, '#i-mana', '「已预备」仍借用 HUD 的法力图标');
          // ② 手牌标记层：预备牌的胶囊带同一枚图标，说明里写明「已预备」
          const chips = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')];
          assert.equal(chips.length, 2, '前置：标记层两枚胶囊');
          const prep = chips[0]!.querySelector('.ohm-prep');
          assert.ok(prep, '标记层胶囊没有「已预备」标记');
          assert.deepEqual(hrefs(prep, 'svg use'), [prepIcon], '标记层与面板行的预备图标不同源');
          const kv0 = chips[0]!.getAttribute('data-tip-kv') ?? '';
          assert.ok(kv0.includes(ZH['legend.mark.prepared']!), `标记说明缺「已预备」：${kv0}`);
          assert.ok(kv0.includes(ZH['overlay.oppHandPrepared']!), '标记说明缺预备的含义');
          assert.equal(chips[1]!.querySelector('.ohm-prep'), null, '没预备的牌不该挂预备标记');
          // ③ 具名生成池：标记说明里给出池名（药剂），与面板行同口径
          const kv1 = chips[1]!.getAttribute('data-tip-kv') ?? '';
          assert.ok(kv1.includes(ZH['pool.CONCOCTIONS']!), `标记说明缺具名池：${kv1}`);
          assert.ok(kv1.includes(ZH['pop.possiblePool']!), '具名池那一行缺标签');
          // ④ 图例：标记一栏补「已预备」，图标与面板行 / 标记层一致
          el('#deck-panel [data-tool="legend"]').click();
          const legendRows = [...document.querySelectorAll('#card-pop .legend-row')];
          const prepRow = legendRows.find((r) => r.textContent === ZH['legend.mark.prepared']);
          assert.ok(prepRow, '图例里没有「已预备」');
          assert.deepEqual(hrefs(prepRow, 'svg use'), [prepIcon], '图例的预备图标与面板行不一致');
          document.dispatchEvent(new window.Event('pointerdown', { bubbles: true }) as never);
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-F-17：三选一舞台统计全缺（云统计关 / 拉取失败）时出一枚原因胶囊，不再画三格全「—」',
        async () => {
          const bare = [
            { cardId: 'CS2_029', name: '火球术', cost: 4 },
            { cardId: 'CS2_033', name: '水元素', cost: 4 },
            { cardId: 'LOOT_062', name: '狗头人地卜师', cost: 2 },
          ];
          const drafting = (cloudStatsEnabled: boolean, cards: object[]): AppState => {
            const base = baseOverlayState({ memoryReaderEnabled: true, cloudStatsEnabled });
            return {
              ...base,
              hs: {
                ...base.hs,
                scene: 'DRAFT',
                arenaOffer: { source: 'memory', statsMode: 'normal', cards },
              },
            } as unknown as AppState;
          };
          const miss = (): HTMLElement | null =>
            document.querySelector('#arena-draft-options .arena-draft-miss') as HTMLElement | null;
          const widgets = (): number =>
            document.querySelectorAll('#arena-draft-options .arena-draft-card-widget').length;
          // ① 云统计关着：原因胶囊指向开关，三格「—」不再画
          await host.push(() => drafting(false, bare));
          assert.equal(hidden('#arena-draft-stage'), false, '前置：选秀舞台在屏上');
          assert.ok(miss(), '统计全缺时舞台没有原因胶囊（只有三格横杠）');
          assert.ok(
            (miss()!.textContent ?? '').includes(ZH['arena.offerNeedCloud']!),
            miss()!.textContent ?? '',
          );
          assert.equal(widgets(), 0, '统计全缺时不该再画三格全「—」');
          // ② 云统计开着但没拉到 / 本池无样本：换一句原因
          await host.push(() => drafting(true, bare));
          assert.ok(miss(), '云统计开着但无数据时舞台没有原因胶囊');
          assert.ok(
            (miss()!.textContent ?? '').includes(fill('arena.statsMissNoData')),
            miss()!.textContent ?? '',
          );
          assert.equal(widgets(), 0);
          // ③ 有统计：照常三格评分，不挂原因胶囊
          const scored = bare.map((c, i) => ({
            ...c,
            n: 1200,
            drawnImpact: 0.5 - i,
            pickRate: 40 + i,
          }));
          await host.push(() => drafting(true, scored));
          assert.equal(widgets(), 3, '有统计时三格评分没回来');
          assert.equal(miss(), null, '有统计时不该挂原因胶囊');
          await host.push(() => constructed());
          assert.ok(hidden('#arena-draft-stage'));
        },
      );

      await t.test(
        'IR-F-21：奥秘候选行专家面板与普通模式浮窗同一套构建（触发 chip / 仅手动 / 条件型 / 已确认行说明逐项一致）',
        async () => {
          const secrets = {
            count: 1,
            known: [{ cardId: 'EX1_611', name: '冰冻陷阱', cost: 2 }],
            candidates: [
              {
                cardId: 'EX1_287',
                name: '法术反制',
                cost: 3,
                possible: true,
                triggers: ['SPELL_PLAYED'],
              },
              {
                cardId: 'EX1_294',
                name: '镜像实体',
                cost: 3,
                possible: true,
                triggers: ['MINION_PLAYED'],
                conditional: true,
              },
              {
                cardId: 'EX1_289',
                name: '寒冰护体',
                cost: 3,
                possible: false,
                manual: true,
                manualOnly: true,
              },
            ],
          };
          // 换一个本局键：专家档新一局全展开（奥秘助手不被上一局的折叠态压住）
          const at = MATCH_AT + 1_800_000;
          const signature = (row: Element): Record<string, unknown> => ({
            id: row.getAttribute('data-card-id'),
            cls: row.className.split(/\s+/).filter(Boolean).sort().join(' '),
            trigs: row.querySelector('.secret-trigs')?.outerHTML ?? '',
            marks: [...row.querySelectorAll('.marks svg use')].map((u) => u.getAttribute('href')),
            tip: row.getAttribute('data-tip') ?? '',
            role: row.getAttribute('role'),
          });
          await host.push(() =>
            constructed({
              settings: { uiMode: 'expert' },
              game: { matchStartedAt: at },
              extra: { secrets } as Partial<AppState>,
            }),
          );
          const panelRows = [...document.querySelectorAll('#opp-body .secret-block .secret-row')];
          assert.equal(panelRows.length, 4, '前置：专家面板奥秘助手 1 行已确认 + 3 行候选');
          await host.push(() =>
            constructed({ game: { matchStartedAt: at }, extra: { secrets } as Partial<AppState> }),
          );
          assert.equal(hidden('#secret-cands'), false, '前置：普通模式贴屏奥秘浮窗在屏上');
          const floatRows = [...document.querySelectorAll('#secret-cands .secret-row')];
          assert.equal(floatRows.length, 4);
          // 浮窗此前没有触发 chip、没有「仅手动」态、已确认行没有说明——两份实现已经漂移
          assert.ok(
            floatRows[1]!.querySelector('.secret-trigs .secret-trig'),
            '浮窗候选行没有触发 chip',
          );
          assert.deepEqual(
            floatRows.map(signature),
            panelRows.map(signature),
            '浮窗行与专家面板行构建不一致',
          );
          // 浮窗指纹含触发 / 条件 / 仅手动：只改触发条件也要重建
          const changed = {
            ...secrets,
            candidates: [
              { ...secrets.candidates[0]!, triggers: ['CARD_PLAYED'] },
              ...secrets.candidates.slice(1),
            ],
          };
          await host.push(() =>
            constructed({
              game: { matchStartedAt: at },
              extra: { secrets: changed } as Partial<AppState>,
            }),
          );
          const trig = document.querySelector(
            '#secret-cands .secret-row[data-card-id="EX1_287"] .secret-trig',
          );
          assert.equal(trig?.textContent, ZH['secretTrig.CARD_PLAYED'], '只改触发条件时浮窗没重建');
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-G1c-03：卡组胜率 / 对手副标题 / 战棋场均三处 tooltip 的切片名按界面语言显示，不再是 slug',
        async () => {
          const slugs = ['legend-diamond', 'last-patch', 'standard', 'mmr-100'];
          const noSlug = (tip: string, where: string): void => {
            for (const slug of slugs)
              assert.ok(!tip.includes(slug), `${where} 仍是 slug「${slug}」：${tip}`);
          };
          const cloudConstructed = {
            source: 'Firestone',
            format: 'standard',
            rank: 'legend-diamond',
            time: 'last-patch',
            aggregate: true,
            fetchedAt: MATCH_AT,
          };
          // ① 卡组面板胜率（概率列的提示，overlayMath.metaSampleSuffix）
          await host.push(() =>
            constructed({
              extra: {
                metaStats: { CS2_029: { wr: 55.5, wrN: 1200, wrSliced: true, wrReliable: true } },
                metaStatsSources: { CS2_029: { wr: 'cloud' } },
                cloud: { constructed: cloudConstructed },
              } as unknown as Partial<AppState>,
            }),
          );
          const pctTip = tipOf('#deck-body .row[data-card-id="CS2_029"] .pct');
          for (const want of [
            ZH['ft.FT_STANDARD']!,
            ZH['slice.legend-diamond']!,
            ZH['slice.last-patch']!,
          ])
            assert.ok(pctTip.includes(want), `卡组胜率提示缺「${want}」：${pctTip}`);
          noSlug(pctTip, '卡组胜率提示');
          // ② 对手副标题：原型环境胜率下面那行切片（cloud.slice）
          await host.push(() =>
            constructed({
              extra: {
                opp: opp({
                  klass: 'MAGE',
                  archetype: { name: '快攻法', matchedCount: 6, cloudKey: 'aggro-mage' },
                } as unknown as Partial<OppVM>),
                cloud: {
                  constructed: cloudConstructed,
                  archetypes: { 'aggro-mage': { wr: 52.3, n: 3400 } },
                },
              } as unknown as Partial<AppState>,
            }),
          );
          const subTip = tipOf('#opp-sub');
          assert.ok(subTip.includes(ZH['slice.legend-diamond']!), `对手副标题缺段位名：${subTip}`);
          assert.ok(subTip.includes(ZH['slice.last-patch']!), `对手副标题缺时间窗名：${subTip}`);
          noSlug(subTip, '对手副标题提示');
          // ③ 战棋英雄场均（cloud.bgSlice）：mmr / time 两个切片
          await host.push(() =>
            battlegrounds({
              settings: { bgMmrSlice: 'mmr-100', bgTimeSlice: 'last-patch' },
              bg: {
                heroes: [{ ...BG_HEROES[0]!, avgPlace: 4.12, top4Pct: 52, cloudN: 900 }],
              } as unknown as Partial<BgVM>,
            }),
          );
          const avgTip = tipOf('#bg-main .bg-cloud-avg');
          assert.ok(avgTip.includes(fill('slice.mmr-100')), `战棋场均提示缺分段名：${avgTip}`);
          assert.ok(avgTip.includes(ZH['slice.last-patch']!), `战棋场均提示缺时间窗名：${avgTip}`);
          noSlug(avgTip, '战棋场均提示');
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-G1c-04：卡组胜率回落到原型总表（wrSliced=false）时不再标「后手 · 对阵 X」，wrReliable=false 标样本少；留牌胜率按自己的切片标',
        async () => {
          const cloudConstructed = {
            source: 'Firestone',
            format: 'standard',
            rank: 'legend-diamond',
            time: 'last-patch',
            aggregate: false,
            archetypeName: 'Aggro Mage',
            matchedCards: 8,
            coinPlay: 'coin',
            opponentClass: 'mage',
            fetchedAt: MATCH_AT,
          };
          const coin = ZH['meta.cloudSliceCoin']!;
          const vs = fill('meta.cloudSliceVs', { class: ZH['class.MAGE']! });
          const deckWith = (meta: Record<string, unknown>): AppState =>
            constructed({
              extra: {
                metaStats: { CS2_029: meta },
                metaStatsSources: { CS2_029: { wr: 'cloud' } },
                cloud: { constructed: cloudConstructed },
              } as unknown as Partial<AppState>,
            });
          const pctTip = (): string => tipOf('#deck-body .row[data-card-id="CS2_029"] .pct');
          // ① 切片命中（先后手 / 对阵职业都用上了）：提示照标切片
          await host.push(() =>
            deckWith({ wr: 55.5, wrN: 1200, wrSliced: true, wrReliable: true }),
          );
          assert.ok(
            pctTip().includes(coin) && pctTip().includes(vs),
            `切片命中却没标切片：${pctTip()}`,
          );
          // ② 从非切片总表补回（wrSliced=false）：不得再标「后手 · 对阵法师」
          await host.push(() =>
            deckWith({ wr: 54.1, wrN: 9000, wrSliced: false, wrReliable: true }),
          );
          assert.ok(pctTip().includes('Aggro Mage'), `前置：胜率来源行在：${pctTip()}`);
          assert.ok(!pctTip().includes(coin), `回落总表的胜率仍标「${coin}」：${pctTip()}`);
          assert.ok(!pctTip().includes(vs), `回落总表的胜率仍标「${vs}」：${pctTip()}`);
          // ③ 样本不可信（wrReliable=false）：胜率行标「样本少」
          await host.push(() => deckWith({ wr: 60, wrN: 12, wrSliced: true, wrReliable: false }));
          assert.ok(pctTip().includes(ZH['state.lowSample']!), `不可信胜率没标样本少：${pctTip()}`);

          // ④ 留牌格：留牌率走切片、留牌胜率是总表补回——这一行不能再按留牌率的切片标「后手」
          const mullWith = (meta: Record<string, unknown>): AppState => {
            const base = constructed({
              game: { turn: 1, myTurn: false, duringMulligan: true, coinPlay: 'coin' },
              extra: {
                metaStats: { CS2_029: meta },
                metaStatsSources: { CS2_029: { mullKeep: 'cloud', mullWr: 'cloud' } },
                cloud: { constructed: cloudConstructed },
              } as unknown as Partial<AppState>,
            });
            return {
              ...base,
              deck: {
                ...base.deck!,
                mulliganHand: [
                  { cardId: 'CS2_029', name: '火球术', cost: 4, pos: 1 },
                  { cardId: 'CS2_033', name: '水元素', cost: 4, pos: 2 },
                  { cardId: 'LOOT_062', name: '狗头人地卜师', cost: 2, pos: 3 },
                ],
              } as unknown as DeckVM,
            };
          };
          const mullTip = (): string =>
            el('#mulligan-options .mulligan-card-widget[data-card-id="CS2_029"]').getAttribute(
              'data-tip',
            ) ?? '';
          const keep = {
            mullKeep: 70,
            mullKeepN: 5200,
            mullKeepReliable: true,
            mullKeepSliced: true,
          };
          await host.push(() => mullWith({ ...keep, mullWr: 55, mullWrSliced: true }));
          assert.ok(mullTip().includes(coin), `留牌两项都走切片却没标切片：${mullTip()}`);
          await host.push(() => mullWith({ ...keep, mullWr: 56, mullWrSliced: false }));
          assert.ok(!mullTip().includes(coin), `留牌胜率回落总表仍标「${coin}」：${mullTip()}`);
          await host.push(() => constructed());
        },
      );

      await t.test(
        'IR-C-14（悬浮层尾巴）：竞技场对局表外 / 样本不足的牌，卡牌大图的 meta 行写「胜率 —（竞技场样本不足）」；云统计关 / 无竞技场表时不写',
        async () => {
          host.reply('get_card_details', {
            card: { cardId: 'CS2_029', name: '火球术', cost: 4 },
            related: [],
            parents: [],
          });
          const withMeta = (meta: Record<string, unknown>, gameType = 'GT_ARENA'): AppState =>
            constructed({
              game: { gameType },
              extra: { metaStats: { CS2_029: meta } } as unknown as Partial<AppState>,
            });
          // 点卡组行钉住大图，读 meta 行；读完用一次锁定翻转收起（IR-F-06：锁上那一帧收起钉住的大图）
          const popMeta = async (state: AppState): Promise<string | null> => {
            await host.push(() => state);
            el('#deck-body .row[data-deck-main][data-card-id="CS2_029"]').click();
            await host.settle();
            assert.equal(hidden('#card-pop'), false, '点击卡组行没弹出大图');
            const line = document.querySelector('#card-pop .pop-meta:not(.pop-pin-note)');
            const text = line ? (line.textContent ?? '') : null;
            await host.push((s) => ({
              ...s,
              settings: { ...s.settings, clickThroughLocked: true },
            }));
            assert.ok(hidden('#card-pop'), '前置：锁定翻转收起大图');
            await host.push((s) => ({
              ...s,
              settings: { ...s.settings, clickThroughLocked: false },
            }));
            return text;
          };
          // ① 竞技场对局、宿主已清掉构筑 wr 并标 wrReliable=false（表外 / 样本 < 门槛）：写明原因
          const low = await popMeta(withMeta({ wrReliable: false, wrN: 12 }));
          assert.ok(low !== null, '竞技场样本不足的牌，大图上连 meta 行都没有（只剩「—」或空白）');
          assert.ok(
            low.includes(fill('meta.wrArenaLowSample')),
            `meta 行没注明竞技场样本不足：${low}`,
          );
          // ② 云统计关着 / 没有竞技场表：宿主只清 wr、不标 wrReliable=false —— 不写「样本不足」
          const noTable = await popMeta(withMeta({ mullKeep: 61 }));
          assert.ok(
            !(noTable ?? '').includes(fill('meta.wrArenaLowSample')),
            `没有竞技场表时不该写样本不足：${noTable}`,
          );
          // ③ 非竞技场对局：同样的标记不按竞技场口径解释
          const ranked = await popMeta(withMeta({ wrReliable: false, wrN: 12 }, 'GT_RANKED'));
          assert.ok(
            !(ranked ?? '').includes(fill('meta.wrArenaLowSample')),
            `天梯对局写成了竞技场样本不足：${ranked}`,
          );
          await host.push(() => constructed());
        },
      );

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
