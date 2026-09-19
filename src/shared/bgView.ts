/**
 * 酒馆战棋视图纯函数（docs/12 WP-D 新增）。
 * 只放无副作用、主进程与渲染层都可能用到的计算；有状态的部分留在 trackerBg / overlayBg。
 * 刻意不并进 src/shared/overlay.ts——那个文件正在被 WP-G 拆分。
 */

/**
 * 本局可用部落下，该随从是否还会出现在酒馆。
 *
 * - `available` 为空 = 本局部落未知（日志 BACON_SUBSET_* 尚未到达）：不过滤，
 *   宁可多列也不要在部落信息缺失时凭空把半个池子藏起来。
 * - 无种族 / 含 `ALL` 的随从（中立与全部落牌）不受轮换影响，恒保留。
 */
export function bgMinionInAvailableRaces(
  races: readonly string[] | undefined,
  available: ReadonlySet<string>,
): boolean {
  if (available.size === 0) return true;
  if (!races || races.length === 0) return true;
  for (const race of races) {
    if (race === 'ALL') return true;
    if (available.has(race)) return true;
  }
  return false;
}

/**
 * 「余 n」是否可信。
 *
 * 每酒馆等级的池份数表（BG_POOL_COPIES_BY_TIER）是**单人模式**口径；
 * Duos 另有一套份数，用单人表去减会给出一个看着精确、实际系统性偏小的数字。
 * 不可信时应当隐藏数字并说明原因，而不是照样显示。
 */
export type BgPoolRemainingDoubt = 'duo';

export function bgPoolRemainingDoubt(isDuo: boolean): BgPoolRemainingDoubt | undefined {
  return isDuo ? 'duo' : undefined;
}

/**
 * 模拟迭代数（B8）。主进程 pro 的缺省迭代、basic 的跑满迭代、以及悬浮层标题右侧
 * 「Firestone 引擎 · N 次」里的 N 原先是三处各写一遍的 2000；渲染层那份还专门写了
 * 「两边改动时需同步」的注释。收敛到这里，任何一侧改值都不会再对不上。
 */
export const BG_SIM_ITERS = 2000;

/* ─────────────────────────── 盘面 JSON（B8：v2 单一格式） ─────────────────────────── */

/**
 * 盘面导出格式版本。
 * - v1：双方随从（基础身材 + 关键词）、英雄、等级。
 * - v2：随从追加 enchantCardIds / enchantScriptNums（磁力 / 临时亡语等，pro 引擎
 *   enchantments 与 tagScriptDataNum1 的来源）；顶层追加 myHealth / oppHealth（有效生命）、
 *   anomaly（本局异常 cardId）、availableRaces（本局可用部落）。
 *
 * 缺这些字段的 v1 文本照常读取（向后兼容）。**导出一律 v2**：悬浮层以前自己拼一份
 * `v:1`，丢掉附魔却仍把导入结果标成 engine:'pro'，等于用有损输入冒充精确模拟。
 */
export const BG_BOARD_EXPORT_VERSION = 2;

/** 盘面 JSON 文本长度上限：超长直接拒绝，不截断后再假装「不是 JSON」 */
export const MAX_BG_BOARD_JSON_CHARS = 32_000;

/** 单侧盘面最多 7 只随从（游戏内上限） */
export const MAX_BG_BOARD_MINIONS = 7;

/** 附魔 cardId 上限：与 trackerBg.MAX_BG_ENCHANT_IDS / 引擎侧 8 条对齐 */
const MAX_EXPORT_ENCHANTS = 8;

/** 导出行（= MatchBgCombatMinion 的结构，这里不 import 以免 shared 内互相牵扯） */
export interface BgBoardJsonMinion {
  cardId: string;
  atk: number;
  health: number;
  name?: string;
  cost?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  techLevel?: number;
  cleave?: boolean;
  megaWindfury?: boolean;
  enchantCardIds?: string[];
  enchantScriptNums?: number[];
  enchantScriptNums2?: number[];
}

function finiteInt(raw: unknown, fallback = 0): number {
  const n = Number(raw);
  return Number.isFinite(n) ? Math.trunc(n) : fallback;
}

/** 盘面卡 → 导出行：只写有值的字段（v2 含附魔与其 scriptDataNum） */
export function bgBoardMinionToJson(
  c: Partial<BgBoardJsonMinion> & { cardId: string },
): BgBoardJsonMinion {
  const out: BgBoardJsonMinion = {
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
  };
  if (c.name) out.name = c.name;
  if (c.cost != null) out.cost = c.cost;
  if (c.taunt) out.taunt = true;
  if (c.divineShield) out.divineShield = true;
  if (c.poisonous) out.poisonous = true;
  if (c.venomous) out.venomous = true;
  if (c.windfury) out.windfury = true;
  if (c.reborn) out.reborn = true;
  if (c.techLevel != null) out.techLevel = c.techLevel;
  if (c.cleave) out.cleave = true;
  if (c.megaWindfury) out.megaWindfury = true;
  if (c.enchantCardIds?.length) {
    out.enchantCardIds = c.enchantCardIds.slice(0, MAX_EXPORT_ENCHANTS);
    // 长度必须与 cardId 逐下标对齐，否则整份丢弃（见 SimMinion.enchantScriptNums）
    if (c.enchantScriptNums?.length === c.enchantCardIds.length) {
      out.enchantScriptNums = c.enchantScriptNums.slice(0, MAX_EXPORT_ENCHANTS);
    }
    if (c.enchantScriptNums2?.length === c.enchantCardIds.length) {
      out.enchantScriptNums2 = c.enchantScriptNums2.slice(0, MAX_EXPORT_ENCHANTS);
    }
  }
  return out;
}

/**
 * 导入行 → 盘面卡。结构不对返回 null（fail-close，不把垃圾送进模拟器）。
 * 主进程侧还会再走一遍 bgSimSanitize；这里只保证字段形状与 v1/v2 兼容性。
 */
export function bgBoardMinionFromJson(raw: unknown): BgBoardJsonMinion | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const row = raw as Record<string, unknown>;
  if (typeof row.cardId !== 'string' || !row.cardId) return null;
  const enchantCardIds = Array.isArray(row.enchantCardIds)
    ? row.enchantCardIds
        .filter((id): id is string => typeof id === 'string' && !!id)
        .slice(0, MAX_EXPORT_ENCHANTS)
    : undefined;
  const scriptNums =
    enchantCardIds && Array.isArray(row.enchantScriptNums)
      ? row.enchantScriptNums.map((n) => Math.max(0, finiteInt(n)))
      : undefined;
  const scriptNums2 =
    enchantCardIds && Array.isArray(row.enchantScriptNums2)
      ? row.enchantScriptNums2.map((n) => Math.max(0, finiteInt(n)))
      : undefined;
  const out: BgBoardJsonMinion = {
    cardId: row.cardId.slice(0, 80),
    atk: Math.max(0, finiteInt(row.atk)),
    health: Math.max(0, finiteInt(row.health)),
    name: typeof row.name === 'string' && row.name ? row.name.slice(0, 200) : undefined,
    cost: Math.max(0, finiteInt(row.cost)),
    taunt: row.taunt === true,
    divineShield: row.divineShield === true,
    poisonous: row.poisonous === true,
    venomous: row.venomous === true,
    windfury: row.windfury === true,
    reborn: row.reborn === true,
    cleave: row.cleave === true,
    megaWindfury: row.megaWindfury === true,
  };
  const techLevel = Number(row.techLevel);
  if (Number.isFinite(techLevel)) out.techLevel = Math.trunc(techLevel);
  if (enchantCardIds?.length) {
    out.enchantCardIds = enchantCardIds;
    if (scriptNums?.length === enchantCardIds.length) out.enchantScriptNums = scriptNums;
    if (scriptNums2?.length === enchantCardIds.length) out.enchantScriptNums2 = scriptNums2;
  }
  return out;
}

/** 导入一侧盘面；非法行跳过，最多 7 只 */
export function bgBoardFromJson(raw: unknown): BgBoardJsonMinion[] {
  if (!Array.isArray(raw)) return [];
  const out: BgBoardJsonMinion[] = [];
  for (const item of raw) {
    const row = bgBoardMinionFromJson(item);
    if (!row) continue;
    out.push(row);
    if (out.length >= MAX_BG_BOARD_MINIONS) break;
  }
  return out;
}

export type BgBoardJsonFailure = 'empty' | 'too-long' | 'not-json' | 'shape' | 'no-minions';

/**
 * 盘面 JSON 文本 → 双方盘面（结构层）。
 * 超长文本直接拒绝为 'too-long'：截断的 JSON 必然解析失败，以前把「太长」伪装成
 * 「不是 JSON」。返回值只含随从；英雄 / 等级 / 生命 / 异常等顶层字段由调用方自取。
 */
export function bgBoardJsonBoards(
  raw: unknown,
):
  | { ok: true; obj: Record<string, unknown>; mine: BgBoardJsonMinion[]; opp: BgBoardJsonMinion[] }
  | { ok: false; reason: BgBoardJsonFailure } {
  let src: unknown = raw;
  if (typeof raw === 'string') {
    const text = raw.trim();
    if (!text) return { ok: false, reason: 'empty' };
    if (text.length > MAX_BG_BOARD_JSON_CHARS) return { ok: false, reason: 'too-long' };
    if (text[0] !== '{') return { ok: false, reason: 'not-json' };
    try {
      src = JSON.parse(text) as unknown;
    } catch {
      return { ok: false, reason: 'not-json' };
    }
  }
  if (!src || typeof src !== 'object' || Array.isArray(src)) return { ok: false, reason: 'shape' };
  const obj = src as Record<string, unknown>;
  const mine = bgBoardFromJson(obj.mine);
  const opp = bgBoardFromJson(obj.opp);
  if (!mine.length && !opp.length) return { ok: false, reason: 'no-minions' };
  return { ok: true, obj, mine, opp };
}

/* ───────────────── 主区指纹：结构 / 数值双切片（docs/12 §4.4） ───────────────── */

/** 主区里「只影响数字、不影响 DOM 结构」的字段 */
export interface BgMainValueFields {
  gold?: number;
  goldNext?: number;
  bloodGemAtk?: number;
  bloodGemHealth?: number;
  hpCurve?: readonly { turn: number; mine: number; opp?: number }[];
}

export interface BgMainSliceInput<Bg extends BgMainValueFields, Combat> {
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
