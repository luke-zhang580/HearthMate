import * as fs from 'node:fs';

/** 单卡 meta 表现（胜率 / 调度留牌） */
export interface MetaCardStats {
  wr?: number;
  mullKeep?: number;
  mullWr?: number;
}

interface MetaStatsFile {
  version?: number;
  cards?: Record<string, MetaCardStats>;
}

/** 去掉 CORE_ 前缀，便于核心系列与经典 id 对齐 */
function normalizeCardId(cardId: string): string {
  return cardId.replace(/^CORE_/, '');
}

/**
 * 本地 meta 表现库：用户目录优先、内置 data/ 兜底。
 * 无有效 cards 时 isEmpty()，悬浮层自动隐藏相关 UI。
 */
export class MetaStatsDb {
  private cards: Record<string, MetaCardStats> = {};
  /** 归一化 id → 条目，支持 CORE_ 双向匹配 */
  private byNorm = new Map<string, MetaCardStats>();

  /** 按优先级加载：先用户目录后内置；文件不存在/损坏则跳过继续尝试 */
  loadFromFiles(paths: string[]): void {
    this.cards = {};
    this.byNorm.clear();
    for (const f of paths) {
      try {
        if (!fs.existsSync(f)) continue;
        const raw = JSON.parse(fs.readFileSync(f, 'utf8')) as MetaStatsFile;
        if (!raw || typeof raw.cards !== 'object' || raw.cards === null || Array.isArray(raw.cards)) {
          continue;
        }
        const next: Record<string, MetaCardStats> = {};
        const index = new Map<string, MetaCardStats>();
        for (const [id, st] of Object.entries(raw.cards)) {
          if (!id || !st || typeof st !== 'object') continue;
          const entry: MetaCardStats = {};
          if (typeof st.wr === 'number' && Number.isFinite(st.wr)) entry.wr = st.wr;
          if (typeof st.mullKeep === 'number' && Number.isFinite(st.mullKeep)) entry.mullKeep = st.mullKeep;
          if (typeof st.mullWr === 'number' && Number.isFinite(st.mullWr)) entry.mullWr = st.mullWr;
          if (entry.wr === undefined && entry.mullKeep === undefined && entry.mullWr === undefined) {
            continue;
          }
          next[id] = entry;
          index.set(normalizeCardId(id), entry);
        }
        this.cards = next;
        this.byNorm = index;
        return;
      } catch {
        /* 损坏则尝试下一个 */
      }
    }
  }

  /** 按 cardId 查询（含 CORE_ 前缀归一化） */
  get(cardId: string): MetaCardStats | undefined {
    if (!cardId) return undefined;
    return this.byNorm.get(normalizeCardId(cardId)) ?? this.cards[cardId];
  }

  /** 无有效条目时为 true（功能应隐藏） */
  isEmpty(): boolean {
    return Object.keys(this.cards).length === 0;
  }

  /** 供 AppState 广播的原始 map（量小，直接拷贝） */
  toMap(): Record<string, MetaCardStats> {
    return { ...this.cards };
  }
}
