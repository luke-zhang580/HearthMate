/**
 * 协同高亮：三档视觉 + 弹层路径的键集合缓存。
 *
 * 从前只有一个 `.synergy`，由弹层 `onDetails` 涂一次：面板一重建（`body.innerHTML = ''`）
 * 就没了，钉住弹层也留不住，而且「被悬停的那张」与「受影响的行」长得一模一样。
 * 三档分开是因为它们回答的是三个问题：
 *   · `.synergy`        这一行受影响（细描边 + 柔底）；
 *   · `.synergy-src`    这一行就是来源 —— 正被悬停 / 钉住的那张（强描边）；
 *   · `.synergy-locked` 整组被钉住了（外发光），与「鼠标还在动」的悬停态区分。
 *
 * 来源按**卡牌键**认而不是按锚点节点认：面板重建后原节点已不在文档里，而同一张牌
 * 可能同时出现在手牌区与主列表——两处都该亮成来源。
 *
 * 键集合只留 Set，不长期持有整份 CardDetailVM（O-21）；面板重建后按 Set 重涂，
 * 不再每帧回 IPC 要详情（与 overlay.ts 内存悬停的 lastMemHoverKeys 同口径）。
 */
import { stripSetPrefix } from '../../../shared/cardId.js';
import { synergyKeySet, synergyLinked } from '../../../shared/overlay.js';

/** 三档 class：清理时一并摘掉，别在调用方各写一份 */
export const SYNERGY_CLASSES = ['synergy', 'synergy-src', 'synergy-locked'] as const;

export interface SynergyPaintOpts {
  /** 来源行自身是否也算「受影响」（内存悬停为真：游戏里悬停的那张也要亮） */
  includeSelf?: boolean;
  /** 弹层已钉住：整组加 `.synergy-locked` */
  locked?: boolean;
}

/** `synergyKeySet` 需要的详情最小面（弹层与内存悬停两条路径共用） */
export interface SynergyDetail {
  related: readonly { cardId: string }[];
  parents: readonly { cardId: string }[];
  dynamic?: { cards?: readonly { cardId: string }[] } | null;
}

/** 摘掉全文档的三档高亮 */
export function clearSynergy(): void {
  document
    .querySelectorAll<HTMLElement>('.synergy, .synergy-src, .synergy-locked')
    .forEach((el) => el.classList.remove(...SYNERGY_CLASSES));
}

/** 按键集合给全文档 `[data-card-id]` 涂三档高亮（键集合由 shared synergyKeySet 计算） */
export function applySynergyKeys(
  hoverCardId: string,
  keys: ReadonlySet<string>,
  opts: SynergyPaintOpts = {},
): void {
  const hoverKey = stripSetPrefix(hoverCardId);
  const locked = !!opts.locked;
  document.querySelectorAll<HTMLElement>('[data-card-id]').forEach((el) => {
    const elCardId = el.dataset.cardId;
    const isSrc = !!elCardId && stripSetPrefix(elCardId) === hoverKey;
    const linked = synergyLinked({
      elCardId,
      elPossibleIds: el.dataset.possibleIds,
      hoverKey,
      keys,
      includeSelf: !!opts.includeSelf,
    });
    el.classList.toggle('synergy', linked);
    el.classList.toggle('synergy-src', isSrc);
    el.classList.toggle('synergy-locked', locked && (linked || isSrc));
  });
}

/** 弹层路径的一次高亮会话：记住键集合与来源卡，面板重建 / 钉住状态变化时据此重涂 */
export interface PopSynergySession {
  /** 详情到达：算键集合、涂一遍并记下（返回键集合，便于调用方复用） */
  note(
    cardId: string,
    det: SynergyDetail,
    possibleIds: string,
    locked?: boolean,
  ): ReadonlySet<string>;
  /** 面板结构重建后重涂；没有会话在跑时返回 false，调用方据此知道「什么都没做」 */
  repaint(locked: boolean): boolean;
  /** 钉住 / 取消钉住：只换 `.synergy-locked`，不重新取详情 */
  setLocked(locked: boolean): void;
  /** 弹层收起：摘掉高亮并丢弃缓存 */
  clear(): void;
  /** 当前是否有高亮会话（缓存有效） */
  active(): boolean;
}

export function createPopSynergy(): PopSynergySession {
  let cardId = '';
  let keys: ReadonlySet<string> | null = null;
  return {
    note(nextId, det, possibleIds, locked = false) {
      cardId = nextId;
      keys = synergyKeySet(nextId, det, possibleIds);
      applySynergyKeys(cardId, keys, { locked });
      return keys;
    },
    repaint(locked) {
      if (!keys || !cardId) return false;
      applySynergyKeys(cardId, keys, { locked });
      return true;
    },
    setLocked(locked) {
      if (!keys || !cardId) return;
      applySynergyKeys(cardId, keys, { locked });
    },
    clear() {
      cardId = '';
      keys = null;
      clearSynergy();
    },
    active() {
      return !!keys;
    },
  };
}
