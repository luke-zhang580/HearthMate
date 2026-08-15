import { readJsonArraySafe, writeJsonAtomic } from './fsSafe';

export interface SavedDeck {
  id: string;
  name: string;
  code: string;
  klass?: string;
  tags: string[];
  notes: string;
  createdAt: number;
  updatedAt: number;
}

export const MAX_SAVED_DECKS = 1000;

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

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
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
    typeof v.updatedAt === 'number' && Number.isFinite(v.updatedAt)
      ? v.updatedAt
      : createdAt;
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

  constructor(private file: string) {
    // 根不是数组（{} / null / 半截 JSON）时回退空数组并备份坏文件，避免后续 push/filter 崩溃
    this.decks = readJsonArraySafe<unknown>(file)
      .map(sanitizeSavedDeck)
      .filter((deck): deck is SavedDeck => !!deck);
  }

  list(): SavedDeck[] {
    return this.decks;
  }

  save(partial: {
    name: string;
    code: string;
    klass?: string;
    tags?: string[];
    notes?: string;
  }): SavedDeck {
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
    const next = this.decks.filter((d) => d.id !== id);
    if (next.length === this.decks.length) return false;
    this.persist(next);
    this.decks = next;
    return true;
  }

  private persist(decks: readonly SavedDeck[]): void {
    writeJsonAtomic(this.file, decks, 1);
  }
}
