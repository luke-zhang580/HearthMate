/**
 * Arena.log 解析：轮抽开始、重抽（地下竞技场）、选英雄、选牌、
 * 以及已有牌集重放（OnChoicesAndContents，用于恢复进行中的轮抽）。
 * 行格式带 `D HH:MM:SS.xxxxxxx` 前缀，与其他日志 parser 一致。
 *
 * 真实日志要点（据实机 Arena.log 校准）：
 * - `DraftManager.OnChoicesAndContents - Draft Deck ID: N, Hero Card = HERO_06`
 *   —— 英雄挂在同一行，随后是若干 `Draft deck contains card XXX` 行（完整牌集快照）
 * - `DraftManager.OnRedraftBegin - ...`（地下竞技场败后重抽，随后的快照应整体替换牌集）
 * - `Client chooses: 名字 (CARD_ID)` 会被回显重复打印（相邻重复需去重）；
 *   英雄技能的 id 以 `bp` 结尾（如 HERO_06bp），既不是英雄也不是卡组牌
 * - `SetDraftMode - IN_REWARDS / NO_ACTIVE_DRAFT` 表示本轮结束
 */

export type ArenaEvent =
  | { type: 'begin'; runKey?: string }
  | { type: 'redraftBegin' }
  | { type: 'hero'; heroCardId: string; snapshot?: boolean }
  | { type: 'pick'; cardId: string; name: string }
  | { type: 'containsBegin'; runKey?: string; relatedRunKey?: string }
  | { type: 'contains'; cardId: string }
  | { type: 'mode'; mode: string };

/** OnChoicesAndContents 没有结束行；静默窗内其它事件要先提交快照 */
export const ARENA_CONTAINS_SETTLE_MS = 1500;

export function arenaShouldFlushContainsOnEvent(
  ev: Pick<ArenaEvent, 'type'> & { snapshot?: boolean },
  timerActive: boolean,
): boolean {
  if (!timerActive) return false;
  if (ev.type === 'contains' || ev.type === 'containsBegin' || ev.type === 'mode') return false;
  if (ev.type === 'hero' && ev.snapshot) return false;
  return true;
}

/** SetDraftMode IN_REWARDS / NO_ACTIVE_DRAFT 表示本轮结束 */
export function arenaDraftModeEndsRun(mode: string): boolean {
  return mode === 'IN_REWARDS' || mode === 'NO_ACTIVE_DRAFT';
}

export function arenaEventIs<T extends ArenaEvent['type']>(
  ev: ArenaEvent,
  type: T,
): ev is Extract<ArenaEvent, { type: T }> {
  return ev.type === type;
}

const RE_LOG_LINE = /^[DIWE] [\d:.]+\s+(.*)$/;
/** Client chooses: 名字 (CARD_ID) —— 名字可能含中文/空格 */
const RE_CLIENT_CHOOSE = /^Client chooses:\s*(.+?)\s*\((\S+)\)\s*$/;
const RE_HERO_CARD = /Hero Card\s*=\s*(\S+)/i;
const RE_CONTAINS = /^Draft deck contains card\s+(\S+)\s*$/i;
/** contains 行可能带 `DraftManager.OnChoicesAndContents - ` 前缀（真实日志形态） */
const RE_CONTAINS_ANY = /Draft deck contains card\s+(\S+)\s*$/i;
const RE_DRAFT_MODE = /^SetDraftMode\s*-\s*(\S+)/;
/** OnBegin / OnChoicesAndContents 中稳定的服务端 draft deck id */
const RE_DRAFT_DECK_ID = /(?:Draft Deck ID|draft deck with ID)\s*[:=]?\s*([A-Za-z0-9_-]+)/i;

function draftRunKey(line: string): string | undefined {
  const id = RE_DRAFT_DECK_ID.exec(line)?.[1];
  return id ? `draft:${id}` : undefined;
}

/** 英雄技能 id（HERO_06bp / HERO_03bp2 之类）：不是英雄也不是卡组牌 */
function isHeroPowerId(cardId: string): boolean {
  return /^HERO_.*bp\d*$/i.test(cardId);
}

export class ArenaLogParser {
  onEvent?: (ev: ArenaEvent) => void;

  /** OnChoicesAndContents 之后进入「牌集重放」模式，解析 contains 行 */
  private replaying = false;
  /** OnBegin 后首个快照头可证明两个服务端 ID 属于同一轮；消费一次后清空。 */
  private pendingBeginRunKey?: string;
  /** 上一条 Client chooses 原始内容（日志会相邻回显重复，需去重） */
  private lastChoose = '';

  reset(): void {
    this.replaying = false;
    this.pendingBeginRunKey = undefined;
    this.lastChoose = '';
  }

  handleLine(raw: string): void {
    const lm = RE_LOG_LINE.exec(raw);
    const t = (lm ? lm[1] : raw).trim();
    if (!t) return;

    let m: RegExpExecArray | null;

    if ((m = RE_CLIENT_CHOOSE.exec(t))) {
      // 相邻回显只吞一次：真实日志会把同一选择连打两行，但连续两轮选同一张
      // 普通卡时，两条 pick 之间不一定夹杂其他行。吞掉回显后清空 lastChoose，
      // 第三条同名同 id 视为新一轮选择。
      const key = `${m[1]}|${m[2]}`;
      if (key === this.lastChoose) {
        this.lastChoose = '';
        return;
      }
      this.lastChoose = key;

      const name = m[1].trim();
      const cardId = m[2].trim();
      this.replaying = false;
      if (isHeroPowerId(cardId)) return; // 英雄技能选择，忽略
      if (cardId.startsWith('HERO_')) {
        this.onEvent?.({ type: 'hero', heroCardId: cardId });
      } else {
        this.onEvent?.({ type: 'pick', cardId, name });
      }
      return;
    }
    // 任何非 chooses 行都会打断回显序列
    this.lastChoose = '';

    if (t.includes('DraftManager.OnRedraftBegin')) {
      this.replaying = false;
      this.onEvent?.({ type: 'redraftBegin' });
      return;
    }

    if (t.includes('DraftManager.OnBegin')) {
      this.replaying = false;
      const runKey = draftRunKey(t);
      this.pendingBeginRunKey = runKey;
      this.onEvent?.({ type: 'begin', ...(runKey ? { runKey } : {}) });
      return;
    }

    if (t.includes('DraftManager.OnChoicesAndContents')) {
      // 快照的每一行都带同一前缀：可能是「Deck ID + Hero」头行，也可能是 contains 行
      const cm = RE_CONTAINS_ANY.exec(t);
      if (cm) {
        if (!this.replaying) {
          this.onEvent?.({ type: 'containsBegin' });
          this.replaying = true;
        }
        this.onEvent?.({ type: 'contains', cardId: cm[1].trim() });
        return;
      }
      // 头行必须先按稳定 key 选中轮次，再写英雄，避免延迟快照串改当前轮。
      const runKey = draftRunKey(t);
      const relatedRunKey =
        runKey && this.pendingBeginRunKey && runKey !== this.pendingBeginRunKey
          ? this.pendingBeginRunKey
          : undefined;
      this.onEvent?.({
        type: 'containsBegin',
        ...(runKey ? { runKey } : {}),
        ...(relatedRunKey ? { relatedRunKey } : {}),
      });
      this.pendingBeginRunKey = undefined;
      const hm = RE_HERO_CARD.exec(t);
      if (hm?.[1] && !isHeroPowerId(hm[1])) {
        this.onEvent?.({ type: 'hero', heroCardId: hm[1], snapshot: true });
      }
      this.replaying = true;
      return;
    }

    if (t.includes('DraftManager.OnHeroChosen') || (!this.replaying && RE_HERO_CARD.test(t))) {
      const hm = RE_HERO_CARD.exec(t);
      if (hm?.[1] && !isHeroPowerId(hm[1])) {
        this.onEvent?.({ type: 'hero', heroCardId: hm[1] });
      }
      return;
    }

    if ((m = RE_DRAFT_MODE.exec(t))) {
      this.replaying = false;
      if (arenaDraftModeEndsRun(m[1])) {
        this.pendingBeginRunKey = undefined;
      }
      this.onEvent?.({ type: 'mode', mode: m[1] });
      return;
    }

    if (this.replaying && (m = RE_CONTAINS.exec(t))) {
      this.onEvent?.({ type: 'contains', cardId: m[1].trim() });
    }
    // 无法识别的行忽略
  }
}
