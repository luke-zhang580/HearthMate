import * as fs from 'node:fs';
import * as path from 'node:path';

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

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
}

export class DeckLibrary {
  private decks: SavedDeck[] = [];

  constructor(private file: string) {
    try {
      if (fs.existsSync(file)) {
        this.decks = JSON.parse(fs.readFileSync(file, 'utf8'));
      }
    } catch {
      this.decks = [];
    }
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
    const now = Date.now();
    const deck: SavedDeck = {
      id: newId(),
      name: partial.name,
      code: partial.code,
      klass: partial.klass,
      tags: partial.tags ?? [],
      notes: partial.notes ?? '',
      createdAt: now,
      updatedAt: now,
    };
    this.decks.push(deck);
    this.persist();
    return deck;
  }

  update(
    id: string,
    patch: Partial<Pick<SavedDeck, 'name' | 'code' | 'klass' | 'tags' | 'notes'>>,
  ): SavedDeck | null {
    const idx = this.decks.findIndex((d) => d.id === id);
    if (idx < 0) return null;
    const cur = this.decks[idx];
    const next: SavedDeck = {
      ...cur,
      ...patch,
      id: cur.id,
      createdAt: cur.createdAt,
      updatedAt: Date.now(),
    };
    this.decks[idx] = next;
    this.persist();
    return next;
  }

  remove(id: string): boolean {
    const before = this.decks.length;
    this.decks = this.decks.filter((d) => d.id !== id);
    if (this.decks.length === before) return false;
    this.persist();
    return true;
  }

  private persist(): void {
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify(this.decks, null, 1));
  }
}
