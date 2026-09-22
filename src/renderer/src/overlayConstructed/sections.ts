/**
 * 卡组 / 对手面板里「自己管自己」的两个区块：墓地、场上持续物。
 *
 * 为什么要独立宿主（docs/12 §4.4「重建粒度」）：这两块的数据变得比面板其它部分勤——
 * 每打出一张牌墓地就多一条、每回合持续物进度就动一格。它们原本混在
 * `#deck-body` / `#opp-body` 的整建路径里，于是「墓地多了一张牌」= 整面板
 * `innerHTML = ''` + 30 个卡条连同卡图背景重建一遍。
 *
 * 现在各给一个**常驻**宿主节点：面板整建时只把宿主重新 append 回去（节点对象不变，
 * 子树跟着走），内容由本模块按自己的指纹重建。宿主挂 `.empty-slot`，空的时候
 * CSS 直接折 0 高，不占位。
 */
import { currentState as liveState } from '../shared/context.js';
import { contentFp } from '../shared/schedule.js';
import { gravePanelVisible } from '../../../shared/overlay.js';
import { ui } from './state.js';
import { setOrder } from './ui.js';

type Side = 'mine' | 'opp';
type Kind = 'grave' | 'effects';

/** 四个常驻宿主：{我方,对手} × {墓地,持续物}。建一次，永不替换。 */
const hosts = new Map<string, HTMLElement>();
const lastFps = new Map<string, string>();

function hostOf(kind: Kind, side: Side): HTMLElement {
  const key = `${kind}:${side}`;
  let el = hosts.get(key);
  if (!el) {
    el = document.createElement('div');
    // empty-slot：空宿主由 CSS 折成 0 高（`.panel .empty-slot:empty`），不留空行
    el.className = 'empty-slot sec-host';
    el.dataset.secHost = key;
    hosts.set(key, el);
  }
  return el;
}

/** 面板整建时调用：把常驻宿主按既定 order 放回 body（内容不动） */
export function appendSectionHost(body: HTMLElement, kind: Kind, side: Side, order: number): void {
  const el = hostOf(kind, side);
  setOrder(el, order);
  body.append(el);
}

/**
 * 按自己的指纹重建宿主内容。面板早退（指纹未变）时也要调用——
 * 这正是独立宿主的意义：面板不重建，这一块照样能更新。
 */
export function renderSectionHost(kind: Kind, side: Side): void {
  const s = liveState();
  if (!s) return;
  const key = `${kind}:${side}`;
  const visible =
    kind === 'grave'
      ? gravePanelVisible(s.settings.uiMode, s.settings.showGrave)
      : !!s.settings.showEffects;
  const data =
    kind === 'grave'
      ? side === 'mine'
        ? s.grave?.mine
        : s.grave?.opp
      : side === 'mine'
        ? s.effects?.mine
        : s.effects?.opp;
  const fp = contentFp({
    lang: s.lang,
    visible,
    data: visible ? (data ?? null) : null,
    // 折叠态只对墓地有意义；持续物折叠键在 overlayFold 里
    collapsed:
      kind === 'grave'
        ? side === 'mine'
          ? ui.graveMineCollapsed
          : ui.graveOppCollapsed
        : !!ui.overlayFold[side === 'mine' ? 'fxMine' : 'fxOpp'],
    // 墓地两侧都带机制池徽章（可复活 / 亡语 / 鱼人）：我方读 pools，对手读 oppPools
    pools:
      kind === 'grave' && visible
        ? ((side === 'mine' ? s.grave?.pools : s.grave?.oppPools) ?? null)
        : null,
  });
  if (fp === lastFps.get(key)) return;
  lastFps.set(key, fp);

  const host = hostOf(kind, side);
  host.replaceChildren();
  if (!visible) return;
  const sec = kind === 'grave' ? ui.graveSection(side) : ui.effectsSection(side);
  if (sec) host.append(sec);
}
