/**
 * 战场部件：奥秘候选浮窗。
 *
 * 为什么从面板里搬出来：这段说的是「战场上某个位置的事」，留在记牌器面板里就得让人
 * 在面板与战场之间来回找、自己把两边对上。搬到对手一侧后，看哪儿说哪儿。
 *
 * 三条硬约束（与 overlayConstructed/ui.ts 同规矩）：
 *   · 节点缺失（旧 HTML / 独立面板窗）一律静默跳过，绝不抛；
 *   · 图标走 `<use href="#i-x">`；
 *   · 落位与尺寸全在 CSS（vh + em），本模块只写内容。
 *
 * 宿主不在 `.panel` 里且 CSS 写死 `pointer-events: none`
 * （overlayFrame.updateIgnoreAt 靠 elementFromPoint 判穿透，可命中就会吞掉游戏点击），
 * 所以这里不挂任何点击 / tooltip —— 信息必须在卡面上直接看得见。
 */

import { currentState as liveState } from './shared/context.js';
import { fmtOr } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import { buildCardRow, type CardRowStyle } from './shared/cardRow.js';
import { addMarks } from './overlayConstructed/ui.js';
import type { SecretVM } from '../../shared/types.js';

const SECRET_HOST_ID = 'secret-cands';

/** 与 overlay.ts 的 ROW_STYLE 同口径（那份未导出）；奥秘候选无品质字段，title 实际不触发 */
const ROW_STYLE: CardRowStyle = {
  rowClass: 'row',
  premiumNameTitle: (name, quality) =>
    fmtOr('overlay.premiumName', '{name} ({quality})', { name, quality }),
};

/** 内容指纹：每次 state 回推都会被调用，内容没变就不重建（卡图背景不必重设） */
const lastFp = { secrets: '' };

/**
 * 候选行：骨架复用 `.row.secret-row`，已排除走 buildCardRow 现成的 `excluded`
 * ——`.row.secret-row.excluded`（压暗 + 灰度 + 删除线）在 overlay.css / tokens.css 里
 * 都没有 `.panel` 限定，浮窗里直接就能用，不必另造一套同义类名。
 */
function buildSecretRow(c: SecretVM['candidates'][number]): HTMLElement {
  const row = buildCardRow(ROW_STYLE, {
    cost: c.cost,
    name: c.name,
    right: '',
    cardId: c.cardId,
    excluded: !c.possible,
  });
  row.classList.add('secret-row');
  // 手动排除与自动排除表现不同（CSS 给 .manual 的名字后缀一个 ↺）：谁排的必须能看出来
  if (c.manual) row.classList.add('manual');
  return row;
}

/**
 * 奥秘候选浮窗。已排除的候选**留在原地**压暗，不从列表里移除：
 * 「排除了什么」和「还剩什么」一样有用，而且位置本身就是用户的记忆锚点，
 * 抽走一行会让整列上移、让人对错行。
 */
export function renderSecretCandidates(sec: SecretVM | null, on: boolean): void {
  const host = document.getElementById(SECRET_HOST_ID);
  if (!host) return;
  const known = sec?.known ?? [];
  const candidates = sec?.candidates ?? [];
  // count 是对手场上仍未破的奥秘数：为 0 说明候选池只是残留，没有东西要猜了
  const show = on && (sec?.count ?? 0) > 0 && (known.length > 0 || candidates.length > 0);
  host.classList.toggle('hidden', !show);
  if (!show) {
    if (host.childElementCount) host.replaceChildren();
    lastFp.secrets = '';
    return;
  }
  const fp = contentFp({
    lang: liveState()?.lang,
    count: sec?.count,
    known: known.map((k) => [k.cardId, k.name, k.cost]),
    candidates: candidates.map((c) => [c.cardId, c.name, c.cost, c.possible, c.manual]),
  });
  if (fp === lastFp.secrets) return;
  lastFp.secrets = fp;

  const rows: HTMLElement[] = [];
  // 身份已确认的（我方奥秘被偷等）排在最前：它们是事实，不参与「还剩谁」的猜测
  for (const k of known) {
    const row = buildCardRow(ROW_STYLE, {
      cost: k.cost,
      name: k.name,
      right: '',
      cardId: k.cardId,
    });
    row.classList.add('secret-row', 'secret-known');
    addMarks(row, ['i-ok-f']);
    rows.push(row);
  }
  // 候选保持 VM 给的顺序（不把已排除的沉底）—— 见函数头：位置是锚点
  for (const c of candidates) rows.push(buildSecretRow(c));
  host.replaceChildren(...rows);
}
