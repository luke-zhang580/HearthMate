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
 * 穿透与交互（docs/12 §4.2「奥秘助手左键排除 / 恢复仅专家模式」）：
 * 宿主 `.secret-cands` 仍然 `pointer-events: none`——它是一块贴在战场中央的透明区域，
 * 整块吃鼠标会把游戏点击全吞了。只有候选行本身 `pointer-events: auto`，并进
 * `OVERLAY_IGNORE_CLOSEST_SEL` 白名单，于是指针压在行上时才解除穿透。
 * 行上挂三件事：左键排除 / 恢复（与专家模式面板内那份同一个 toggleSecret）、右键出大图、
 * 触发条件的 tooltip。tooltip 此前刻意不挂，理由是「锁定穿透时根本触发不了」——
 * 自绘 tip 落地后这条理由不成立了：锁定态按住 Alt 就能由坐标唤出（overlayFrame.updateAltTip）。
 * 卡面上仍然写着能写下的一切，tooltip 只补「会被哪些动作检验」这类放不下的长文案。
 */

import { currentState as liveState } from './shared/context.js';

import { contentFp } from './shared/schedule.js';
import { buildCardRow, type CardRowStyle } from './shared/cardRow.js';
import { addMarks } from './overlayConstructed/ui.js';
import { setTip } from './ui/tip.js';
import { fmt, fmtOr, t, tOr } from './shared/i18n.js';
import type { SecretVM } from '../../shared/types.js';

const SECRET_HOST_ID = 'secret-cands';

/**
 * 浮窗需要的外部能力。本模块不碰 window.api，也不自己造键盘可达性，
 * 由 overlay.ts 在启动时注入一次（与 initOverlayHud / initOverlayConstructed 同规矩）。
 */
export interface OverlayBoardHost {
  /** 左键排除 / 恢复候选（IPC；失败时调用方回滚本地乐观切换） */
  toggleSecret(cardId: string): Promise<void>;
  /** 右键出大图（#card-pop） */
  showCardPop(cardId: string, anchor: HTMLElement): void;
  makeKeyboardClickable(el: HTMLElement): void;
}

let host: OverlayBoardHost | null = null;

/** overlay.ts 启动时注入；未注入时浮窗只渲染不交互（独立面板窗不渲染本浮窗） */
export function initOverlayBoard(h: OverlayBoardHost): void {
  host = h;
}

/**
 * 给候选行挂交互。`excludable=false`（身份已确认的行）只给右键大图：
 * 「已经知道是什么」和「猜哪个」不是一回事，让人能把事实点掉只会制造误操作。
 */
function bindSecretRow(row: HTMLElement, cardId: string, excludable: boolean): void {
  const h = host;
  if (!h) return;
  row.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    e.stopPropagation();
    h.showCardPop(cardId, row);
  });
  if (!excludable) return;
  h.makeKeyboardClickable(row);
  row.addEventListener('click', (e) => {
    e.stopPropagation();
    // 乐观更新：点击即本地切换排除态，state 回推后以主进程结果为准重建
    row.classList.toggle('excluded');
    h.toggleSecret(cardId).catch(() => {
      // IPC 失败不会有 state 回推：回滚，避免显示与主进程排除态背离
      row.classList.toggle('excluded');
    });
  });
}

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
/**
 * 候选行的解释（锁定穿透下按住 Alt 可见）：会被哪些我方动作检验、是不是条件型、
 * 以及已排除时是谁排的。文案与专家模式面板里那份 secretSection 逐条同源
 * （同一批 i18n 键，不另起一套说法）。
 */
function secretRowTip(c: SecretVM['candidates'][number]): string {
  const bits: string[] = [];
  if (c.manualOnly) {
    bits.push(t('overlay.secretManualOnly'));
  } else {
    const names = (c.triggers ?? []).map((tr) => tOr(`secretTrig.${tr}`, tr));
    if (names.length) bits.push(fmt('overlay.secretTrigHint', { list: names.join(' / ') }));
    if (c.conditional) bits.push(t('overlay.secretConditional'));
  }
  if (!c.possible) {
    bits.push(c.manual ? t('overlay.secretManualExcluded') : t('overlay.secretAutoExcluded'));
  }
  bits.push(t('overlay.secretHint'));
  return bits.join(' · ');
}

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
  setTip(row, secretRowTip(c));
  bindSecretRow(row, c.cardId, true);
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
    bindSecretRow(row, k.cardId, false);
    rows.push(row);
  }
  // 候选保持 VM 给的顺序（不把已排除的沉底）—— 见函数头：位置是锚点
  for (const c of candidates) rows.push(buildSecretRow(c));
  host.replaceChildren(...rows);
}
