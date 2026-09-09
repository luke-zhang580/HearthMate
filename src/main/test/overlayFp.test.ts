/**
 * 悬浮层指纹切片与原位 patch 纯逻辑（2026-09 审阅 O 组）。
 * 渲染层无测试框架：切片抽到 src/shared/overlay.ts，这里做「改字段 → 指纹必变」表驱动锁定，
 * 一次拦住 O-01 / O-04 / O-06 / O-20 这一类「render 读到的字段不在指纹里」的回归。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  bgCombatFpSlice,
  bgCombatOppColumn,
  bgMainFpSlice,
  cardLinkedToOppSet,
  contentFingerprint,
  counterBadgeTitle,
  countersPatchPlan,
  errorText,
  fitMoreTotal,
  fitPopExtraRows,
  handMarksFpSlice,
  invalidateFps,
  makeScopedSlot,
  nextIgnoreSend,
  oppCreatedLinkKeySet,
  oppPanelFpSlice,
  popArtMaxHeightVh,
  ratioPosState,
  synergyKeySet,
  synergyLinked,
  turnProgressScale,
  turnTickDelayMs,
  turnTimerShouldRun,
  type BgCombatLocalState,
  type HandMarksFpInput,
  type OppPanelFpInput,
} from '../../shared/overlay.js';

const fp = (slice: unknown): string => contentFingerprint(slice)!;

/** 表驱动：对 base 施加每个 mutation 后指纹必须与 base 不同 */
function assertEveryFieldChangesFp<T>(
  name: string,
  base: () => T,
  slice: (input: T) => unknown,
  mutations: Record<string, (input: T) => void>,
): void {
  const baseFp = fp(slice(base()));
  // 切片稳定：同样输入两次指纹相同
  assert.equal(fp(slice(base())), baseFp, `${name}: 切片不稳定`);
  for (const [field, mutate] of Object.entries(mutations)) {
    const input = base();
    mutate(input);
    assert.notEqual(fp(slice(input)), baseFp, `${name}: 改 ${field} 后指纹未变（指纹漏项）`);
  }
}

/* ---------- O-01：早退分支清指纹 ---------- */

test('invalidateFps：默认全清；指定键只清指定；未知键忽略', () => {
  const store = { deck: 'a', opp: 'b', hand: 'c', arena: 'd' };
  assert.deepEqual(invalidateFps(store, ['hand', 'arena']), ['hand', 'arena']);
  assert.deepEqual(store, { deck: 'a', opp: 'b', hand: '', arena: '' });
  const all = { deck: 'a', opp: 'b' };
  assert.deepEqual(invalidateFps(all).sort(), ['deck', 'opp']);
  assert.deepEqual(all, { deck: '', opp: '' });
  const partial: Record<string, string> = { hand: 'x' };
  assert.deepEqual(invalidateFps(partial, ['nope', 'hand']), ['hand']);
  assert.equal(partial.hand, '');
  // 清空后任何非空指纹都不再命中「跳过重建」
  assert.notEqual(fp({ hand: [1] }), partial.hand);
});

/* ---------- O-02：兜底文案 ---------- */

test('errorText：Error 取 message，字符串原样，空值 / 空对象回退', () => {
  assert.equal(errorText(new Error('boom')), 'boom');
  assert.equal(errorText(new TypeError('')), 'TypeError');
  assert.equal(errorText('ipc closed'), 'ipc closed');
  assert.equal(errorText(''), 'Unknown error');
  assert.equal(errorText(undefined), 'Unknown error');
  assert.equal(errorText(null, 'x'), 'x');
  assert.equal(errorText({}), 'Unknown error');
  assert.equal(errorText({ code: 7 }), '{"code":7}');
  const cyc: Record<string, unknown> = {};
  cyc.self = cyc;
  assert.equal(errorText(cyc), 'Unknown error');
});

/* ---------- O-04：战棋「上次战斗」本地状态切片 ---------- */

type CombatState = BgCombatLocalState<{ cardId: string }, { win: number }>;
const combatBase = (): CombatState => ({
  bgCombatCollapsed: false,
  bgResimMode: true,
  bgResimMine: [{ cardId: 'A' }],
  bgResimOpp: null,
  bgResimOdds: null,
  bgResimStatus: 'idle',
  bgBoardIoOpen: false,
  bgBoardIoText: '',
  bgBoardIoMsg: '',
});

test('bgCombatFpSlice：每个本地状态字段（含 bgResimStatus）都进指纹', () => {
  assertEveryFieldChangesFp('bgCombatFpSlice', combatBase, bgCombatFpSlice, {
    bgCombatCollapsed: (s) => (s.bgCombatCollapsed = true),
    bgResimMode: (s) => (s.bgResimMode = false),
    bgResimMine: (s) => (s.bgResimMine = [{ cardId: 'B' }]),
    bgResimOpp: (s) => (s.bgResimOpp = [{ cardId: 'C' }]),
    bgResimOdds: (s) => (s.bgResimOdds = { win: 50 }),
    // O-04 本体：odds 已为 null 时进入 loading，以及请求失败进入 error，都必须换指纹
    'bgResimStatus=loading': (s) => (s.bgResimStatus = 'loading'),
    'bgResimStatus=error': (s) => (s.bgResimStatus = 'error'),
    bgBoardIoOpen: (s) => (s.bgBoardIoOpen = true),
    bgBoardIoText: (s) => (s.bgBoardIoText = '{}'),
    bgBoardIoMsg: (s) => (s.bgBoardIoMsg = 'x'),
  });
  // 键序固定（主区指纹展开时与其它字段不串位）
  assert.deepEqual(Object.keys(bgCombatFpSlice(combatBase())), [
    'bgCombatCollapsed',
    'bgResimMode',
    'bgResimMine',
    'bgResimOpp',
    'bgResimOdds',
    'bgResimStatus',
    'bgBoardIoOpen',
    'bgBoardIoText',
    'bgBoardIoMsg',
  ]);
});

/* ---------- O-20：战棋主区切片含 bgMmrSlice / bgTimeSlice ---------- */

type MainInput = Parameters<typeof bgMainFpSlice<{ heroes: string[] }, CombatState>>[0];
const mainBase = (): MainInput => ({
  lang: 'zh-CN',
  bg: { heroes: ['H1'] },
  showBgPanel: true,
  showBgSim: true,
  bgMmrSlice: 'mmr-100',
  bgTimeSlice: 'last-patch',
  combat: combatBase(),
});

test('bgMainFpSlice：lang / bg / 开关 / MMR 与时间切片 / 战斗本地状态都进指纹', () => {
  assertEveryFieldChangesFp('bgMainFpSlice', mainBase, bgMainFpSlice, {
    lang: (s) => (s.lang = 'en-US'),
    bg: (s) => (s.bg = { heroes: ['H1', 'H2'] }),
    showBgPanel: (s) => (s.showBgPanel = false),
    showBgSim: (s) => (s.showBgSim = false),
    // O-20 本体：两者渲染进英雄场均 tooltip
    bgMmrSlice: (s) => (s.bgMmrSlice = 'mmr-50'),
    bgTimeSlice: (s) => (s.bgTimeSlice = 'past-seven'),
    'combat.bgResimStatus': (s) => (s.combat.bgResimStatus = 'error'),
    'combat.bgCombatCollapsed': (s) => (s.combat.bgCombatCollapsed = true),
  });
});

/* ---------- O-06：对手面板切片含 deckLink ---------- */

type OppInput = OppPanelFpInput<
  {
    klass?: string;
    name?: string;
    handSize: number;
    deckCount: number;
    played: string[];
    summoned: string[];
    hand?: string[];
    mulliganCount: number;
    deck: string[];
    deckImported?: boolean;
    deckModelReliable?: boolean;
    holdModelReliable?: boolean;
    holdUnknownHand?: number;
    holdPool?: number;
    archetype?: { name: string };
    guess?: string[];
    history?: { wins: number };
  },
  { count: number },
  { source: string }
>;
const oppBase = (): OppInput => ({
  lang: 'zh-CN',
  solo: null,
  opp: {
    klass: 'MAGE',
    name: 'Rival#1',
    handSize: 3,
    deckCount: 20,
    played: ['a'],
    summoned: [],
    hand: ['h1'],
    mulliganCount: 1,
    deck: ['d1'],
    deckImported: false,
    deckModelReliable: true,
    holdModelReliable: false,
    holdUnknownHand: 2,
    holdPool: 10,
    archetype: { name: 'Tempo' },
    guess: ['g1'],
    history: { wins: 1 },
  },
  deckLinkKeys: ['X1'],
  inGame: true,
  gameType: 'GT_RANKED',
  secrets: { count: 1 },
  secretsKnown: ['s1'],
  preview: false,
  effects: ['e'],
  gameChangers: ['g'],
  board: ['b'],
  grave: ['gr'],
  settings: {
    showOpponentPanel: true,
    showSecrets: true,
    showEffects: true,
    showPlayOrder: true,
    showOppHand: true,
    showOppDeckGuess: true,
    showGrave: true,
    showCounters: true,
  },
  graveCollapsed: true,
  overlayFold: { secrets: false },
  archStat: { wr: 50 },
  cloudConstructed: { source: 'x' },
});

test('oppPanelFpSlice：render 读到的每个字段（含我方牌库联动键）都进指纹', () => {
  assertEveryFieldChangesFp('oppPanelFpSlice', oppBase, oppPanelFpSlice, {
    lang: (s) => (s.lang = 'en-US'),
    solo: (s) => (s.solo = 'opp'),
    'opp.klass': (s) => (s.opp.klass = 'ROGUE'),
    'opp.name': (s) => (s.opp.name = 'Other'),
    'opp.handSize': (s) => (s.opp.handSize = 4),
    'opp.deckCount': (s) => (s.opp.deckCount = 19),
    'opp.played': (s) => (s.opp.played = ['a', 'b']),
    'opp.summoned': (s) => (s.opp.summoned = ['t']),
    'opp.hand': (s) => (s.opp.hand = ['h2']),
    'opp.mulliganCount': (s) => (s.opp.mulliganCount = 2),
    'opp.deck': (s) => (s.opp.deck = ['d2']),
    'opp.deckImported': (s) => (s.opp.deckImported = true),
    'opp.deckModelReliable': (s) => (s.opp.deckModelReliable = false),
    'opp.holdModelReliable': (s) => (s.opp.holdModelReliable = true),
    'opp.holdUnknownHand': (s) => (s.opp.holdUnknownHand = 3),
    'opp.holdPool': (s) => (s.opp.holdPool = 11),
    'opp.archetype': (s) => (s.opp.archetype = { name: 'Control' }),
    'opp.guess': (s) => (s.opp.guess = ['g2']),
    'opp.history': (s) => (s.opp.history = { wins: 2 }),
    // O-06 本体：我抽走联动牌后 chip linked 高亮必须重建
    deckLinkKeys: (s) => (s.deckLinkKeys = []),
    inGame: (s) => (s.inGame = false),
    gameType: (s) => (s.gameType = 'GT_ARENA'),
    secrets: (s) => (s.secrets = { count: 2 }),
    secretsKnown: (s) => (s.secretsKnown = ['s2']),
    preview: (s) => (s.preview = true),
    effects: (s) => (s.effects = ['e2']),
    gameChangers: (s) => (s.gameChangers = ['g2']),
    board: (s) => (s.board = ['b2']),
    grave: (s) => (s.grave = ['gr2']),
    showOpponentPanel: (s) => (s.settings.showOpponentPanel = false),
    showSecrets: (s) => (s.settings.showSecrets = false),
    showEffects: (s) => (s.settings.showEffects = false),
    showPlayOrder: (s) => (s.settings.showPlayOrder = false),
    showOppHand: (s) => (s.settings.showOppHand = false),
    showOppDeckGuess: (s) => (s.settings.showOppDeckGuess = false),
    showGrave: (s) => (s.settings.showGrave = false),
    showCounters: (s) => (s.settings.showCounters = false),
    graveCollapsed: (s) => (s.graveCollapsed = false),
    overlayFold: (s) => (s.overlayFold = { secrets: true }),
    archStat: (s) => (s.archStat = { wr: 51 }),
    cloudConstructed: (s) => (s.cloudConstructed = { source: 'y' }),
  });
});

test('oppPanelFpSlice：关掉的区块其数据不进指纹（不因不可见数据变化空转重建）', () => {
  const off = oppBase();
  off.settings.showOppHand = false;
  off.settings.showSecrets = false;
  const a = fp(oppPanelFpSlice(off));
  const b = oppBase();
  b.settings.showOppHand = false;
  b.settings.showSecrets = false;
  b.opp.hand = ['h9'];
  b.deckLinkKeys = ['Z'];
  b.secrets = { count: 9 };
  assert.equal(fp(oppPanelFpSlice(b)), a);
});

/* ---------- O-01：弧形标记条切片 ---------- */

type HandInput = HandMarksFpInput<{ cardId?: string; turn: number }[]>;
const handBase = (): HandInput => ({
  lang: 'zh-CN',
  hand: [{ cardId: 'A', turn: 1 }],
  inGame: true,
  overlayEnabled: true,
  showOppHandMarks: true,
  deckLinkKeys: ['A'],
});

test('handMarksFpSlice：手牌 / 显隐开关 / 联动键都进指纹', () => {
  assertEveryFieldChangesFp('handMarksFpSlice', handBase, handMarksFpSlice, {
    lang: (s) => (s.lang = 'en-US'),
    hand: (s) => (s.hand = [{ turn: 2 }]),
    inGame: (s) => (s.inGame = false),
    overlayEnabled: (s) => (s.overlayEnabled = false),
    showOppHandMarks: (s) => (s.showOppHandMarks = false),
    deckLinkKeys: (s) => (s.deckLinkKeys = []),
  });
});

/* ---------- O-05：退出重摆后对手列回到真实盘面 ---------- */

test('bgCombatOppColumn：只有重摆模式内才用导入的假对手盘', () => {
  const real = { turn: 6, cards: [{ cardId: 'R' }] };
  const fake = [{ cardId: 'F' }];
  assert.deepEqual(bgCombatOppColumn(true, fake, real), { turn: 6, cards: fake });
  assert.equal(bgCombatOppColumn(false, fake, real), real);
  assert.equal(bgCombatOppColumn(true, null, real), real);
  assert.deepEqual(bgCombatOppColumn(true, fake, null), { turn: 0, cards: fake });
  assert.equal(bgCombatOppColumn(false, null, null), null);
});

/* ---------- O-07：计数徽章 patch 决策 ---------- */

test('countersPatchPlan：全同 none / 只数值变 values / 集合或顺序变 rebuild', () => {
  const a = [
    { id: 'fatigue', value: '2' },
    { id: 'spellMana', value: '3 → 17' },
  ];
  assert.equal(countersPatchPlan(null, []), 'none');
  assert.equal(countersPatchPlan(null, a), 'rebuild');
  assert.equal(
    countersPatchPlan(
      a,
      a.map((x) => ({ ...x })),
    ),
    'none',
  );
  assert.equal(
    countersPatchPlan(a, [
      { id: 'fatigue', value: '3' },
      { id: 'spellMana', value: '3 → 17' },
    ]),
    'values',
  );
  assert.equal(countersPatchPlan(a, [a[0]!]), 'rebuild');
  assert.equal(countersPatchPlan(a, [a[1]!, a[0]!]), 'rebuild');
  assert.equal(countersPatchPlan(a, []), 'rebuild');
  assert.equal(countersPatchPlan([], []), 'none');
  assert.equal(counterBadgeTitle('疲劳', '2', '下次伤害'), '疲劳 · 2\n下次伤害');
  assert.equal(counterBadgeTitle('疲劳', '2', ''), '疲劳 · 2');
});

/* ---------- O-08 / O-16：进度条 scaleX 与秒表整秒对齐 ---------- */

test('turnProgressScale：0–100 → 0–1 并夹紧，非有限数归 0', () => {
  assert.equal(turnProgressScale(0), 0);
  assert.equal(turnProgressScale(50), 0.5);
  assert.equal(turnProgressScale(100), 1);
  assert.equal(turnProgressScale(140), 1);
  assert.equal(turnProgressScale(-5), 0);
  assert.equal(turnProgressScale(Number.NaN), 0);
});

test('turnTickDelayMs：对齐 startedAt 的整秒边界；跨秒瞬间恰好翻转', () => {
  const start = 1_700_000_000_123;
  // 起点后 0.4s：距离下一整秒还有 0.6s
  assert.equal(turnTickDelayMs(start + 400, start), 600);
  // 恰在整秒边界：整整 1000ms
  assert.equal(turnTickDelayMs(start + 3000, start), 1000);
  // 差 1ms 到边界
  assert.equal(turnTickDelayMs(start + 999, start), 1);
  // 无起点：按墙钟整秒
  assert.equal(turnTickDelayMs(1_000_250), 750);
  assert.equal(turnTickDelayMs(1_000_250, 0), 750);
  assert.equal(turnTickDelayMs(1_000_250, null), 750);
  // 时钟回拨（now < startedAt）也给出 (0,1000] 内的延时
  const back = turnTickDelayMs(start - 300, start);
  assert.ok(back > 0 && back <= 1000);
  // 逐跳累加不漂移：连续 5 跳都落在整秒
  let now = start + 1;
  for (let i = 0; i < 5; i++) {
    now += turnTickDelayMs(now, start);
    assert.equal((now - start) % 1000, 0);
  }
});

test('turnTimerShouldRun：局外 / 关计时 / 无起点都停，其余活', () => {
  assert.equal(turnTimerShouldRun({ inGame: true, showTimer: true, turnStartedAt: 5 }), true);
  assert.equal(turnTimerShouldRun({ inGame: true, showTimer: true, matchStartedAt: 5 }), true);
  assert.equal(turnTimerShouldRun({ inGame: false, showTimer: true, turnStartedAt: 5 }), false);
  assert.equal(turnTimerShouldRun({ inGame: true, showTimer: false, turnStartedAt: 5 }), false);
  assert.equal(turnTimerShouldRun({ inGame: true, showTimer: true }), false);
  assert.equal(
    turnTimerShouldRun({ inGame: true, showTimer: true, turnStartedAt: 0, matchStartedAt: null }),
    false,
  );
});

/* ---------- O-15：弹层裁剪 ---------- */

test('fitMoreTotal：二次裁剪累计，不用小数覆盖', () => {
  assert.equal(fitMoreTotal(undefined, 5), 5);
  assert.equal(fitMoreTotal(5, 2), 7);
  assert.equal(fitMoreTotal(Number.NaN, 2), 2);
  assert.equal(fitMoreTotal(-3, 2), 2);
  assert.equal(fitMoreTotal(4, -1), 4);
});

test('fitPopExtraRows：按一次测量算出还要删的行数，封顶 8', () => {
  assert.equal(fitPopExtraRows(0, 29), 0);
  assert.equal(fitPopExtraRows(-10, 29), 0);
  assert.equal(fitPopExtraRows(1, 29), 1);
  assert.equal(fitPopExtraRows(58, 29), 2);
  assert.equal(fitPopExtraRows(59, 29), 3);
  assert.equal(fitPopExtraRows(10_000, 29), 8);
  assert.equal(fitPopExtraRows(10, 0), 0);
});

test('popArtMaxHeightVh：按超出像素一次算出 6vh 步进的 max-height，下限 16、上限起点', () => {
  // 不超高：保持起点
  assert.equal(popArtMaxHeightVh({ overPx: 0, artPx: 500, innerH: 1000 }), 52);
  // 卡图 520px（52vh）超出 100px → 目标 420px = 42vh → 步进取整 42
  assert.equal(popArtMaxHeightVh({ overPx: 100, artPx: 520, innerH: 1000 }), 42);
  // 目标 33.5vh → 30
  assert.equal(popArtMaxHeightVh({ overPx: 185, artPx: 520, innerH: 1000 }), 30);
  // 超出极多：下限 16
  assert.equal(popArtMaxHeightVh({ overPx: 900, artPx: 520, innerH: 1000 }), 16);
  // 起点比默认小（二次调用）时不反弹回 52
  assert.equal(popArtMaxHeightVh({ overPx: 1, artPx: 300, innerH: 1000, startVh: 30 }), 24);
  // 无效输入保持起点
  assert.equal(popArtMaxHeightVh({ overPx: 50, artPx: 0, innerH: 1000 }), 52);
});

/* ---------- O-13 / O-21：协同高亮键集合 ---------- */

test('synergyKeySet / synergyLinked：CORE_/VAN_ 归一；缓存键集合足以重涂', () => {
  const keys = synergyKeySet(
    'CORE_EX1_001',
    {
      related: [{ cardId: 'VAN_EX1_002' }],
      parents: [{ cardId: 'EX1_003' }],
      dynamic: { cards: [{ cardId: 'CORE_EX1_004' }] },
    },
    'EX1_005,,CORE_EX1_006',
  );
  assert.deepEqual([...keys].sort(), [
    'EX1_001',
    'EX1_002',
    'EX1_003',
    'EX1_004',
    'EX1_005',
    'EX1_006',
  ]);
  const hoverKey = 'EX1_001';
  const linked = (elCardId?: string, elPossibleIds?: string, includeSelf = false) =>
    synergyLinked({ elCardId, elPossibleIds, hoverKey, keys, includeSelf });
  assert.equal(linked('CORE_EX1_002'), true);
  assert.equal(linked('EX1_999'), false);
  assert.equal(linked(undefined), false);
  // 自身：默认不高亮；内存读卡悬停 includeSelf 时高亮
  assert.equal(linked('EX1_001'), false);
  assert.equal(linked('VAN_EX1_001', undefined, true), true);
  // 未知生成牌的可能池含悬停卡 → 高亮
  assert.equal(linked('EX1_777', 'EX1_888,CORE_EX1_001'), true);
  assert.equal(linked('EX1_777', 'EX1_888'), false);
});

/* ---------- O-22：穿透状态去重 ---------- */

test('nextIgnoreSend：值变才发；锁翻转时重发；锁定态恒发 true', () => {
  let m = { lastSent: null, lastLocked: null } as ReturnType<typeof nextIgnoreSend>['memo'];
  let r = nextIgnoreSend(m, false, true);
  assert.deepEqual([r.send, r.value], [true, true]);
  m = r.memo;
  r = nextIgnoreSend(m, false, true);
  assert.equal(r.send, false);
  m = r.memo;
  // 锁上：最终值仍是 true，但锁翻转必须重发一次让主进程对齐
  r = nextIgnoreSend(m, true, false);
  assert.deepEqual([r.send, r.value], [true, true]);
  m = r.memo;
  r = nextIgnoreSend(m, true, false);
  assert.equal(r.send, false);
  m = r.memo;
  // 解锁：翻转 → 按位置重算并重发
  r = nextIgnoreSend(m, false, false);
  assert.deepEqual([r.send, r.value], [true, false]);
  m = r.memo;
  r = nextIgnoreSend(m, false, false);
  assert.equal(r.send, false);
  assert.deepEqual(r.memo, { lastSent: false, lastLocked: false });
});

/* ---------- O-12：比例坐标合法性 ---------- */

test('ratioPosState：{-1,-1} 默认、0–1 比例、>1 判非法而非静默回退', () => {
  assert.equal(ratioPosState(undefined), 'default');
  assert.equal(ratioPosState({ x: -1, y: -1 }), 'default');
  assert.equal(ratioPosState({ x: 0.5, y: 1 }), 'ratio');
  assert.equal(ratioPosState({ x: 0, y: 0 }), 'ratio');
  assert.equal(ratioPosState({ x: 640, y: 0.3 }), 'invalid');
  assert.equal(ratioPosState({ x: 0.3, y: 1.01 }), 'invalid');
});

/* ---------- O-14：联动键 Set ---------- */

test('oppCreatedLinkKeySet / cardLinkedToOppSet：与数组版同口径，O(1) 查找', () => {
  const set = oppCreatedLinkKeySet({
    hand: [
      { origin: 'created', cardId: 'CORE_A' },
      { origin: 'start', cardId: 'B' },
    ],
    summoned: [{ cardId: 'VAN_C', possibleCards: [{ cardId: 'D' }] }],
  });
  assert.deepEqual([...set].sort(), ['A', 'C', 'D']);
  assert.equal(cardLinkedToOppSet('CORE_A', set), true);
  assert.equal(cardLinkedToOppSet('D', set), true);
  assert.equal(cardLinkedToOppSet('B', set), false);
  assert.equal(cardLinkedToOppSet('', set), false);
});

/* ---------- O-11：作用域槽位 try/finally ---------- */

test('makeScopedSlot：作用域内可见；抛错也恢复；嵌套恢复到上一份', () => {
  const slot = makeScopedSlot<string>();
  assert.equal(slot.get(), null);
  const out = slot.within('deck', () => {
    assert.equal(slot.get(), 'deck');
    slot.within('pool', () => assert.equal(slot.get(), 'pool'));
    assert.equal(slot.get(), 'deck');
    return 42;
  });
  assert.equal(out, 42);
  assert.equal(slot.get(), null);
  assert.throws(() =>
    slot.within('opp', () => {
      throw new Error('mid-build');
    }),
  );
  // 中途异常不再让懒加载器串台
  assert.equal(slot.get(), null);
  slot.within(null, () => assert.equal(slot.get(), null));
});
