/**
 * Decks.log 解析：排队进入对局时游戏会打印当前使用的套牌（含卡组码），
 * 这是"自动检测当前卡组"的数据来源（构筑/竞技场都适用）。
 */

export interface DeckBlock {
  name: string;
  deckId: string;
  code: string;
  trigger: 'queue' | 'library';
  seq: number;
}

const QUEUE_TRIGGERS = [
  'Finding Game With Deck:',
  'Starting Arena Game With Deck:',
  'Starting Game With Deck:',
  'Starting Duels Game With Deck:',
];

const LIBRARY_TRIGGERS = ['Deck Contents Received:', 'Finished Editing Deck:'];

const RE_LOG_LINE = /^[DIWE] [\d:.]+\s+(.*)$/;
const RE_DECK_NAME = /^### ?(.*)$/;
const RE_DECK_ID = /^# Deck ID: (\d+)/;
const RE_DECK_CODE = /^([A-Za-z0-9+/=]{16,})\s*$/;

export class DecksLogParser {
  lastQueued?: DeckBlock;
  onQueued?: (block: DeckBlock) => void;

  private seq = 0;
  private mode: 'queue' | 'library' | null = null;
  private curName = '';
  private curDeckId = '';

  handleLine(raw: string): void {
    const lm = RE_LOG_LINE.exec(raw);
    const t = (lm ? lm[1] : raw).trim();
    if (!t) return;

    if (QUEUE_TRIGGERS.some((s) => t.includes(s))) {
      this.mode = 'queue';
      this.curName = '';
      this.curDeckId = '';
      return;
    }
    if (LIBRARY_TRIGGERS.some((s) => t.includes(s))) {
      this.mode = 'library';
      this.curName = '';
      this.curDeckId = '';
      return;
    }
    if (!this.mode) return;

    let m: RegExpExecArray | null;
    if ((m = RE_DECK_NAME.exec(t))) {
      this.curName = m[1].trim();
      return;
    }
    if ((m = RE_DECK_ID.exec(t))) {
      this.curDeckId = m[1];
      return;
    }
    if (t.startsWith('#')) return; // 卡牌列表注释行

    if ((m = RE_DECK_CODE.exec(t))) {
      const block: DeckBlock = {
        name: this.curName,
        deckId: this.curDeckId,
        code: m[1],
        trigger: this.mode,
        seq: ++this.seq,
      };
      if (this.mode === 'queue') {
        this.lastQueued = block;
        this.onQueued?.(block);
      }
      // 同一个列表里可能连续多套卡组，保持 mode，重置块内字段
      this.curName = '';
      this.curDeckId = '';
      return;
    }

    // 其他内容：认为块结束
    this.mode = null;
  }

  reset(): void {
    this.mode = null;
    this.curName = '';
    this.curDeckId = '';
  }
}
