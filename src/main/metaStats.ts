import * as fs from 'node:fs';
import { normalizeCardId } from './archetypes';

/** 单卡 meta 表现（胜率 / 调度留牌） */
export interface MetaCardStats {
  wr?: number;
  mullKeep?: number;
  mullWr?: number;
  wrN?: number;
  mullKeepN?: number;
  mullWrN?: number;
  wrReliable?: boolean;
  mullKeepReliable?: boolean;
  mullWrReliable?: boolean;
  /** false：该指标从非切片顶层补回，UI 不得当切片可信建议 */
  wrSliced?: boolean;
  mullKeepSliced?: boolean;
  mullWrSliced?: boolean;
}

export type MetaMetricSource = 'sample' | 'local' | 'cloud';
export interface MetaCardSources {
  wr?: MetaMetricSource;
  mullKeep?: MetaMetricSource;
  mullWr?: MetaMetricSource;
}

interface MetaStatsFile {
  version?: number;
  /** 内置演示样本标志：true 时 UI 须标注「示例数据」 */
  _sample?: boolean;
  cards?: Record<string, MetaCardStats>;
}

/**
 * 单文件 / 单次合入的条目护栏（D-36）：可收藏卡全集约 5 千、标准环境实际数百条；
 * 上游一旦失控（例如把整张明细表塞进来）也不会让 AppState 广播随之膨胀。超出部分丢弃并 warn 一次。
 */
export const MAX_META_CARDS = 10_000;
let metaCapWarned = false;

function capEntries<T>(entries: [string, T][], source: string): [string, T][] {
  if (entries.length <= MAX_META_CARDS) return entries;
  if (!metaCapWarned) {
    metaCapWarned = true;
    console.warn(`[metaStats] ${source}: ${entries.length} entries exceed cap ${MAX_META_CARDS}`);
  }
  return entries.slice(0, MAX_META_CARDS);
}

export function metaStatsOrNull<T>(empty: boolean, value: T): T | null {
  return empty ? null : value;
}

export function metaStatsSampleFlag(empty: boolean, sample: boolean): boolean {
  return !empty && sample;
}

/** tooltip「示例数据」：该指标标了 sample，或未标且整库是演示样本 */
export function metaSampleNeedsTag(
  metricSource: MetaMetricSource | undefined,
  sampleFlag: boolean | undefined,
): boolean {
  return metricSource === 'sample' || (metricSource == null && !!sampleFlag);
}

function sanitizeStats(v: unknown): MetaCardStats | undefined {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return undefined;
  const st = v as Record<string, unknown>;
  const entry: MetaCardStats = {};
  if (typeof st.wr === 'number' && Number.isFinite(st.wr) && st.wr >= 0 && st.wr <= 100) {
    entry.wr = st.wr;
  }
  if (
    typeof st.mullKeep === 'number' &&
    Number.isFinite(st.mullKeep) &&
    st.mullKeep >= 0 &&
    st.mullKeep <= 100
  ) {
    entry.mullKeep = st.mullKeep;
  }
  if (
    typeof st.mullWr === 'number' &&
    Number.isFinite(st.mullWr) &&
    st.mullWr >= 0 &&
    st.mullWr <= 100
  ) {
    entry.mullWr = st.mullWr;
  }
  for (const key of ['wrN', 'mullKeepN', 'mullWrN'] as const) {
    const value = st[key];
    if (
      typeof value === 'number' &&
      Number.isFinite(value) &&
      value >= 0 &&
      value <= 1_000_000_000_000
    ) {
      entry[key] = Math.floor(value);
    }
  }
  for (const key of [
    'wrReliable',
    'mullKeepReliable',
    'mullWrReliable',
    'wrSliced',
    'mullKeepSliced',
    'mullWrSliced',
  ] as const) {
    if (typeof st[key] === 'boolean') entry[key] = st[key];
  }
  pruneMetricBundle(entry, 'wr', 'wrN', 'wrReliable', 'wrSliced');
  pruneMetricBundle(entry, 'mullKeep', 'mullKeepN', 'mullKeepReliable', 'mullKeepSliced');
  pruneMetricBundle(entry, 'mullWr', 'mullWrN', 'mullWrReliable', 'mullWrSliced');
  if (
    entry.wr === undefined &&
    entry.mullKeep === undefined &&
    entry.mullWr === undefined &&
    entry.wrN === undefined &&
    entry.mullKeepN === undefined &&
    entry.mullWrN === undefined
  ) {
    return undefined;
  }
  return entry;
}

/**
 * 合法束：有百分比、或 {N, reliable:false} 的低样本条目。
 * reliable===true 或已有百分比时必须有数值；只在既无百分比也无 N 时清掉孤立元数据。
 */
function pruneMetricBundle(
  entry: MetaCardStats,
  valueKey: 'wr' | 'mullKeep' | 'mullWr',
  nKey: 'wrN' | 'mullKeepN' | 'mullWrN',
  reliableKey: 'wrReliable' | 'mullKeepReliable' | 'mullWrReliable',
  slicedKey: 'wrSliced' | 'mullKeepSliced' | 'mullWrSliced',
): void {
  const hasValue = entry[valueKey] !== undefined;
  const hasN = entry[nKey] !== undefined;
  if (entry[reliableKey] === true && !hasValue) {
    delete entry[valueKey];
    delete entry[nKey];
    delete entry[reliableKey];
    delete entry[slicedKey];
    return;
  }
  if (!hasValue && !hasN) {
    delete entry[nKey];
    delete entry[reliableKey];
    delete entry[slicedKey];
  }
}

/** 规范化别名重复时也按完整指标组替换，避免新 value 继承旧 alias 的 N/reliable。 */
function replaceMetricBundles(target: MetaCardStats, incoming: MetaCardStats): void {
  applyMetricBundle(target, incoming, 'wr', 'wrN', 'wrReliable', 'wrSliced');
  applyMetricBundle(
    target,
    incoming,
    'mullKeep',
    'mullKeepN',
    'mullKeepReliable',
    'mullKeepSliced',
  );
  applyMetricBundle(target, incoming, 'mullWr', 'mullWrN', 'mullWrReliable', 'mullWrSliced');
}

/**
 * 同一规范化 id 的两个别名条目（CORE_X 与 X）合并（D-05）：两边都带分母时按分母加权合并
 * （value = Σ value×N / ΣN，N 相加，reliable 需两边同时可靠）；任一边缺分母则退回
 * 「完整指标组替换」（新条目胜出，不继承旧元数据）。
 */
function mergeMetricBundlesWeighted(target: MetaCardStats, incoming: MetaCardStats): void {
  const bundles = [
    ['wr', 'wrN', 'wrReliable', 'wrSliced'],
    ['mullKeep', 'mullKeepN', 'mullKeepReliable', 'mullKeepSliced'],
    ['mullWr', 'mullWrN', 'mullWrReliable', 'mullWrSliced'],
  ] as const;
  for (const [valueKey, nKey, reliableKey, slicedKey] of bundles) {
    const tv = target[valueKey];
    const tn = target[nKey];
    const iv = incoming[valueKey];
    const inN = incoming[nKey];
    if (
      tv !== undefined &&
      tn !== undefined &&
      iv !== undefined &&
      inN !== undefined &&
      tn + inN > 0
    ) {
      target[valueKey] = (tv * tn + iv * inN) / (tn + inN);
      target[nKey] = tn + inN;
      target[reliableKey] = target[reliableKey] === true && incoming[reliableKey] === true;
      if (target[slicedKey] === false || incoming[slicedKey] === false) {
        target[slicedKey] = false;
      } else if (incoming[slicedKey] !== undefined) {
        target[slicedKey] = incoming[slicedKey];
      }
      continue;
    }
    applyMetricBundle(target, incoming, valueKey, nKey, reliableKey, slicedKey);
  }
}

function applyMetricBundle(
  target: MetaCardStats,
  incoming: MetaCardStats,
  valueKey: 'wr' | 'mullKeep' | 'mullWr',
  nKey: 'wrN' | 'mullKeepN' | 'mullWrN',
  reliableKey: 'wrReliable' | 'mullKeepReliable' | 'mullWrReliable',
  slicedKey: 'wrSliced' | 'mullKeepSliced' | 'mullWrSliced',
): void {
  const hasValue = incoming[valueKey] !== undefined;
  const hasN = incoming[nKey] !== undefined;
  const hasReliable = incoming[reliableKey] !== undefined;
  const hasSliced = incoming[slicedKey] !== undefined;
  if (hasValue) {
    target[valueKey] = incoming[valueKey] as number;
    if (hasN) target[nKey] = incoming[nKey] as number;
    else delete target[nKey];
    if (hasReliable) target[reliableKey] = incoming[reliableKey] as boolean;
    else delete target[reliableKey];
    if (hasSliced) target[slicedKey] = incoming[slicedKey] as boolean;
    else delete target[slicedKey];
    return;
  }
  // N-only 合法束只填空槽；有本地百分比时不让孤立 N/reliable 污染。
  if (!hasN && !hasReliable && !hasSliced) return;
  if (target[valueKey] !== undefined) return;
  if (hasN) target[nKey] = incoming[nKey] as number;
  if (hasReliable) target[reliableKey] = incoming[reliableKey] as boolean;
  if (hasSliced) target[slicedKey] = incoming[slicedKey] as boolean;
}

/** 发现助手抽到胜率：样本库或 wrReliable===false 不下伪分。 */
export function discoverWrFromStats(
  st: MetaCardStats | undefined,
  sample: boolean,
): { wr: number; wrN?: number } | undefined {
  if (sample) return undefined;
  if (!st || st.wr == null || !Number.isFinite(st.wr)) return undefined;
  if (st.wrReliable === false) return undefined;
  return { wr: st.wr, ...(st.wrN != null ? { wrN: st.wrN } : {}) };
}

/**
 * 本地 meta 表现库：用户目录优先、内置 data/ 兜底。
 * 无有效 cards 时 isEmpty()，悬浮层自动隐藏相关 UI。
 */
/** 一次成功加载的解析结果（M-26 记忆化用）；条目对象视为不可变，恢复时只浅拷贝容器 */
interface LoadedMeta {
  signature: string;
  cards: Record<string, MetaCardStats>;
  provenance: Map<string, 'sample' | 'real'>;
  metricSources: Map<string, MetaCardSources>;
}

/** 文件集签名：路径 + mtime + size；任一变化即重新解析 */
function metaFilesSignature(paths: string[]): string {
  return paths
    .map((f) => {
      try {
        const st = fs.statSync(f);
        return `${f}|${st.mtimeMs}|${st.size}`;
      } catch {
        return `${f}|missing`;
      }
    })
    .join('\n');
}

export class MetaStatsDb {
  private cards: Record<string, MetaCardStats> = {};
  /** 归一化 id → 条目，支持 CORE_ 双向匹配 */
  private byNorm = new Map<string, MetaCardStats>();
  /** 归一化 id → 数据来源；用于防止部分真实数据把残留样本伪装成真实。 */
  private provenance = new Map<string, 'sample' | 'real'>();
  /** 指标级来源，防止部分云字段把保留的本地指标伪装成云数据。 */
  private metricSources = new Map<string, MetaCardSources>();
  /** 最近一次成功解析（M-26：卡组 / 切片每次变化都会重读 meta-stats.json，一局两三次） */
  private lastLoaded: LoadedMeta | null = null;
  /**
   * 演示模式（D5）。关闭（默认）时内置 `_sample` 合成数不进可见视图：
   * 云统计关掉宁可空着留换建议与胜率，也不拿伪造数字冒充真实统计——
   * 靠一行「示例数据」小字挡不住用户当真。样本仍完整解析在 lastLoaded 里，随开关即时切换。
   */
  private demoMode = false;

  /** 切换演示模式；实际变化时重建可见视图并返回 true（调用方据此抬 metaStatsRevision）。 */
  setDemoMode(on: boolean): boolean {
    const next = !!on;
    if (this.demoMode === next) return false;
    this.demoMode = next;
    if (this.lastLoaded) this.restore(this.lastLoaded);
    return true;
  }

  demoModeEnabled(): boolean {
    return this.demoMode;
  }

  /**
   * 按优先级加载：先用户目录后内置；文件不存在/损坏则跳过继续尝试。
   * 文件集（路径 + mtime + size）与上次成功加载一致时直接从记忆恢复，不再读盘解析。
   */
  loadFromFiles(paths: string[], opts?: { demoMode?: boolean }): void {
    if (opts?.demoMode !== undefined) this.demoMode = !!opts.demoMode;
    const signature = metaFilesSignature(paths);
    if (this.lastLoaded && this.lastLoaded.signature === signature) {
      this.restore(this.lastLoaded);
      return;
    }
    this.cards = {};
    this.byNorm.clear();
    this.provenance.clear();
    this.metricSources.clear();
    for (const f of paths) {
      try {
        if (!fs.existsSync(f)) continue;
        const maxBytes = 20 * 1024 * 1024;
        const inAsar = /\.asar(?:[\\/]|$)/i.test(f);
        if (!inAsar && fs.statSync(f).size > maxBytes) continue;
        const text = fs.readFileSync(f, 'utf8');
        if (Buffer.byteLength(text, 'utf8') > maxBytes) continue;
        const raw = JSON.parse(text) as MetaStatsFile;
        if (
          !raw ||
          typeof raw.cards !== 'object' ||
          raw.cards === null ||
          Array.isArray(raw.cards)
        ) {
          continue;
        }
        const next: Record<string, MetaCardStats> = {};
        const provenance = new Map<string, 'sample' | 'real'>();
        const metricSources = new Map<string, MetaCardSources>();
        for (const [id, st] of capEntries(Object.entries(raw.cards), f)) {
          if (!id || id.length > 128) continue;
          const normalized = normalizeCardId(id);
          const entry = normalized ? sanitizeStats(st) : undefined;
          if (!entry) continue;
          const merged = { ...(next[normalized] ?? {}) };
          mergeMetricBundlesWeighted(merged, entry);
          next[normalized] = merged;
          provenance.set(normalized, raw._sample === true ? 'sample' : 'real');
          const source: MetaMetricSource = raw._sample === true ? 'sample' : 'local';
          const sources = metricSources.get(normalized) ?? {};
          if (entry.wr !== undefined) sources.wr = source;
          if (entry.mullKeep !== undefined) sources.mullKeep = source;
          if (entry.mullWr !== undefined) sources.mullWr = source;
          metricSources.set(normalized, sources);
        }
        if (Object.keys(next).length === 0) {
          // 合法但空（cards:{} 或条目全部无效）：视为未命中，继续尝试下一路径（内置样本兜底）
          continue;
        }
        this.lastLoaded = { signature, cards: next, provenance, metricSources };
        this.restore(this.lastLoaded);
        return;
      } catch {
        /* 损坏则尝试下一个 */
      }
    }
    // 全部未命中：也记住「空」结果，避免每次卡组变化都重复 stat + 读盘
    this.lastLoaded = {
      signature,
      cards: {},
      provenance: new Map(),
      metricSources: new Map(),
    };
  }

  private restore(loaded: LoadedMeta): void {
    // D5：演示模式关闭时，`_sample` 条目一律不进可见视图（仍保留在 lastLoaded 里，随开关即时恢复）
    const hidden = (id: string): boolean =>
      !this.demoMode && loaded.provenance.get(id) === 'sample';
    const cards: Record<string, MetaCardStats> = {};
    for (const [id, stats] of Object.entries(loaded.cards)) {
      if (!hidden(id)) cards[id] = stats;
    }
    this.cards = cards;
    this.byNorm = new Map(Object.entries(cards));
    this.provenance = new Map([...loaded.provenance].filter(([id]) => !hidden(id)));
    this.metricSources = new Map(
      [...loaded.metricSources]
        .filter(([id]) => !hidden(id))
        .map(([id, sources]) => [id, { ...sources }]),
    );
  }

  /** 按 cardId 查询（含 CORE_ 前缀归一化） */
  get(cardId: string): MetaCardStats | undefined {
    if (!cardId) return undefined;
    return this.byNorm.get(normalizeCardId(cardId)) ?? this.cards[cardId];
  }

  /** 发现助手：挂上抽到胜率（样本库 / 明确不可靠不下伪分） */
  attachDiscoverWr<T extends { cardId: string; wr?: number; wrN?: number }>(
    cards: readonly T[],
  ): T[] {
    const sample = this.isSample();
    return cards.map((c) => {
      const wr = discoverWrFromStats(this.get(c.cardId), sample);
      if (!wr) return c;
      return { ...c, wr: wr.wr, ...(wr.wrN != null ? { wrN: wr.wrN } : {}) };
    });
  }

  /** 无有效条目时为 true（功能应隐藏） */
  isEmpty(): boolean {
    return Object.keys(this.cards).length === 0;
  }

  /**
   * 合入外部统计（如 Firestone 公开 API）。
   * 真实本地条目按规范化 cardId 合并；若当前是演示样本，则只保留云端明确覆盖的真实字段，
   * 并清掉未覆盖样本，避免全局 sample 标志翻转后把样本伪装成真实。
   */
  mergeExternal(map: Record<string, MetaCardStats>): void {
    if (!map || typeof map !== 'object' || Array.isArray(map)) return;
    const external = new Map<string, MetaCardStats>();
    for (const [id, st] of capEntries(Object.entries(map), 'mergeExternal')) {
      if (!id || id.length > 128) continue;
      const normalized = normalizeCardId(id);
      const entry = normalized ? sanitizeStats(st) : undefined;
      if (!entry) continue;
      const merged = { ...(external.get(normalized) ?? {}) };
      mergeMetricBundlesWeighted(merged, entry);
      external.set(normalized, merged);
    }
    if (external.size === 0) return;

    for (const [id, entry] of external) {
      // 样本字段不能混进真实条目：样本命中时从空对象开始，仅保留云端明确提供的字段。
      const cur: MetaCardStats =
        this.provenance.get(id) === 'sample' ? {} : { ...(this.cards[id] ?? {}) };
      const sources: MetaCardSources =
        this.provenance.get(id) === 'sample' ? {} : { ...(this.metricSources.get(id) ?? {}) };
      // 每项指标原子替换 value + N + reliable；没有 value 的孤立元数据绝不污染本地值。
      replaceMetricBundles(cur, entry);
      if (entry.wr !== undefined) sources.wr = 'cloud';
      if (entry.mullKeep !== undefined) sources.mullKeep = 'cloud';
      if (entry.mullWr !== undefined) sources.mullWr = 'cloud';
      this.cards[id] = cur;
      this.byNorm.set(id, cur);
      this.provenance.set(id, 'real');
      this.metricSources.set(id, sources);
    }

    // UI 只有全局 sample 标志，无法逐卡标注。合入部分真实数据后清掉所有未覆盖样本，
    // 比把它们随全局标志翻转后伪装成真实数据更安全。
    for (const [id, source] of [...this.provenance]) {
      if (source !== 'sample') continue;
      delete this.cards[id];
      this.byNorm.delete(id);
      this.provenance.delete(id);
      this.metricSources.delete(id);
    }
  }

  /** 当前数据是否为内置演示样本（UI 据此标注「示例数据」） */
  isSample(): boolean {
    for (const source of this.provenance.values()) {
      if (source === 'sample') return true;
    }
    return false;
  }

  /** 供 AppState 广播的原始 map（条目数受 MAX_META_CARDS 护栏约束，浅拷贝即可） */
  toMap(): Record<string, MetaCardStats> {
    return { ...this.cards };
  }

  toSourceMap(): Record<string, MetaCardSources> {
    const out: Record<string, MetaCardSources> = {};
    for (const [id, sources] of this.metricSources) out[id] = { ...sources };
    return out;
  }
}
