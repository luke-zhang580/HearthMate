/**
 * 「普通 / 专家模式」与模块开关的口径表。
 *
 * **模式开关不再写模块键**（IR2-G-03）：appSettings.uiModePatch 只写 `uiMode`。此前引导第 5 步
 * 与设置页开关每次切换都按下面两个函数整张改写 12 个 `show*` 与 57×2 个计数器模式，专家用户
 * 切一次普通再切回，逐项调好的「从不」变「始终」、关掉的模块全回来，且单槽快照被覆盖、无从找回——
 * 与「模式开关只管界面复杂度」自相矛盾。
 *
 * 这两个函数现在只剩「口径」的用途：
 *   · uiModeShowPatch('normal')：全新安装的出厂模块开关（Rust `AppSettings::default()` 逐键一致，
 *     `hm-app settings` 的单测按 NORMAL_MODULE_OFF 源码锁）与「显示内容 · 标准」档同口径；
 *   · uiModeCounterModes('expert', () => 'auto')：旧版专家开关写过的计数器基线——设置页「已改动」
 *     计数不把旧数据里被批量抬成 `always` 的格子算成用户手调（settingsCounters.toneCounts）。
 */
import { SPECIAL_COUNTER_IDS, counterSideAvailable } from './counters.js';
import type { CounterModes, CounterVis } from './counters.js';

export type UiMode = 'normal' | 'expert';

/**
 * 悬浮层模块开关全集（`show*`，与 AppSettings 同名）。
 * 顺序即设置页「模块开关」组的顺序；新增模块加在这里，两处补丁自动覆盖到。
 */
export const UI_MODE_SHOW_KEYS = [
  'showOpponentPanel',
  'showSecrets',
  'showOppHandMarkers',
  'showCounters',
  'showGrave',
  'showTimer',
  'showOppDeckGuess',
  'showEffects',
  'showPlayOrder',
  'showBgPanel',
  'showDiscover',
  'showSession',
] as const;

type UiModeShowKey = (typeof UI_MODE_SHOW_KEYS)[number];

/**
 * 普通模式关掉的模块：持续物 / 入场顺序 / 发现助手 / 机制计数器。
 * 墓地不在此列：普通 / 专家都显示（`gravePanelVisible`），简洁档也不得关掉。
 * 对手手牌标记层同理（ROADMAP U2：对手手牌是对局事实类，两档都显示）。
 * 其余助手类内容（奥秘候选、调度舞台）不靠这张表——见 overlayConstructed/deck.ts 与 opp.ts。
 */
export const NORMAL_MODULE_OFF: readonly UiModeShowKey[] = [
  'showEffects',
  'showPlayOrder',
  'showDiscover',
  'showCounters',
];

/**
 * 普通模式**一律不碰**的键：`showSession` 同时控制状态页「今日会话」摘要，
 * 不只是悬浮层信息量；切到普通不该顺手把状态页的指标条首格变成「—」。
 * （专家方向仍会把它打开——那一档的语义就是「全都显示」。）
 */
const NORMAL_UNTOUCHED: readonly UiModeShowKey[] = ['showSession'];

/**
 * 模式 → `show*` 口径（模式开关**不再**写它，见文件头）。给出的每个键都写死值：
 * 专家 = 12 键全开；普通 = NORMAL_MODULE_OFF 四项关、其余 7 项开、showSession 不给。
 */
export function uiModeShowPatch(mode: UiMode): Partial<Record<UiModeShowKey, boolean>> {
  const off = new Set<string>(mode === 'normal' ? NORMAL_MODULE_OFF : []);
  const skip = new Set<string>(mode === 'normal' ? NORMAL_UNTOUCHED : []);
  const patch: Partial<Record<UiModeShowKey, boolean>> = {};
  for (const key of UI_MODE_SHOW_KEYS) {
    if (skip.has(key)) continue;
    patch[key] = !off.has(key);
  }
  return patch;
}

/**
 * 模式 → `counterModes` 全表（模式开关**不再**写它，见文件头；现只作旧版专家基线）。
 * · 普通：一律 `auto`；
 * · 专家：把 `auto` 抬成 `always`，其余照 `read` 给的值。
 */
export function uiModeCounterModes(
  mode: UiMode,
  read: (id: (typeof SPECIAL_COUNTER_IDS)[number], side: 'mine' | 'opp') => CounterVis,
): CounterModes {
  const next = {} as CounterModes;
  for (const id of SPECIAL_COUNTER_IDS) {
    const pick = (side: 'mine' | 'opp'): CounterVis => {
      // 对手侧不可得 / 单例计数器恒为 auto（与 overlayHud、设置页同表，C-22）
      if (!counterSideAvailable(id, side)) return 'auto';
      if (mode === 'normal') return 'auto';
      const cur = read(id, side);
      return cur === 'auto' ? 'always' : cur;
    };
    next[id] = { mine: pick('mine'), opp: pick('opp') };
  }
  return next;
}
