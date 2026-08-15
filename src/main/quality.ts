import { readJsonObjectSafe, writeJsonAtomic } from './fsSafe';

/**
 * 品质档案：记住"某套卡组里的某张卡是什么品质"（1 金色 / 2 钻石 / 3 异画），
 * 对局中从 Power.log 的 PREMIUM 标签学习，跨对局持久化。
 * 卡组码本身不携带品质信息，这是唯一可靠的数据来源。
 * 竞技场等场景下 deckKey 会无限增长，滚动淘汰最旧档案。
 */
export const MAX_QUALITY_DECKS = 400;
const MAX_QUALITY_CARDS_PER_DECK = 5000;

function sanitizeQualityData(raw: Record<string, unknown>): Record<string, Record<string, number>> {
  const out: Record<string, Record<string, number>> = {};
  const entries = Object.entries(raw).slice(-MAX_QUALITY_DECKS);
  for (const [deckKey, cards] of entries) {
    if (!deckKey || deckKey.length > 20_000 || !cards || typeof cards !== 'object' || Array.isArray(cards)) {
      continue;
    }
    const clean: Record<string, number> = {};
    for (const [dbfId, premium] of Object.entries(cards).slice(-MAX_QUALITY_CARDS_PER_DECK)) {
      if (!/^\d{1,10}$/.test(dbfId) || !Number.isInteger(premium) || premium < 1 || premium > 3) continue;
      clean[dbfId] = premium;
    }
    if (Object.keys(clean).length) out[deckKey] = clean;
  }
  return out;
}

/** 按卡组码记住 PREMIUM；超出 MAX_QUALITY_DECKS 时淘汰最旧条目 */
export class QualityStore {
  private data: Record<string, Record<string, number>> = {};
  private dirty = false;
  private persistTimer: ReturnType<typeof setTimeout> | null = null;
  private persistDebounceMs: number;

  constructor(private file?: string, opts?: { persistDebounceMs?: number }) {
    this.persistDebounceMs = opts?.persistDebounceMs ?? 250;
    if (file) {
      // 根不是对象（null / 数组 / 半截 JSON）时回退空对象并备份坏文件
      this.data = sanitizeQualityData(readJsonObjectSafe<Record<string, unknown>>(file, {}));
    }
  }

  get(deckKey: string): Record<string, number> | undefined {
    return this.data[deckKey];
  }

  /** 记录品质（只升不降），返回是否有变化 */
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
    this.evictIfNeeded(deckKey);
    const d = (this.data[deckKey] ??= {});
    const k = String(dbfId);
    if ((d[k] ?? 0) >= premium) return false;
    if (!(k in d) && Object.keys(d).length >= MAX_QUALITY_CARDS_PER_DECK) {
      delete d[Object.keys(d)[0]];
    }
    d[k] = premium;
    this.dirty = true;
    this.scheduleSave();
    return true;
  }

  private evictIfNeeded(deckKey: string): void {
    if (this.data[deckKey]) return;
    const keys = Object.keys(this.data);
    if (keys.length < MAX_QUALITY_DECKS) return;
    const drop = keys.length - MAX_QUALITY_DECKS + 1;
    for (let i = 0; i < drop; i++) delete this.data[keys[i]];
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
      writeJsonAtomic(this.file, this.data);
      this.dirty = false;
    } catch {
      /* 忽略写入失败 */
    }
  }

  dispose(): void {
    this.flush();
  }
}
