/**
 * 酒馆战棋视图纯函数（docs/12 WP-D 新增）。
 * 只放无副作用、主进程与渲染层都可能用到的计算；有状态的部分留在 trackerBg / overlayBg。
 * 刻意不并进 src/shared/overlay.ts——那个文件正在被 WP-G 拆分。
 */

/* ───────────────── 主区指纹：结构 / 数值双切片（docs/12 §4.4） ───────────────── */

/** 主区里「只影响数字、不影响 DOM 结构」的字段（D2-30 #4 起只剩血线） */
interface BgMainValueFields {
  hpCurve?: readonly { turn: number; mine: number; opp?: number }[];
}

/**
 * 金币 / 下回合金币 / 血宝石：D2-30 #4 起放在战棋面板头部的金币胶囊里（overlayBg/main.renderBgSub
 * 每帧按自己的指纹写），主区不再画金币行——两份主区指纹都不收它们，否则金币一变就白跑一次 patch / 整建。
 */
const BG_GOLD_KEYS: ReadonlySet<string> = new Set([
  'gold',
  'goldNext',
  'bloodGemAtk',
  'bloodGemHealth',
]);

interface BgMainSliceInput<Bg extends BgMainValueFields, Combat> {
  lang: string;
  bg: Bg;
  showBgPanel: boolean | undefined;
  bgMmrSlice: string | undefined;
  bgTimeSlice: string | undefined;
  combat: Combat;
}

/**
 * 结构指纹：除血线数值与金币三项外的一切。
 *
 * 此前整个 bg 只有一个指纹，金币变一下就 `innerHTML=''` 整建英雄列表（8 行 hero-row +
 * 每行的交手阵容），而金币在招募阶段几乎每次操作都在变。
 * 血线的**有无**仍属结构（首次出现 / 消失要整建），只有「有且变了」才走原位 patch。
 *
 * O-20：bgMmrSlice / bgTimeSlice 渲染进英雄场均 tooltip，同样必须进指纹。
 */
export function bgMainStructureSlice<Bg extends BgMainValueFields, Combat extends object>(
  input: BgMainSliceInput<Bg, Combat>,
): Record<string, unknown> {
  const { hpCurve, ...rest } = input.bg;
  const bg = Object.fromEntries(Object.entries(rest).filter(([key]) => !BG_GOLD_KEYS.has(key)));
  return {
    lang: input.lang,
    bg,
    showBgPanel: input.showBgPanel,
    bgMmrSlice: input.bgMmrSlice,
    bgTimeSlice: input.bgTimeSlice,
    ...input.combat,
    // 血线的「有无」是结构信号：从没有到有（或反过来）必须整建
    hasCurve: (hpCurve?.length ?? 0) > 0,
  };
}

/** 数值指纹：结构不变时只有它变，走原位 patch 而不是整建 */
export function bgMainValuesSlice(bg: BgMainValueFields): Record<string, unknown> {
  return { hpCurve: bg.hpCurve };
}
