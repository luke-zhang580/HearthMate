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

const MAX_ARCHETYPES = 1000;
const MAX_CORE_CARDS = 100;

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
    !a.coreCards.every((id) => typeof id === 'string' && id.length > 0 && id.length <= 128) ||
    !Number.isInteger(a.minMatches) ||
    (a.minMatches as number) < 1 ||
    (a.minMatches as number) > a.coreCards.length
  ) {
    return false;
  }
  return true;
}

/** 去掉 CORE_ 前缀，便于核心系列与经典 id 对齐比较 */
export function normalizeCardId(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '');
}

/**
 * 对手原型库：从本地 JSON 加载，按已打牌与职业匹配最可能的套路。
 * 原型定义需随天梯环境手工维护。
 */
export class ArchetypeDb {
  private list: Archetype[] = [];

  /** 按优先级加载：先用户目录后内置；文件不存在/损坏则跳过继续尝试 */
  loadFromFiles(paths: string[]): void {
    this.list = [];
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
        this.list = valid;
        return;
      } catch {
        /* 损坏则尝试下一个 */
      }
    }
  }

  /** 测试注入：不经文件直接设置原型列表 */
  loadFromArray(archetypes: Archetype[]): void {
    this.list = archetypes.slice(0, MAX_ARCHETYPES).filter(isValidArchetype);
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
