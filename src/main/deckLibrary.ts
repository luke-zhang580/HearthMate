import * as path from 'node:path';
import { randomBytes } from 'node:crypto';
import { cleanupStaleTempFiles, readJsonArraySafe, writeJsonAtomic } from './fsSafe';
import type { SavedDeck, StoreIssue } from './types';

export type { SavedDeck };

export const MAX_SAVED_DECKS = 1000;
/** 读盘 I/O 失败后拒写的可判别前缀；IPC 原样回传，禁止再用空库覆盖 decks.json。 */
export const DECK_LIBRARY_LOAD_FAILED = 'deck-library-load-failed';

/** 空名用时间戳兜底；已有名只 trim */
export function deckLibDisplayName(name: string | undefined, fallback: string): string {
  return name?.trim() || fallback;
}

export function deckHeroClassFromDbf(
  heroDbf: number | undefined,
  lookup: (dbf: number) => { cardClass?: string } | undefined,
): string | undefined {
  return heroDbf != null ? lookup(heroDbf)?.cardClass : undefined;
}

/** 时间前缀便于排查 + 48 位随机（D-34：Math.random 6 位不够抗碰撞） */
function newId(): string {
  return `${Date.now().toString(36)}${randomBytes(6).toString('hex')}`;
}

function sanitizeSavedDeck(raw: unknown): SavedDeck | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const v = raw as Record<string, unknown>;
  if (
    typeof v.id !== 'string' ||
    !v.id ||
    typeof v.code !== 'string' ||
    !v.code ||
    typeof v.name !== 'string'
  ) {
    return null;
  }
  const now = Date.now();
  const createdAt =
    typeof v.createdAt === 'number' && Number.isFinite(v.createdAt) ? v.createdAt : now;
  const updatedAt =
    typeof v.updatedAt === 'number' && Number.isFinite(v.updatedAt) ? v.updatedAt : createdAt;
  return {
    id: v.id.slice(0, 128),
    name: v.name.slice(0, 500),
    code: v.code.slice(0, 20_000),
    ...(typeof v.klass === 'string' ? { klass: v.klass.slice(0, 100) } : {}),
    tags: Array.isArray(v.tags)
      ? v.tags
          .filter((tag): tag is string => typeof tag === 'string')
          .slice(0, 100)
          .map((tag) => tag.slice(0, 100))
      : [],
    notes: typeof v.notes === 'string' ? v.notes.slice(0, 100_000) : '',
    createdAt,
    updatedAt,
  };
}

export class DeckLibrary {
  private decks: SavedDeck[] = [];
  /**
   * 瞬时读失败后内存是空库；再 persist 会覆盖用户真实 decks.json，因此后续一律拒写。
   * 内容损坏但未能备份（或元素级损坏未能备份+重写）同样拒写（D-02 / D-09）。
   */
  private loadFailed = false;
  private issueList: StoreIssue[] = [];

  constructor(private file: string) {
    cleanupStaleTempFiles(path.dirname(file), { baseName: path.basename(file) });
    // 根不是数组（{} / null / 半截 JSON）时回退空数组并备份坏文件；
    // 元素级损坏先复制备份、再用清洗结果重写原文件，并向状态页透出。
    this.decks = readJsonArraySafe<SavedDeck>(
      file,
      [],
      (error) => {
        this.loadFailed = true;
        this.noteIssue({
          kind: 'read-error',
          detail: error instanceof Error ? error.message : String(error),
        });
      },
      {
        element: sanitizeSavedDeck,
        rewrite: true,
        indent: 1,
        onCorrupt: (info) => {
          if (!info.backup || (info.kind === 'elements' && !info.rewritten)) this.loadFailed = true;
          this.noteIssue({
            kind: 'corrupt',
            ...(info.backup ? { backup: path.basename(info.backup) } : {}),
            ...(info.dropped !== undefined ? { dropped: info.dropped } : {}),
            ...(info.total !== undefined ? { total: info.total } : {}),
          });
        },
      },
    );
  }

  private noteIssue(issue: Omit<StoreIssue, 'store' | 'ts'>): void {
    this.issueList = this.issueList.filter((item) => item.kind !== issue.kind);
    this.issueList.push({ store: 'decks', ts: Date.now(), ...issue });
  }

  /** 本次启动以来的存档问题；供状态页透出 */
  issues(): StoreIssue[] {
    return this.issueList.map((item) => ({ ...item }));
  }

  private assertWritable(): void {
    if (this.loadFailed) throw new Error(DECK_LIBRARY_LOAD_FAILED);
  }

  /** 返回快照拷贝（D-22）：调用方改动不会污染内部状态 */
  list(): SavedDeck[] {
    return [...this.decks];
  }

  save(partial: {
    name: string;
    code: string;
    klass?: string;
    tags?: string[];
    notes?: string;
  }): SavedDeck {
    this.assertWritable();
    if (this.decks.length >= MAX_SAVED_DECKS) throw new Error('deck limit reached');
    const now = Date.now();
    const deck = sanitizeSavedDeck({
      id: newId(),
      name: partial.name,
      code: partial.code,
      klass: partial.klass,
      tags: partial.tags ?? [],
      notes: partial.notes ?? '',
      createdAt: now,
      updatedAt: now,
    });
    if (!deck) throw new Error('invalid deck');
    const next = [...this.decks, deck];
    this.persist(next);
    this.decks = next;
    return deck;
  }

  update(
    id: string,
    patch: Partial<Pick<SavedDeck, 'name' | 'code' | 'klass' | 'tags' | 'notes'>>,
  ): SavedDeck | null {
    this.assertWritable();
    const idx = this.decks.findIndex((d) => d.id === id);
    if (idx < 0) return null;
    const cur = this.decks[idx];
    const next = sanitizeSavedDeck({
      ...cur,
      ...patch,
      id: cur.id,
      createdAt: cur.createdAt,
      updatedAt: Date.now(),
    });
    if (!next) throw new Error('invalid deck');
    const decks = [...this.decks];
    decks[idx] = next;
    this.persist(decks);
    this.decks = decks;
    return next;
  }

  remove(id: string): boolean {
    this.assertWritable();
    const next = this.decks.filter((d) => d.id !== id);
    if (next.length === this.decks.length) return false;
    this.persist(next);
    this.decks = next;
    return true;
  }

  /**
   * 每次 save / update / remove 全量原子重写（D-22）。刻意保留全量写而不做增量 / 去抖：
   * 「写盘成功再改内存」是本类的核心不变量（失败即抛错、内存不变），增量追加或延迟写都会
   * 让「UI 里已保存」与「磁盘上没有」出现窗口。规模上界受 MAX_SAVED_DECKS(1000) 与
   * sanitizeSavedDeck 的逐字段截断约束（code ≤20K、notes ≤100K 字符），实际卡组库数十条、
   * 序列化几十 KB；真要突破再考虑分片。
   */
  private persist(decks: readonly SavedDeck[]): void {
    this.assertWritable();
    writeJsonAtomic(this.file, decks, 1);
  }
}
