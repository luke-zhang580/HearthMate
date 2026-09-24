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
 * 整块吃鼠标会把游戏点击全吞了。承担 `pointer-events: auto` 的是内层可滚动列表
 * `.secret-cands-list`，它进 `OVERLAY_IGNORE_CLOSEST_SEL` 白名单，于是指针压在
 * 列表（含其中任一行）上时才解除穿透，指针落在标题行或浮窗留白上仍然穿透。
 * 行上挂三件事：左键排除 / 恢复（与专家模式面板内那份同一个 toggleSecret）、右键出大图、
 * 触发条件的 tooltip。tooltip 此前刻意不挂，理由是「锁定穿透时根本触发不了」——
 * 自绘 tip 落地后这条理由不成立了：锁定态按住 Alt 就能由坐标唤出（overlayFrame.updateAltTip）。
 * 卡面上仍然写着能写下的一切，tooltip 只补「会被哪些动作检验」这类放不下的长文案。
 */

import { currentState as liveState } from './shared/context.js';

import { contentFp } from './shared/schedule.js';
import { buildCardRow } from './shared/cardRow.js';
import { OVERLAY_ROW_STYLE } from './overlayConstructed/ui.js';
import {
  buildSecretCandidateRow,
  buildSecretKnownRow,
  secretCandidatesFpSlice,
  type SecretRowDeps,
} from './overlayConstructed/secretRows.js';
import { fmt } from './shared/i18n.js';
import { secretPossibleCount, sortSecretCandidates } from '../../shared/overlay.js';
import type { SecretVM } from '../../shared/contract/index.js';

const SECRET_HOST_ID = 'secret-cands';
/**
 * 浮窗里可滚动的候选列表。外层 `.secret-cands` 继续 `pointer-events: none`
 * （它是贴在战场中央的一块透明区域，整块吃鼠标会把游戏点击全吞了），
 * 由这一层承担 `pointer-events: auto` 与 `overflow-y: auto`：候选超过一屏时
 * 此前被外层的 `overflow: hidden` 直接裁掉，后面几张连滚动条都没有。
 *
 * 它同时替下了白名单里的 `.secret-cands .row`：穿透命中走 `closest()`，
 * 行的祖先在白名单里就够；而矩形上报是**逐个选择器命中节点**各报一个矩形，
 * 换成容器后由 12 张候选的 12 个矩形收敛成 1 个（64 矩形预算）。
 */
const SECRET_LIST_CLASS = 'secret-cands-list';

/**
 * 浮窗需要的外部能力。本模块不碰 window.api，也不自己造键盘可达性，
 * 由 overlay.ts 在启动时注入一次（与 initOverlayHud / initOverlayConstructed 同规矩）。
 */
interface OverlayBoardHost {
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

/** 内容指纹：每次 state 回推都会被调用，内容没变就不重建（卡图背景不必重设） */
const lastFp = { secrets: '' };

/**
 * 行构建与交互单源 overlayConstructed/secretRows（IR-F-21：与专家模式面板里的奥秘助手同一套——
 * 触发 chip / 仅手动 / 条件型 / 行说明）。浮窗这边多一个右键大图：它不在悬停委托容器里。
 * 未注入宿主时只渲染不交互（独立面板窗不渲染本浮窗）。
 */
function secretRowDeps(): SecretRowDeps {
  const h = host;
  const mkRow = (opts: Parameters<SecretRowDeps['mkRow']>[0]): HTMLElement =>
    buildCardRow(OVERLAY_ROW_STYLE, opts);
  if (!h) return { mkRow };
  return {
    mkRow,
    toggleSecret: (cardId) => h.toggleSecret(cardId),
    makeKeyboardClickable: (el) => h.makeKeyboardClickable(el),
    showCardPop: (cardId, anchor) => h.showCardPop(cardId, anchor),
  };
}

/**
 * 浮窗标题行「可能 x/y」：x = 仍可能的候选数、y = 候选总数（算法复用
 * shared 的 secretPossibleCount，与专家模式面板里那枚 `.sep-count.pill.sample` 同一个数）。
 * 排除到只剩一张时，这一行就是答案本身；没有它，用户得自己数删除线。
 */
function buildSecretHead(candidates: readonly SecretVM['candidates'][number][]): HTMLElement {
  const head = document.createElement('div');
  head.className = 'secret-cands-head';
  const { possible, total } = secretPossibleCount(candidates);
  head.textContent = fmt('overlay.secretsPossible', { x: possible, y: total });
  return head;
}

/**
 * 奥秘候选浮窗。已排除的候选**不从列表里移除**，只沉底压暗：
 * 「排除了什么」和「还剩什么」一样有用。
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
    // 触发 / 条件 / 仅手动也进指纹（IR-F-21）：行上画了它们，漏了就冻在旧内容上
    candidates: secretCandidatesFpSlice(candidates),
  });
  if (fp === lastFp.secrets) return;
  lastFp.secrets = fp;

  const deps = secretRowDeps();
  const rows: HTMLElement[] = [];
  // 身份已确认的（我方奥秘被偷等）排在最前：它们是事实，不参与「还剩谁」的猜测
  for (const k of known) rows.push(buildSecretKnownRow(k, deps));
  // 仍可能的在前、已排除沉底压暗（sortSecretCandidates，与专家面板里那份同一个函数）。
  // 「位置是锚点」这条理由只在「排除几张就到头」时成立：浮窗一屏放不下十几张候选，
  // 把已排除的留在中间等于让人在可滚动列表里绕过一堆删除线去找还剩谁。
  for (const c of sortSecretCandidates(candidates)) rows.push(buildSecretCandidateRow(c, deps));

  const list = document.createElement('div');
  list.className = SECRET_LIST_CLASS;
  list.append(...rows);
  // 候选为空（只有已确认的奥秘）时不写「可能 0/0」——那一行没有信息
  const head = candidates.length > 0 ? buildSecretHead(candidates) : null;
  host.replaceChildren(...(head ? [head, list] : [list]));
}
