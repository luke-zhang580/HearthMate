import { readJsonObjectSafe, writeJsonAtomic } from './fsSafe';

/**
 * 品质档案：记住"某张卡（dbfId）见过的最高品质"（1 金色 / 2 钻石 / 3 异画），
 * 对局中从 Power.log 的 PREMIUM 标签学习，跨对局持久化。
 * 卡组码本身不携带品质信息，这是唯一可靠的数据来源。
 *
 * v2 起主存储为全局 dbfId → premium 档案：品质本质上属于收藏而非某套卡组，
 * 旧的按 deckKey（卡组码 hash / 槽位 id）存储会在"改一张卡 = 新 deckKey"时整套重学。
 * get(deckKey) 保持旧签名，返回全局档案的合并视图；消费方（tracker.applyActiveDeck）
 * 只把命中卡组条目的 dbf 投影到卡组视图，卡组外的 dbf 自然被忽略。
 * 有意接受的局限：同一张卡在不同卡组放不同版本时，一律按已见过的最高品质显示。
 *
 * 磁盘格式 v2：{ version: 2, global: { dbfId: premium } }。
 * 旧格式（无版本字段，deckKey → { dbfId: premium }）读到时迁移：
 * 全部合并进全局档案，同 dbf 冲突宁可保守取最高品质。
 */
export const QUALITY_FILE_VERSION = 2;
/** 全局 dbfId 条目上限：超出按插入序滚动淘汰最旧；正常收藏（数千张）远达不到 */
export const MAX_QUALITY_ENTRIES = 20_000;

function validQualityEntry(dbfId: string, premium: unknown): premium is number {
  return (
    /^\d{1,10}$/.test(dbfId) &&
    Number.isInteger(premium) &&
    (premium as number) >= 1 &&
    (premium as number) <= 3
  );
}

/** v2 格式的 global 字段清洗：丢非法条目，超上限保留最后 N 条 */
function sanitizeGlobalCards(raw: unknown): Map<string, number> {
  const out = new Map<string, number>();
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const [dbfId, premium] of Object.entries(raw).slice(-MAX_QUALITY_ENTRIES)) {
    if (!validQualityEntry(dbfId, premium)) continue;
    out.set(dbfId, premium);
  }
  return out;
}

/** 旧 per-deck 格式迁移：合并所有卡组的档案，同 dbf 取最高品质（宁可保守多显示） */
function migrateLegacyQualityData(raw: Record<string, unknown>): Map<string, number> {
  const out = new Map<string, number>();
  for (const [deckKey, cards] of Object.entries(raw)) {
    if (
      !deckKey ||
      deckKey.length > 20_000 ||
      !cards ||
      typeof cards !== 'object' ||
      Array.isArray(cards)
    ) {
      continue;
    }
    for (const [dbfId, premium] of Object.entries(cards)) {
      if (!validQualityEntry(dbfId, premium)) continue;
      if ((out.get(dbfId) ?? 0) < premium) out.set(dbfId, premium);
    }
  }
  while (out.size > MAX_QUALITY_ENTRIES) out.delete(out.keys().next().value!);
  return out;
}

/** 全局品质档案（dbfId → 最高 premium）；deckKey 参数仅为 API 兼容保留 */
export class QualityStore {
  private global = new Map<string, number>();
  private dirty = false;
  private persistTimer: ReturnType<typeof setTimeout> | null = null;
  private persistDebounceMs: number;

  constructor(
    private file?: string,
    opts?: { persistDebounceMs?: number },
  ) {
    this.persistDebounceMs = opts?.persistDebounceMs ?? 250;
    if (!file) return;
    // 根不是对象（null / 数组 / 半截 JSON）时回退空对象并备份坏文件
    const raw = readJsonObjectSafe<Record<string, unknown>>(file, {});
    if (typeof raw.version === 'number') {
      // 版本化格式：只认识 v2。未知（更新）版本从空档案开始且不标脏，
      // 避免降级运行时一读盘就用空数据覆盖新格式文件；品质是可再学习数据，损失可接受。
      if (raw.version === QUALITY_FILE_VERSION) this.global = sanitizeGlobalCards(raw.global);
      return;
    }
    // 旧格式：迁移合并进全局档案；有迁移内容时标脏，尽快以 v2 格式重写落盘
    this.global = migrateLegacyQualityData(raw);
    if (this.global.size) {
      this.dirty = true;
      this.scheduleSave();
    }
  }

  /**
   * 合并视图：返回全局档案（dbfId → premium）的投影快照。
   * 消费方只应用命中卡组条目的 dbf，因此"改一张卡 → 新 deckKey"不再丢档案。
   * 空 deckKey（无活跃卡组）与空档案返回 undefined，语义与旧 API 一致。
   */
  get(deckKey: string): Record<string, number> | undefined {
    if (!deckKey || this.global.size === 0) return undefined;
    return Object.fromEntries(this.global);
  }

  /** 记录品质（全局只升不降），返回是否有变化；空 deckKey（无活跃卡组）不学习 */
  set(deckKey: string, dbfId: number, premium: number): boolean {
    if (
      !deckKey ||
      deckKey.length > 20_000 ||
      !Number.isInteger(dbfId) ||
      dbfId <= 0 ||
      !Number.isInteger(premium) ||
      premium < 1 ||
      premium > 3
    ) {
      return false;
    }
    const k = String(dbfId);
    if ((this.global.get(k) ?? 0) >= premium) return false;
    if (!this.global.has(k) && this.global.size >= MAX_QUALITY_ENTRIES) {
      this.global.delete(this.global.keys().next().value!);
    }
    this.global.set(k, premium);
    this.dirty = true;
    this.scheduleSave();
    return true;
  }

  private scheduleSave(): void {
    if (!this.file || this.persistTimer) return;
    if (this.persistDebounceMs <= 0) {
      this.flush();
      return;
    }
    this.persistTimer = setTimeout(() => {
      this.persistTimer = null;
      this.flush();
    }, this.persistDebounceMs);
    this.persistTimer.unref?.();
  }

  flush(): void {
    if (this.persistTimer) {
      clearTimeout(this.persistTimer);
      this.persistTimer = null;
    }
    if (!this.file || !this.dirty) return;
    try {
      writeJsonAtomic(this.file, {
        version: QUALITY_FILE_VERSION,
        global: Object.fromEntries(this.global),
      });
      this.dirty = false;
    } catch {
      /* 忽略写入失败 */
    }
  }

  dispose(): void {
    this.flush();
  }
}
