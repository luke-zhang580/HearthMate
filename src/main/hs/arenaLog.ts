/**
 * Arena.log 解析：轮抽开始、选英雄、选牌、以及已有牌集重放（用于恢复进行中的轮抽）。
 * 行格式通常带 `D HH:MM:SS.xxxxxxx` 前缀，与其他日志 parser 一致。
 */

export type ArenaEvent =
  | { type: 'begin' }
  | { type: 'hero'; heroCardId: string }
  | { type: 'pick'; cardId: string; name: string }
  | { type: 'contains'; cardId: string };

const RE_LOG_LINE = /^[DIWE] [\d:.]+\s+(.*)$/;
/** Client chooses: 名字 (CARD_ID) —— 名字可能含中文/空格 */
const RE_CLIENT_CHOOSE = /^Client chooses:\s*(.+?)\s*\((\S+)\)\s*$/;
const RE_HERO_CARD = /Hero Card\s*=\s*(\S+)/i;
const RE_CONTAINS = /^Draft deck contains card\s+(\S+)\s*$/i;

export class ArenaLogParser {
  onEvent?: (ev: ArenaEvent) => void;

  /** OnChoicesAndContents 之后进入「牌集重放」模式，解析 contains 行 */
  private replaying = false;

  reset(): void {
    this.replaying = false;
  }

  handleLine(raw: string): void {
    const lm = RE_LOG_LINE.exec(raw);
    const t = (lm ? lm[1] : raw).trim();
    if (!t) return;

    if (t.includes('DraftManager.OnBegin')) {
      this.replaying = false;
      this.onEvent?.({ type: 'begin' });
      return;
    }

    if (t.includes('DraftManager.OnChoicesAndContents')) {
      this.replaying = true;
      return;
    }

    if (t.includes('DraftManager.OnHeroChosen') || RE_HERO_CARD.test(t)) {
      const m = RE_HERO_CARD.exec(t);
      if (m?.[1]) {
        this.replaying = false;
        this.onEvent?.({ type: 'hero', heroCardId: m[1] });
      }
      return;
    }

    let m: RegExpExecArray | null;
    if ((m = RE_CLIENT_CHOOSE.exec(t))) {
      const name = m[1].trim();
      const cardId = m[2].trim();
      this.replaying = false;
      if (cardId.startsWith('HERO_')) {
        this.onEvent?.({ type: 'hero', heroCardId: cardId });
      } else {
        this.onEvent?.({ type: 'pick', cardId, name });
      }
      return;
    }

    if (this.replaying && (m = RE_CONTAINS.exec(t))) {
      this.onEvent?.({ type: 'contains', cardId: m[1].trim() });
    }
    // 无法识别的行忽略
  }
}
