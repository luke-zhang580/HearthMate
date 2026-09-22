/**
 * 「普通 / 专家模式」→ 设置补丁的**口径单源**。
 *
 * 此前这张映射有两份：引导第 5 步（app.ts `uiModeSettings`）与设置页开关
 * （appSettings.ts `uiModePatch`）。两份的 expert 分支已经分叉——一份把 `auto` 抬成
 * `always` 并保留用户手调的 `never`，另一份把 54 项计数器全部推平成 `always`。
 * 同一个「打开专家模式」，从引导走和从设置页走结果不同，所以合到这里。
 *
 * 主进程 `defaultSettings` 也吃这张表：全新安装默认 `normal`，模块开关就必须按 normal 落，
 * 否则「普通模式外壳 + 全部模块」（54 项机制计数器、入场顺序、发现助手、持续物全在）
 * 会一直挂到用户点完引导第 5 步为止——而那正是「操作过于复杂」那条反馈要治的东西。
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
  'showBgSim',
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
 * 模式 → `show*` 补丁。给出的每个键都写死值，不留「看当前值」的余地：
 * 专家 = 13 键全开；普通 = NORMAL_MODULE_OFF 四项关、其余 8 项开、showSession 不动。
 * 因此专家切普通后「显示内容」档位必然正好落在「标准」，不会落进「三档都不命中」。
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
 * 模式 → `counterModes` 全表。
 * · 普通：一律 `auto`（计数器区块整体不显示，逐项模式留着也没有意义）；
 * · 专家：把 `auto` 抬成 `always`，用户手调的 `never` **保留**——把 54 项推平
 *   等于把人家一项项调好的表冲掉，而模式开关只该管「界面复杂度」。
 * `read` 由调用方提供（渲染层要叠「待确认写入层」，主进程只读落盘值）。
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
