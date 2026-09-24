/**
 * 专用计数器 id 表与 Auto/Always/Never 模式类型（渲染层用）。
 *
 * 单源（C1-11 / D-1）：`SpecialCounterId` / `CounterVis` / `CounterSideModes` 的定义在 Rust
 * （`hm_core::types`），这里从生成物 re-export；本文件只保留**运行期**要用的有序 id 表
 * `SPECIAL_COUNTER_IDS`（设置页逐行渲染的顺序）。数组与 Rust 枚举的一致性由编译期双向对拍锁住：
 * 数组多一项 → `satisfies` 编不过；Rust 多一项 → `SPECIAL_COUNTER_IDS_COMPLETE` 编不过。
 * 顺序另由对拍向量 `specialCounterIds`（Rust 按 `SPECIAL_COUNTER_IDS` 生成到 `contract/vectors.ts`）在
 * `src/test/contractVectors.test.ts` 逐项比对（r7-wasm0a 起 Rust 不再读本文件）。
 */
import type { CounterSideModes, CounterVis, SpecialCounterId } from './contract/index.js';

export type { CounterSideModes, CounterVis, SpecialCounterId };

export const SPECIAL_COUNTER_IDS = [
  'fatigue',
  'died',
  'drawn',
  'played',
  'atk',
  'schools',
  'corpses',
  'corpsesSpent',
  'excavate',
  'dragons',
  'maxResources',
  'overload',
  'spells',
  'elementals',
  'heroPower',
  'menagerie',
  'classPlayed',
  'cthun',
  'jade',
  'galakrond',
  'cthunShattered',
  'pogo',
  'watchPost',
  'libram',
  'relic',
  'abyssalCurse',
  'imbue',
  'starship',
  'secrets',
  'holy',
  'starshipPieces',
  'spellsPlayed',
  'combo',
  'otherClass',
  'shuffled',
  'discovers',
  'heroAttacks',
  'elementalStreak',
  'locationsUsed',
  'damageOnTurn',
  'dragonsSummoned',
  'piratesSummoned',
  'treants',
  'treantsDead',
  'earthenGolem',
  'volatileSkeleton',
  'elwynnBoar',
  'chaoticTendril',
  'ceaseless',
  'dragonsInHand',
  'notInDeck',
  'overloadGame',
  'spellMana',
  'libramReduction',
  'herald',
  'kindred',
  'rafaam',
] as const satisfies readonly SpecialCounterId[];

/** 编译期对拍：Rust `SpecialCounterId` 里有、上面数组漏掉的 id 会让这一行编不过（C1-11）。 */
export const SPECIAL_COUNTER_IDS_COMPLETE: [
  Exclude<SpecialCounterId, (typeof SPECIAL_COUNTER_IDS)[number]>,
] extends [never]
  ? true
  : never = true;

export type CounterModes = Record<SpecialCounterId, CounterSideModes>;

/** 三态可见性：never 压过一切，always 显示 0，auto 交给协同判定。只在渲染层（悬浮层与设置页）用；宿主（Rust `hm-core::counters`）不实现这条判定（IR2-A-11：旧注释写「主进程与渲染层共用」，主进程早已不是 TS）。 */
export function shouldShowCounter(mode: CounterVis | undefined, auto: boolean): boolean {
  if (mode === 'never') return false;
  if (mode === 'always') return true;
  return auto;
}

/** 设置页下拉：只认 always/never，其余当 auto */
export function counterVisSelectValue(value: string): CounterVis {
  return value === 'always' || value === 'never' ? value : 'auto';
}

/**
 * 只有一份、不分敌我的计数器（无界空宇：双方事件合计，费用对双方同值）。
 * 悬浮层不渲染对手侧徽章，设置页不给对手侧下拉。
 */
export const SINGLETON_COUNTER_IDS: ReadonlySet<SpecialCounterId> = new Set<SpecialCounterId>([
  'ceaseless',
]);

/**
 * 对手侧日志不可得的计数器：悬浮层与设置页同表（C-22 之前是两份手抄）。
 * 口径以悬浮层实际渲染为准（overlayHud 的 `oppUnavailable`）：
 * 发现次数与手牌龙数在对手侧无从得知，`drawn` 的对手抽牌**张数**是可得的
 * （`oppCardsDrawn`，悬浮层照常渲染对手徽章），只有抽到的**身份**不可知——
 * 设置页此前把 `drawn` 也一并禁用，是第三份手抄独有的过度限制。
 */
export const OPP_UNAVAILABLE_COUNTER_IDS: ReadonlySet<SpecialCounterId> = new Set<SpecialCounterId>(
  ['discovers', 'dragonsInHand'],
);

/** 该侧是否存在可设置 / 可渲染的计数器（singleton 与对手侧不可得都只有我方一份）。 */
export function counterSideAvailable(id: SpecialCounterId, side: 'mine' | 'opp'): boolean {
  if (side === 'mine') return true;
  return !SINGLETON_COUNTER_IDS.has(id) && !OPP_UNAVAILABLE_COUNTER_IDS.has(id);
}

/**
 * 设置页「计数器」组的五个小节（规范 §5.7：回合 / 对局 / 资源 / 部落 / 卡牌，IR-E-04 / D2-30 #3）。
 * 顺序即页面顺序，也与悬浮层徽章的优先级 turn > game > resource > tribe > card 一致（§6.6）。
 * 悬浮层 overlayHud 的 `CounterTone` 把「对局」叫 `game`，这里沿用 index.html 的 `data-tone="match"`。
 */
export type CounterTone = 'turn' | 'match' | 'resource' | 'tribe' | 'card';

export const COUNTER_TONES: readonly CounterTone[] = ['turn', 'match', 'resource', 'tribe', 'card'];

/**
 * 每个计数器归哪一节。键集由 `Record<SpecialCounterId, …>` 在编译期锁齐（少一项编不过）；
 * 取值与悬浮层 COUNTER_SPECS 的 `tone` 逐项一致（`game` ≡ `match`），由 rendererR5Units.test「IR-E-04」对拍。
 */
export const SPECIAL_COUNTER_TONE: Readonly<Record<SpecialCounterId, CounterTone>> = {
  fatigue: 'resource',
  died: 'match',
  drawn: 'match',
  played: 'turn',
  atk: 'turn',
  schools: 'match',
  corpses: 'resource',
  corpsesSpent: 'resource',
  excavate: 'card',
  dragons: 'tribe',
  maxResources: 'resource',
  overload: 'resource',
  spells: 'turn',
  elementals: 'tribe',
  heroPower: 'match',
  menagerie: 'tribe',
  classPlayed: 'match',
  cthun: 'card',
  jade: 'card',
  galakrond: 'card',
  cthunShattered: 'card',
  pogo: 'card',
  watchPost: 'card',
  libram: 'card',
  relic: 'card',
  abyssalCurse: 'card',
  imbue: 'card',
  starship: 'card',
  secrets: 'match',
  holy: 'match',
  starshipPieces: 'card',
  spellsPlayed: 'match',
  combo: 'match',
  otherClass: 'match',
  shuffled: 'match',
  discovers: 'match',
  heroAttacks: 'match',
  elementalStreak: 'tribe',
  locationsUsed: 'match',
  damageOnTurn: 'match',
  dragonsSummoned: 'tribe',
  piratesSummoned: 'tribe',
  treants: 'tribe',
  treantsDead: 'tribe',
  earthenGolem: 'tribe',
  volatileSkeleton: 'card',
  elwynnBoar: 'card',
  chaoticTendril: 'card',
  ceaseless: 'card',
  dragonsInHand: 'tribe',
  notInDeck: 'match',
  overloadGame: 'resource',
  spellMana: 'resource',
  libramReduction: 'card',
  herald: 'card',
  kindred: 'tribe',
  rafaam: 'card',
};
