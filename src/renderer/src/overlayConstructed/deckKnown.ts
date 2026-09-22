/**
 * 「牌库里身份已知的牌」分节（我方 `DeckVM.topKnown` / `bottomKnown`，对手 `OppVM.deckKnown`）。
 *
 * 三处渲染同一种行，所以只写一遍：卡组面板的牌库顶 / 底两段说的是「下一抽是什么」，
 * 对手面板那段说的是「他牌库里已经确定有什么」。三份数据 VM 一直在算（L3/L4），
 * 此前没有任何出口——主列表只回答「还剩什么」，答不了位置，对手侧更是只有原型推算。
 *
 * 一行读法：宝石 = 费用，卡名，右端 = 已知来源（揭示 / 斗蛐蛐 / 复制 / 我方洗入 / 挖掘）
 * 或牌库位置；键值表提示两项都给。
 */
import { t, fmt } from '../shared/i18n.js';
import { deckKnownPositionLabel, DECK_KNOWN_SOURCE_I18N } from '../../../shared/overlay.js';
import { ui } from './state.js';
import { setTipKv } from '../ui/tip.js';
import { orderAll } from './ui.js';

type PositionLabel = NonNullable<ReturnType<typeof deckKnownPositionLabel>>;

/** 已知来源文案；表里没有的来源退回原始字面量而不是空串（新来源上线时仍读得出） */
export function deckKnownSourceText(source: string): string {
  const key = DECK_KNOWN_SOURCE_I18N[source];
  return key ? t(key) : source;
}

/** 牌库位置文案：牌库顶 / 牌库底 / 第 N 张 */
export function deckKnownPositionText(pos: PositionLabel): string {
  if (pos.kind === 'top') return t('overlay.deckPosTop');
  if (pos.kind === 'bottom') return t('overlay.deckPosBottom');
  return fmt('overlay.deckPosNth', { n: pos.n });
}

/** 行的键值表提示：来源必给，位置可知时补一行 */
export function deckKnownTipRows(c: DeckKnownCardVM): [string, string][] {
  const rows: [string, string][] = [[t('overlay.deckKnownSource'), deckKnownSourceText(c.source)]];
  const pos = deckKnownPositionLabel(c.position);
  if (pos) rows.push([t('overlay.deckKnownPosition'), deckKnownPositionText(pos)]);
  return rows;
}

/**
 * 右端标签：位置可知时优先给位置（那是这一行最硬的信息），否则给来源。
 * 我方牌库顶 / 底两段的位置由分节标题说了，故由调用方传 `preferSource` 压掉。
 */
export function deckKnownRight(c: DeckKnownCardVM, preferSource: boolean): string {
  const pos = preferSource ? null : deckKnownPositionLabel(c.position);
  return pos ? deckKnownPositionText(pos) : deckKnownSourceText(c.source);
}

export interface DeckKnownSectionOpts {
  /** 分节标题的 i18n 键 */
  titleKey: string;
  /** flex order 档位（DECK_ORDER / OPP_ORDER） */
  order: number;
  /** 行上的定位标记值，写进 `data-deck-known`（用例与将来的原位 patch 按它找行） */
  flag: string;
  /** 右端固定给来源（我方顶 / 底两段：位置已由标题说明） */
  preferSource?: boolean;
}

/**
 * 铺一段已知牌。空数组整段不出（不留空标题占位）。
 *
 * 刻意**不可折叠**：这几段通常只有一到三行，且是本局确定性最高的信息；
 * 给它一把折叠钥匙就要进「跨局重置 + 场景默认展开集」那套（overlay.ts
 * applyDefaultBlockSets），而普通模式的默认集里没有它——折起来就整局展不开了。
 */
export function buildDeckKnownSection(
  body: HTMLElement,
  cards: readonly DeckKnownCardVM[],
  opts: DeckKnownSectionOpts,
): void {
  if (!cards.length) return;
  const block: HTMLElement[] = [];
  const sep = document.createElement('div');
  sep.className = 'sep deck-known-head';
  sep.dataset.deckKnown = opts.flag;
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = t(opts.titleKey);
  sep.append(label);
  const cnt = document.createElement('span');
  cnt.className = 'sep-count';
  cnt.textContent = `×${cards.length}`;
  sep.append(cnt);
  block.push(sep);
  body.append(sep);
  for (const c of cards) {
    const row = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right: deckKnownRight(c, !!opts.preferSource),
      cardId: c.cardId,
    });
    row.dataset.deckKnown = opts.flag;
    setTipKv(row, deckKnownTipRows(c));
    block.push(row);
    body.append(row);
  }
  orderAll(block, opts.order);
}
