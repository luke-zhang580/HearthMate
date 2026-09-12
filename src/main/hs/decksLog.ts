/**
 * Decks.log 解析：排队进入对局时游戏会打印当前使用的套牌（含卡组码），
 * 这是"自动检测当前卡组"的数据来源（构筑/竞技场都适用）。
 * 在收藏界面编辑卡组点"完成"时会打印 Finished Editing Deck，用于收藏界面的卡组同步。
 * 登录时的 Deck Contents Received 产出 trigger:'library'（不绑定当前卡组）。
 */

export interface DeckBlock {
  name: string;
  deckId: string;
  code: string;
  trigger: 'queue' | 'edit' | 'library';
  /** 仅 queue：区分竞技场开局码与构筑/决斗排队 */
  queueKind?: 'arena' | 'duels' | 'constructed';
  seq: number;
}

const QUEUE_TRIGGERS = [
  'Finding Game With Deck:',
  'Starting Arena Game With Deck:',
  'Starting Game With Deck:',
  'Starting Duels Game With Deck:',
];

const EDIT_TRIGGERS = ['Finished Editing Deck:'];

const LIBRARY_TRIGGERS = ['Deck Contents Received:'];

const RE_LOG_LINE = /^[DIWE] [\d:.]+\s+(.*)$/;
const RE_DECK_NAME = /^### ?(.*)$/;
const RE_DECK_ID = /^# Deck ID: (\d+)/;
const RE_DECK_CODE = /^([A-Za-z0-9+/=]{16,})\s*$/;

export class DecksLogParser {
  /** 最近一次排队进对局使用的卡组（跨会话保留 seq，供乱斗守卫） */
  lastQueued?: DeckBlock;
  /** 最近一次在收藏界面编辑保存的卡组 */
  lastEdited?: DeckBlock;
  /** 登录收藏列表最近解析到的一套（不参与当前卡组绑定） */
  lastLibrary?: DeckBlock;
  onQueued?: (block: DeckBlock) => void;
  onEdited?: (block: DeckBlock) => void;
  onLibrary?: (block: DeckBlock) => void;

  /**
   * 会话重建后、尚未出现新的排队事件：lastQueued 仍保留（乱斗守卫 / seq），
   * 但不得拿来绑定当前卡组，避免换会话短暂显示上一局卡组。
   */
  private queuedStale = false;

  private seq = 0;
  private mode: 'queue' | 'edit' | 'library' | null = null;
  private queueKind: 'arena' | 'duels' | 'constructed' | null = null;
  private curName = '';
  private curDeckId = '';

  /** 可供自动绑定的排队卡组；会话重置后、新排队前为 undefined */
  get bindableQueued(): DeckBlock | undefined {
    return this.queuedStale ? undefined : this.lastQueued;
  }

  /** 崩溃重连合成局：对局仍是上次排队的卡组，一次性放行 stale lastQueued */
  allowStaleBind(): void {
    this.queuedStale = false;
  }

  handleLine(raw: string): void {
    // BOM 容错（解码出口已统一剥除，这里兜底；行首锚定的子正则否则失配）
    if (raw.charCodeAt(0) === 0xfeff) raw = raw.slice(1);
    const lm = RE_LOG_LINE.exec(raw);
    const t = (lm ? lm[1] : raw).trim();
    if (!t) return;

    const modeOf = (): 'queue' | 'edit' | 'library' | null => {
      if (QUEUE_TRIGGERS.some((s) => t.includes(s))) return 'queue';
      if (EDIT_TRIGGERS.some((s) => t.includes(s))) return 'edit';
      if (LIBRARY_TRIGGERS.some((s) => t.includes(s))) return 'library';
      return null;
    };
    const newMode = modeOf();
    if (newMode) {
      this.mode = newMode;
      this.curName = '';
      this.curDeckId = '';
      this.queueKind =
        newMode === 'queue'
          ? t.includes('Starting Arena Game With Deck:')
            ? 'arena'
            : t.includes('Starting Duels Game With Deck:')
              ? 'duels'
              : 'constructed'
          : null;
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
        ...(this.mode === 'queue' ? { queueKind: this.queueKind ?? 'constructed' } : {}),
      };
      if (this.mode === 'library') {
        this.lastLibrary = block;
        this.onLibrary?.(block);
      } else if (this.mode === 'queue') {
        this.queuedStale = false;
        this.lastQueued = block;
        this.onQueued?.(block);
      } else {
        this.lastEdited = block;
        this.onEdited?.(block);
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
    this.queueKind = null;
    this.curName = '';
    this.curDeckId = '';
    this.lastEdited = undefined;
    this.lastLibrary = undefined;
    this.queuedStale = true;
  }
}
