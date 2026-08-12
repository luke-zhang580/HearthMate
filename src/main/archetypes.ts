import * as fs from 'node:fs';

/** 对手原型定义（本地静态数据） */
export interface Archetype {
  id: string;
  klass: string;
  name: { zh: string; en: string };
  coreCards: string[];
  minMatches: number;
}

interface ArchetypesFile {
  version?: number;
  archetypes?: Archetype[];
}

/** 去掉 CORE_ 前缀，便于核心系列与经典 id 对齐比较 */
export function normalizeCardId(cardId: string): string {
  return cardId.replace(/^CORE_/, '');
}

/**
 * 对手原型库：从本地 JSON 加载，按已打牌与职业匹配最可能的套路。
 * 原型定义需随天梯环境手工维护。
 */
export class ArchetypeDb {
  private list: Archetype[] = [];

  /** 按优先级加载：先用户目录后内置；文件不存在/损坏则跳过继续尝试 */
  loadFromFiles(paths: string[]): void {
    for (const f of paths) {
      try {
        if (!fs.existsSync(f)) continue;
        const raw = JSON.parse(fs.readFileSync(f, 'utf8')) as ArchetypesFile;
        if (!Array.isArray(raw.archetypes)) continue;
        this.list = raw.archetypes.filter(
          (a) =>
            a &&
            typeof a.id === 'string' &&
            typeof a.klass === 'string' &&
            a.name &&
            Array.isArray(a.coreCards) &&
            typeof a.minMatches === 'number',
        );
        return;
      } catch {
        /* 损坏则尝试下一个 */
      }
    }
  }

  /** 测试注入：不经文件直接设置原型列表 */
  loadFromArray(archetypes: Archetype[]): void {
    this.list = archetypes.slice();
  }

  /**
   * 在已打牌中匹配原型：同职业、交集 ≥ minMatches，取命中最多者；
   * 并列取 coreCards 更短者。
   */
  match(
    klass: string | undefined,
    playedCardIds: string[],
    lang: 'zh' | 'en',
  ): { name: string; matchedCount: number } | null {
    if (!klass || this.list.length === 0) return null;

    const played = new Set(playedCardIds.map(normalizeCardId));
    let best: { arch: Archetype; matchedCount: number } | null = null;

    for (const arch of this.list) {
      if (arch.klass !== klass) continue;
      let matchedCount = 0;
      for (const id of arch.coreCards) {
        if (played.has(normalizeCardId(id))) matchedCount++;
      }
      if (matchedCount < arch.minMatches) continue;
      if (
        !best ||
        matchedCount > best.matchedCount ||
        (matchedCount === best.matchedCount && arch.coreCards.length < best.arch.coreCards.length)
      ) {
        best = { arch, matchedCount };
      }
    }

    if (!best) return null;
    const name = lang === 'zh' ? best.arch.name.zh : best.arch.name.en;
    return { name, matchedCount: best.matchedCount };
  }
}
