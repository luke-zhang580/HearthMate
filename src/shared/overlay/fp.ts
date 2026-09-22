/**
 * 指纹切片：把 AppState 里「变了就得重建这块 DOM」的字段挑出来。
 * 切片漏字段 = 内容被冻住，多字段 = 白重建，所以每个切片都有表驱动测试锁字段。
 */

/** 增量渲染指纹：可序列化则 JSON；失败由调用方给哨兵（overlay 用 fp:err，主窗可用 Date.now） */
export function contentFingerprint(slice: unknown): string | undefined {
  try {
    return JSON.stringify(slice);
  } catch {
    return undefined;
  }
}

/* ======================================================================
 * 悬浮层指纹切片与原位 patch 的纯逻辑（2026-09 审阅 O-01/O-04/O-06/O-07/O-20 等）。
 * 渲染层无测试框架：切片在这里定义成不依赖 window 的纯函数，
 * src/main/test/overlayFp.test.ts 做「改字段 → 指纹必变」表驱动锁定，
 * 渲染层只负责把 state 喂进来，不再各自手抄切片。
 * ====================================================================== */

/** 早退分支清空 DOM 后同步清指纹：返回被清的键（便于断言）。默认全清。 */
export function invalidateFps<T extends Record<string, string>>(
  store: T,
  keys: readonly (keyof T)[] = Object.keys(store) as (keyof T)[],
): (keyof T)[] {
  const cleared: (keyof T)[] = [];
  for (const k of keys) {
    if (!(k in store)) continue;
    (store as Record<keyof T, string>)[k] = '';
    cleared.push(k);
  }
  return cleared;
}

/** 战棋「上次战斗」区块本地状态（折叠 / 重摆 / 盘面 IO）——全部进主区指纹 */
interface BgCombatLocalState<Card, Odds> {
  bgCombatCollapsed: boolean;
  bgResimMode: boolean;
  bgResimMine: readonly Card[] | null;
  bgResimOpp: readonly Card[] | null;
  bgResimOdds: Odds | null;
  /** O-04：错误 / loading 态不进指纹时 resimError 永不显示、odds 已为 null 时 loading 也不显示 */
  bgResimStatus: 'idle' | 'loading' | 'error';
  bgBoardIoOpen: boolean;
  bgBoardIoText: string;
  bgBoardIoMsg: string;
}

/** O-04：战棋「上次战斗」本地状态 → 指纹切片（键序固定；每个字段都被 render 读到） */
export function bgCombatFpSlice<Card, Odds>(
  st: BgCombatLocalState<Card, Odds>,
): BgCombatLocalState<Card, Odds> {
  return {
    bgCombatCollapsed: st.bgCombatCollapsed,
    bgResimMode: st.bgResimMode,
    bgResimMine: st.bgResimMine,
    bgResimOpp: st.bgResimOpp,
    bgResimOdds: st.bgResimOdds,
    bgResimStatus: st.bgResimStatus,
    bgBoardIoOpen: st.bgBoardIoOpen,
    bgBoardIoText: st.bgBoardIoText,
    bgBoardIoMsg: st.bgBoardIoMsg,
  };
}

/** 对手面板指纹输入：settings 显隐开关 + 对手 VM + 面板读到的其它 state 片段 */
interface OppPanelFpInput<Opp extends OppFpVmLike, Secrets, Cloud> {
  lang: string;
  solo: string | null;
  opp: Opp;
  /** O-06：手牌 chip 的 linked 高亮依赖我方剩余牌库联动键，抽走联动牌时必须重建 */
  inGame: boolean;
  gameType: string | undefined;
  secrets: Secrets | null;
  secretsKnown: unknown;
  preview: boolean;
  effects: unknown;
  board: unknown;
  grave: unknown;
  settings: {
    showOpponentPanel: boolean;
    showSecrets: boolean;
    showEffects: boolean;
    showPlayOrder: boolean;
    showOppDeckGuess: boolean;
    showGrave: boolean;
    showCounters: boolean;
    /** 概率列的有无会改变行的子节点结构（`.pct` 槽造不造），必须进指纹 */
    overlayDrawOdds?: boolean;
  };
  graveCollapsed: boolean;
  overlayFold: Record<string, boolean>;
  archStat: unknown;
  cloudConstructed: Cloud | null;
}

interface OppFpVmLike {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: unknown;
  summoned: unknown;
  hand?: unknown;
  mulliganCount: number;
  deck: unknown;
  deckImported?: boolean;
  deckModelReliable?: boolean;
  archetype?: unknown;
  guess?: unknown;
  history?: unknown;
  /** 牌库已知牌（L3）：整段行集合，漏进指纹这一段就会冻在第一次揭示那一屏 */
  deckKnown?: unknown;
}

export function oppPanelFpSlice<Opp extends OppFpVmLike, Secrets, Cloud>(
  input: OppPanelFpInput<Opp, Secrets, Cloud>,
): Record<string, unknown> {
  const st = input.settings;
  const opp = input.opp;
  return {
    lang: input.lang,
    solo: input.solo,
    opp: {
      klass: opp.klass,
      name: opp.name,
      handSize: opp.handSize,
      deckCount: opp.deckCount,
      played: opp.played,
      summoned: opp.summoned,
      // 手牌逐张 chip 回来了（docs/12 §4.2）：漏掉这一项，对手抽牌 / 久持回合数
      // 全都不会重建，面板会一直停在开局那一屏
      hand: opp.hand,
      mulliganCount: opp.mulliganCount,
      deck: st.showOppDeckGuess ? opp.deck : null,
      deckImported: opp.deckImported,
      deckModelReliable: opp.deckModelReliable,
      archetype: opp.archetype,
      guess: st.showOppDeckGuess ? opp.guess : null,
      history: opp.history,
      // 「牌库已知」是事实类分节，不跟推测开关走：两档、开关两态都渲染
      deckKnown: opp.deckKnown ?? null,
    },
    inGame: input.inGame,
    gameType: input.gameType,
    secrets: st.showSecrets ? input.secrets : null,
    secretsKnown: st.showSecrets ? input.secretsKnown : null,
    preview: input.preview,
    effects: st.showEffects ? input.effects : null,
    board: st.showPlayOrder ? input.board : null,
    grave: st.showGrave ? input.grave : null,
    showOpponentPanel: st.showOpponentPanel,
    showSecrets: st.showSecrets,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showOppDeckGuess: st.showOppDeckGuess,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    overlayDrawOdds: !!st.overlayDrawOdds,
    graveCollapsed: input.graveCollapsed,
    overlayFold: { ...input.overlayFold },
    archStat: input.archStat ?? null,
    cloudConstructed: input.cloudConstructed ?? null,
  };
}

/** 对手手牌标记层指纹输入：手牌整份 + 决定显隐与落位的设置项 */
interface OppHandMarkersFpInput<Card> {
  lang: string;
  /** `opp.hand`，按数组序（= ZONE_POSITION 序）整份进指纹 */
  hand: readonly Card[];
  inGame: boolean;
  gameType: string | undefined;
  settings: {
    showOppHandMarkers: boolean;
    overlayEnabled: boolean;
    /** 缩放只作用到胶囊自身（CSS `--ohm-scale`），但它一变胶囊就得重建 */
    overlayScale: number;
  };
  /** 跟窗快照缺省时拖柄换提示文案，属于会上屏的内容 */
  hsWindowTracked: boolean;
}

/**
 * 对手手牌标记层指纹切片（WP-2）。
 *
 * 标记层每帧按 `opp.hand` 整体重建（扇形落位与张数强耦合，逐张 patch 省不下什么），
 * 因此漏一个字段的代价是「屏幕上那排标记冻在开局那一帧」——手牌整份进指纹，
 * 不做投影。几何（舞台宽高与落位）不在此列：它由 `lastStageGeom` 字符串单独短路，
 * 与内容重建解耦，拖拽中的舞台不会被一次状态推送拽回原位。
 */
export function oppHandMarkersFpSlice<Card>(
  input: OppHandMarkersFpInput<Card>,
): Record<string, unknown> {
  const st = input.settings;
  return {
    lang: input.lang,
    hand: input.hand,
    inGame: input.inGame,
    gameType: input.gameType,
    showOppHandMarkers: st.showOppHandMarkers,
    overlayEnabled: st.overlayEnabled,
    overlayScale: st.overlayScale,
    hsWindowTracked: input.hsWindowTracked,
  };
}
