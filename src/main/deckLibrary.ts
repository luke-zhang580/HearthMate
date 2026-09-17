import * as fs from 'node:fs';
import * as path from 'node:path';
import { randomBytes } from 'node:crypto';
import {
  cleanupStaleTempFiles,
  isNotFoundError,
  readJsonArraySafe,
  writeFileAtomic,
  writeJsonAtomic,
} from './fsSafe';
import type { SavedDeck, StoreIssue } from './types';

export type { SavedDeck };

export const MAX_SAVED_DECKS = 1000;
/** WAL 累计到这么多条操作就把内存压成快照并清空 WAL（D-22） */
export const MAX_DECK_WAL_OPS = 50;

/** decks.json 的 WAL 行（D-22）：put = 新增或整条覆盖；remove = 按 id 删除 */
type DeckWalOp = { op: 'put'; deck: SavedDeck } | { op: 'remove'; id: string };

/** 快照文件 → WAL 文件名（备份白名单 fsSafe.BACKUP_USER_DATA_FILES 同名） */
export function deckLibraryWalPath(file: string): string {
  return `${file}.wal`;
}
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
  private readonly walFile: string;
  private walOps = 0;

  constructor(private file: string) {
    this.walFile = deckLibraryWalPath(file);
    cleanupStaleTempFiles(path.dirname(file), { baseName: path.basename(file) });
    cleanupStaleTempFiles(path.dirname(file), { baseName: path.basename(this.walFile) });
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
    // 快照之后的增量操作（D-22）；读失败时也重放——这些是比快照更新的真实卡组，且此后一律拒写
    this.replayWal();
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
    this.commit({ op: 'put', deck }, [...this.decks, deck]);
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
    this.commit({ op: 'put', deck: next }, decks);
    return next;
  }

  remove(id: string): boolean {
    this.assertWritable();
    const next = this.decks.filter((d) => d.id !== id);
    if (next.length === this.decks.length) return false;
    this.commit({ op: 'remove', id }, next);
    return true;
  }

  /**
   * 增量写盘（D-22）：每次 save / update / remove 只把这一条操作 fsync 追加到 WAL，
   * 「写盘成功再改内存」的不变量不变（追加失败即抛错、内存不动）；WAL 累计到
   * MAX_DECK_WAL_OPS 条再整体压成快照。单次操作的写入量与库规模无关，
   * 上界（1000 副 × notes ≤100K 字符）下的全量重写不再落在每次点击上。
   */
  private commit(op: DeckWalOp, next: SavedDeck[]): void {
    this.assertWritable();
    this.appendWal(op);
    this.decks = next;
    if (this.walOps >= MAX_DECK_WAL_OPS) this.compact();
  }

  private appendWal(op: DeckWalOp): void {
    fs.mkdirSync(path.dirname(this.walFile), { recursive: true });
    const fd = fs.openSync(this.walFile, 'a');
    try {
      // 每条前置换行：上次崩溃留下半行时，本条仍是独立可恢复的 JSON 行
      fs.writeFileSync(fd, `\n${JSON.stringify(op)}\n`, 'utf8');
      fs.fsyncSync(fd);
    } finally {
      fs.closeSync(fd);
    }
    this.walOps++;
  }

  /** 把 WAL 逐条套到快照上；坏行（半行 / 非法 JSON / 校验不过）跳过，末尾坏行会被去掉 */
  private replayWal(): void {
    let text: string;
    try {
      text = fs.readFileSync(this.walFile, 'utf8');
    } catch (error) {
      // ENOENT = 首次使用；其它读失败按快照读失败同口径拒写，禁止用不完整内存压缩覆盖 WAL。
      if (isNotFoundError(error)) return;
      this.loadFailed = true;
      this.noteIssue({
        kind: 'read-error',
        detail: `wal: ${error instanceof Error ? error.message : String(error)}`,
      });
      return;
    }
    const validLines: string[] = [];
    let invalid = false;
    for (const line of text.split(/\r?\n/)) {
      if (!line.trim()) continue;
      let raw: unknown;
      try {
        raw = JSON.parse(line) as unknown;
      } catch {
        invalid = true;
        continue;
      }
      const op = raw as Partial<DeckWalOp> | null;
      if (op?.op === 'put') {
        const deck = sanitizeSavedDeck(op.deck);
        if (!deck) {
          invalid = true;
          continue;
        }
        const idx = this.decks.findIndex((d) => d.id === deck.id);
        if (idx >= 0) this.decks[idx] = deck;
        else this.decks.push(deck);
      } else if (op?.op === 'remove' && typeof op.id === 'string' && op.id) {
        this.decks = this.decks.filter((d) => d.id !== op.id);
      } else {
        invalid = true;
        continue;
      }
      validLines.push(line);
      this.walOps++;
    }
    if (invalid) {
      try {
        writeFileAtomic(this.walFile, validLines.length ? `${validLines.join('\n')}\n` : '');
      } catch {
        // 原 WAL 仍在；本次已按合法行恢复，下次启动再试
      }
    }
  }

  /**
   * 快照压缩：全量原子重写 decks.json，成功后清空 WAL。
   * 读失败时不压缩（内存可能不完整，绝不覆盖磁盘）；压缩失败只记 issue——
   * 操作已在 WAL 里落盘，数据仍完整，下次操作会再试。
   */
  private compact(): void {
    if (this.loadFailed) return;
    try {
      writeJsonAtomic(this.file, this.decks, 1);
      writeFileAtomic(this.walFile, '');
      this.walOps = 0;
    } catch (error) {
      this.noteIssue({
        kind: 'persist-failed',
        detail: error instanceof Error ? error.message : String(error),
      });
    }
  }
}
