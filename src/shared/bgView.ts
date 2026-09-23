/**
 * 酒馆战棋视图纯函数（docs/12 WP-D 新增）。
 * 只放无副作用、主进程与渲染层都可能用到的计算；有状态的部分留在 trackerBg / overlayBg。
 * 刻意不并进 src/shared/overlay.ts——那个文件正在被 WP-G 拆分。
 */

/**
 * 模拟迭代数（B8）。主进程 pro 的缺省迭代、basic 的跑满迭代、以及悬浮层标题右侧
 * 「Firestone 引擎 · N 次」里的 N 原先是三处各写一遍的 2000；渲染层那份还专门写了
 * 「两边改动时需同步」的注释。收敛到这里，任何一侧改值都不会再对不上。
 */
export const BG_SIM_ITERS = 2000;

/* ───────────────── 主区指纹：结构 / 数值双切片（docs/12 §4.4） ───────────────── */

/** 主区里「只影响数字、不影响 DOM 结构」的字段 */
interface BgMainValueFields {
  gold?: number;
  goldNext?: number;
  bloodGemAtk?: number;
  bloodGemHealth?: number;
  hpCurve?: readonly { turn: number; mine: number; opp?: number }[];
}

interface BgMainSliceInput<Bg extends BgMainValueFields, Combat> {
  lang: string;
  bg: Bg;
  showBgPanel: boolean | undefined;
  showBgSim: boolean | undefined;
  bgMmrSlice: string | undefined;
  bgTimeSlice: string | undefined;
  combat: Combat;
}

/**
 * 结构指纹：除金币 / 下回合金币 / 血宝石 / 血线数值外的一切。
 *
 * 此前整个 bg 只有一个指纹，金币变一下就 `innerHTML=''` 整建英雄列表（8 行 hero-row +
 * 每行的交手阵容），而金币在招募阶段几乎每次操作都在变。
 * 数值行的**有无**仍属结构（首次出现 / 消失要整建），只有「有且变了」才走原位 patch。
 *
 * O-20：bgMmrSlice / bgTimeSlice 渲染进英雄场均 tooltip，同样必须进指纹。
 */
export function bgMainStructureSlice<Bg extends BgMainValueFields, Combat extends object>(
  input: BgMainSliceInput<Bg, Combat>,
): Record<string, unknown> {
  const { gold, goldNext, bloodGemAtk, bloodGemHealth, hpCurve, ...rest } = input.bg;
  return {
    lang: input.lang,
    bg: rest,
    showBgPanel: input.showBgPanel,
    showBgSim: input.showBgSim,
    bgMmrSlice: input.bgMmrSlice,
    bgTimeSlice: input.bgTimeSlice,
    ...input.combat,
    // 数值行的「有无」是结构信号：从没有到有（或反过来）必须整建
    hasGold: gold != null || goldNext != null || bloodGemAtk != null || bloodGemHealth != null,
    hasCurve: (hpCurve?.length ?? 0) > 0,
  };
}

/** 数值指纹：结构不变时只有它变，走原位 patch 而不是整建 */
export function bgMainValuesSlice(bg: BgMainValueFields): Record<string, unknown> {
  return {
    gold: bg.gold,
    goldNext: bg.goldNext,
    bloodGemAtk: bg.bloodGemAtk,
    bloodGemHealth: bg.bloodGemHealth,
    hpCurve: bg.hpCurve,
  };
}
