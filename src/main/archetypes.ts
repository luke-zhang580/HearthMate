export { lookupArchetypeStat } from '../shared/lookup.js';

import * as fs from 'node:fs';
import { stripSetPrefix } from '../shared/cardId.js';

/**
 * 核心卡条目（v3 起支持两种形态，加载器向后兼容）：
 * - v2 旧格式：纯字符串卡 id，权重取默认 1；
 * - v3 新格式：{ id, weight? }，weight 省略同样取 1。
 */
type ArchetypeCardEntry = string | { id: string; weight?: number };

/** 对手原型定义（本地静态数据） */
export interface Archetype {
  id: string;
  klass: string;
  name: { zh: string; en: string };
  coreCards: ArchetypeCardEntry[];
  minMatches: number;
  /**
   * 负信号（可选）：对手打出其中任意一张，本原型总分即被强降权（乘 EXCLUDE_SCORE_PENALTY）。
   * 不做一票否决：负信号卡可能来自随机生成/发现，fail-close 只降权不误杀。
   */
  excludeCards?: string[];
}

/**
 * match 的返回值。
 * name / matchedCount 为既有消费方依赖的旧字段（tracker.oppVM → OppVM.archetype → overlay 显示），
 * 其余为 v3 新增的加法字段，旧消费方可安全忽略：
 * - score：带权命中分（负信号惩罚后）；
 * - confidence：0–1 归一置信度，UI 若要显示置信度读这个字段；
 * - ambiguous：true 表示榜首与次名分差过小、判定存疑，UI 可据此展示"疑似/并列"。
 */
interface ArchetypeMatch {
  name: string;
  matchedCount: number;
  score: number;
  confidence: number;
  ambiguous: boolean;
  /** 核心签名卡：已打出 / 未见（对手卡组判断） */
  core?: { cardId: string; seen: boolean }[];
}

interface ArchetypesFile {
  version?: number;
  /**
   * 原型库对应的游戏补丁号（D12），形如 "36.2"。此前只写在 `_comment` 散文里，
   * 运行期无从比对，补丁翻篇后整库悄悄过期也没人知道。
   */
  patch?: string;
  archetypes?: Archetype[];
}

/** 补丁号解析：`36.2` → 3602，便于按数值比较大小；非法返回 undefined */
export function archetypePatchNumber(patch: string | undefined): number | undefined {
  // 接受 `36` / `36.2` / `36.4.2`（第三段是热修，不参与比较）；构建号（251952 之类）解析不出来，返回 undefined
  const m = /^(\d{1,3})(?:\.(\d{1,2}))?(?:\.\d{1,3})?$/.exec(String(patch ?? '').trim());
  if (!m) return undefined;
  return Number(m[1]) * 100 + Number(m[2] ?? 0);
}

/**
 * 原型库是否已过期（D12）：上游当前构筑补丁的主版本号大于原型库标注的主版本号即算过期。
 * 两侧都是 `36.6` 这种版本串——**不是**客户端构建号（251952）；此前把构建号喂进来，
 * 任何版本都会被判成过期，状态页常年误报「原型库待更新」。
 * 只比主版本（36.2 vs 36.6 不算过期，36.x vs 37.x 才算）——小版本通常只动数值平衡，
 * 不至于让整套原型失效；缺任一侧信息或解析不出时不下结论（返回 false），不拿猜测吓唬用户。
 */
export function archetypesStale(
  libraryPatch: string | undefined,
  upstreamPatch: string | undefined,
): boolean {
  const lib = archetypePatchNumber(libraryPatch);
  const up = archetypePatchNumber(upstreamPatch);
  if (lib === undefined || up === undefined) return false;
  return Math.floor(up / 100) > Math.floor(lib / 100);
}

const MAX_ARCHETYPES = 1000;
const MAX_CORE_CARDS = 100;

/** 权重语义：1 = 普通签名卡（默认）；2 = 明确招牌卡；3+ = 独占决定性信号（如任务卡，允许单卡判定） */
const DEFAULT_CARD_WEIGHT = 1;
/** 权重上限：防畸形数据把单卡分数推到失真区间 */
const MAX_CARD_WEIGHT = 10;
/**
 * 单卡命中特例：只命中 1 张核心卡时，该卡权重需达到此值才允许判定。
 * 解决 minMatches:1 原型"打出任意 1 张普通卡即误标"——只有任务卡这类
 * 高权重独占签名（数据里标 weight ≥ 3）才配单卡定论，否则一律要求 ≥ 2 张命中。
 */
export const SINGLE_HIT_MIN_WEIGHT = 3;
/** 每命中一张 excludeCards，总分乘以该系数（两张则乘两次，衰减极快但不归零） */
const EXCLUDE_SCORE_PENALTY = 0.25;
/** 带权命中分达到此值即视为"证据充分"（evidence 因子封顶 1） */
const EVIDENCE_FULL_SCORE = 4;
/** 对手打出（归一去重后）达到此张数即视为"观测充分"（sample 因子封顶 1） */
const SAMPLE_FULL_PLAYED = 4;
/**
 * 置信门槛：低于该值返回 null（宁可不标注，不早期误标——fail-close）。
 * 取值校准：2 张默认权重命中、核心表 ≤ 12 权重的常规原型恰好过线；
 * 权重 3 的任务卡单卡命中约 0.64，稳过；1 张普通卡命中远低于线。
 */
export const ARCHETYPE_CONFIDENCE_GATE = 0.3;
/** 歧义判定：榜首与次名带权分差小于该值（不足一张默认权重卡）时置 ambiguous */
const AMBIGUOUS_SCORE_MARGIN = 1;

/** 读核心卡条目的卡 id（兼容 v2 字符串与 v3 对象两种形态） */
export function archetypeCardId(entry: ArchetypeCardEntry): string {
  return typeof entry === 'string' ? entry : entry.id;
}

/** 读核心卡条目的权重；未标注取默认 1 */
export function archetypeCardWeight(entry: ArchetypeCardEntry): number {
  if (typeof entry === 'string' || entry.weight === undefined) return DEFAULT_CARD_WEIGHT;
  return entry.weight;
}

function isValidCardId(id: unknown): id is string {
  return typeof id === 'string' && id.length > 0 && id.length <= 128;
}

/** v2 纯字符串或 v3 { id, weight? } 均合法；weight 若存在须为 [1, MAX_CARD_WEIGHT] 的有限数 */
function isValidCoreCardEntry(e: unknown): boolean {
  if (typeof e === 'string') return isValidCardId(e);
  if (!e || typeof e !== 'object' || Array.isArray(e)) return false;
  const c = e as Record<string, unknown>;
  if (!isValidCardId(c.id)) return false;
  if (c.weight === undefined) return true;
  return (
    typeof c.weight === 'number' &&
    Number.isFinite(c.weight) &&
    c.weight >= 1 &&
    c.weight <= MAX_CARD_WEIGHT
  );
}

function isValidArchetype(v: unknown): v is Archetype {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
  const a = v as Record<string, unknown>;
  const name = a.name;
  if (!name || typeof name !== 'object' || Array.isArray(name)) return false;
  const names = name as Record<string, unknown>;
  if (
    typeof a.id !== 'string' ||
    a.id.length === 0 ||
    a.id.length > 128 ||
    typeof a.klass !== 'string' ||
    a.klass.length === 0 ||
    a.klass.length > 64 ||
    typeof names.zh !== 'string' ||
    names.zh.length === 0 ||
    names.zh.length > 200 ||
    typeof names.en !== 'string' ||
    names.en.length === 0 ||
    names.en.length > 200 ||
    !Array.isArray(a.coreCards) ||
    a.coreCards.length === 0 ||
    a.coreCards.length > MAX_CORE_CARDS ||
    !a.coreCards.every(isValidCoreCardEntry) ||
    !Number.isInteger(a.minMatches) ||
    (a.minMatches as number) < 1 ||
    (a.minMatches as number) > a.coreCards.length
  ) {
    return false;
  }
  // excludeCards 可选；出现即须整体合法（fail-close：半合法条目整条丢弃）
  if (a.excludeCards !== undefined) {
    if (
      !Array.isArray(a.excludeCards) ||
      a.excludeCards.length > MAX_CORE_CARDS ||
      !a.excludeCards.every(isValidCardId)
    ) {
      return false;
    }
  }
  return true;
}

/** 去掉 CORE_/VAN_ 前缀，便于核心系列与经典 id 对齐比较。口径与 stripSetPrefix 同一源。 */
export function normalizeCardId(cardId: string): string {
  return stripSetPrefix(cardId);
}

/** 加载期预归一的原型（D-19）：match() 不再对每张核心卡逐次 normalizeCardId */
interface CompiledArchetype {
  arch: Archetype;
  coreNorm: string[];
  weights: number[];
  totalWeight: number;
  excludeNorm: string[];
}

function compileArchetype(arch: Archetype): CompiledArchetype {
  const coreNorm: string[] = [];
  const weights: number[] = [];
  let totalWeight = 0;
  for (const entry of arch.coreCards) {
    const w = archetypeCardWeight(entry);
    coreNorm.push(normalizeCardId(archetypeCardId(entry)));
    weights.push(w);
    totalWeight += w;
  }
  return {
    arch,
    coreNorm,
    weights,
    totalWeight,
    excludeNorm: (arch.excludeCards ?? []).map(normalizeCardId),
  };
}

/** 输出用：分数/置信度保留 3 位小数，保证 VM 序列化指纹稳定 */
function round3(v: number): number {
  return Math.round(v * 1000) / 1000;
}

/**
 * 对手原型库：从本地 JSON 加载，按已打牌与职业匹配最可能的套路。
 * 原型定义需随天梯环境手工维护。
 */
export class ArchetypeDb {
  private list: Archetype[] = [];
  private compiled: CompiledArchetype[] = [];
  /** 当前生效文件标注的补丁号（D12）；旧文件没有这个字段时 undefined */
  private patch: string | undefined;

  private setList(list: Archetype[], patch?: string): void {
    this.list = list;
    this.compiled = list.map(compileArchetype);
    this.patch = patch;
  }

  /** 原型库标注的补丁号；未标注时 undefined（过期判定据此不下结论） */
  patchTag(): string | undefined {
    return this.patch;
  }

  /** 相对上游当前构筑补丁版本（如 `36.6`）是否已过期（D12）；信息不全时返回 false */
  isStale(upstreamPatch: string | undefined): boolean {
    return archetypesStale(this.patch, upstreamPatch);
  }

  /** 按优先级加载：先用户目录后内置；文件不存在/损坏则跳过继续尝试 */
  loadFromFiles(paths: string[]): void {
    this.setList([]);
    for (const f of paths) {
      try {
        if (!fs.existsSync(f)) continue;
        const maxBytes = 5 * 1024 * 1024;
        const inAsar = /\.asar(?:[\\/]|$)/i.test(f);
        if (!inAsar && fs.statSync(f).size > maxBytes) continue;
        const text = fs.readFileSync(f, 'utf8');
        if (Buffer.byteLength(text, 'utf8') > maxBytes) continue;
        const raw = JSON.parse(text) as ArchetypesFile | null;
        if (!raw || !Array.isArray(raw.archetypes)) continue;
        const valid = raw.archetypes.slice(0, MAX_ARCHETYPES).filter(isValidArchetype);
        // 空文件或只有半合法条目的高优先级文件不能遮蔽后续内置数据。
        if (valid.length === 0) continue;
        this.setList(valid, typeof raw.patch === 'string' ? raw.patch : undefined);
        return;
      } catch {
        /* 损坏则尝试下一个 */
      }
    }
  }

  /** 测试注入：不经文件直接设置原型列表 */
  loadFromArray(archetypes: Archetype[]): void {
    this.setList(archetypes.slice(0, MAX_ARCHETYPES).filter(isValidArchetype));
  }

  /**
   * 在已打牌中匹配原型（v3 带权评分 + 置信门槛）。
   *
   * 逐原型计算（仅同职业）：
   *   matchedCount = 命中核心卡张数（id 归一化后交集）；**不受负信号惩罚**，UI 显示的是真实命中数；
   *   rawScore     = 命中卡权重之和；
   *   score        = rawScore 按负信号惩罚：每命中一张 excludeCards 乘 0.25（只作用于 evidence 与排序）；
   *   totalWeight  = 该原型全部核心卡权重之和。
   *
   * 硬门槛（不满足直接淘汰，fail-close）：
   *   1) matchedCount ≥ minMatches（沿用数据作者阈值）；
   *   2) 单卡特例：matchedCount == 1 时，命中卡权重须 ≥ SINGLE_HIT_MIN_WEIGHT(3)，
   *      即只有任务卡这类独占决定性签名才允许单卡定论，否则等第二张；
   *   3) confidence ≥ ARCHETYPE_CONFIDENCE_GATE(0.3)。
   *
   * 置信度公式（三个线性因子相乘，全部 0–1、可口算）：
   *   evidence = min(1, score / 4)          —— 绝对证据量：带权命中 4 分即视为充分（含负信号惩罚）；
   *   coverage = rawScore / totalWeight     —— 命中权重占比：签名看到得越全越像（D-18：不再二次吃惩罚）；
   *   sample   = min(1, 已打出张数 / 4)      —— 观测样本量：打出 4 张后视为观测充分；
   *   confidence = evidence × (0.6 + 0.4 × coverage) × (0.8 + 0.2 × sample)
   *   （coverage/sample 只做 0.6–1 / 0.8–1 的调制，避免长核心表原型或开局早期被过度惩罚；
   *     命中数本身经由 score 每张至少 +1 分及门槛 1/2 参与，不再单列因子。）
   *
   * 选优与歧义：按 score 降序取榜首（同分取 confidence 高者，再同则保数据文件顺序）；
   * 榜首与次名分差 < AMBIGUOUS_SCORE_MARGIN(1) 时置 ambiguous=true（仍返回榜首，接口兼容优先）。
   */
  match(
    klass: string | undefined,
    playedCardIds: string[],
    lang: 'zh' | 'en',
  ): ArchetypeMatch | null {
    if (!klass || this.list.length === 0) return null;

    const played = new Set(playedCardIds.map(normalizeCardId));
    const candidates: Array<{
      arch: Archetype;
      matchedCount: number;
      score: number;
      confidence: number;
    }> = [];

    for (const { arch, coreNorm, weights, totalWeight, excludeNorm } of this.compiled) {
      if (arch.klass !== klass) continue;
      let matchedCount = 0;
      let rawScore = 0;
      let maxHitWeight = 0;
      for (let i = 0; i < coreNorm.length; i++) {
        if (!played.has(coreNorm[i])) continue;
        const w = weights[i];
        matchedCount++;
        rawScore += w;
        if (w > maxHitWeight) maxHitWeight = w;
      }
      if (matchedCount < arch.minMatches) continue;
      if (matchedCount === 1 && maxHitWeight < SINGLE_HIT_MIN_WEIGHT) continue;

      // 负信号：打出 excludeCards 即强降权（不清零：可能是随机生成卡）；只降 score，coverage 用原始命中
      let score = rawScore;
      for (const id of excludeNorm) {
        if (played.has(id)) score *= EXCLUDE_SCORE_PENALTY;
      }

      const evidence = Math.min(1, score / EVIDENCE_FULL_SCORE);
      const coverage = totalWeight > 0 ? rawScore / totalWeight : 0;
      const sample = Math.min(1, played.size / SAMPLE_FULL_PLAYED);
      const confidence = evidence * (0.6 + 0.4 * coverage) * (0.8 + 0.2 * sample);
      if (confidence < ARCHETYPE_CONFIDENCE_GATE) continue;

      candidates.push({ arch, matchedCount, score, confidence });
    }

    if (candidates.length === 0) return null;
    // Array.prototype.sort 稳定：同分同置信时保持数据文件顺序，输出确定
    candidates.sort((a, b) => b.score - a.score || b.confidence - a.confidence);
    const best = candidates[0];
    const runner = candidates[1];
    const ambiguous = !!runner && best.score - runner.score < AMBIGUOUS_SCORE_MARGIN;

    const bestCompiled = this.compiled.find((item) => item.arch === best.arch)!;
    const core = best.arch.coreCards.map((entry, i) => ({
      cardId: archetypeCardId(entry),
      seen: played.has(bestCompiled.coreNorm[i]),
    }));
    return {
      name: lang === 'zh' ? best.arch.name.zh : best.arch.name.en,
      matchedCount: best.matchedCount,
      score: round3(best.score),
      confidence: round3(best.confidence),
      ambiguous,
      core,
    };
  }
}
