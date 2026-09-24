/**
 * 对手手牌标记层：贴在游戏对手手牌扇形上，每张牌头上一枚胶囊。
 *
 * 2026-09-22 用户裁决推翻 34e2bb7 的整块移除。那次移除列了三条理由，逐条回应：
 *
 * ① 「按屏幕宽绝对定位」——现在悬浮层窗口就是炉石**客户区**
 *    （hm-app `policy::overlay_target_bounds` 跟窗贴客户区，跟不上才回落显示器），
 *    落位一律 vh（客户区高度的 1%），舞台为 `min(W,H) × 0.1H` 居中方形条，
 *    标记 `left: calc(50% + leftVh vh); top: topVh vh`——与分辨率、窗口化与否无关。
 * ② 「30px 圆球只装得下一个数字」——标记改成胶囊：入手回合（两位数可容）+ 来源图标
 *    + 身份已知时的费用宝石与卡名缩写 + 增益计数。圆球那点面积确实什么也说不了。
 * ③ 「多养一个可拖宿主与两个设置键」——接受：本机无真机，缺省几何只能取中性值，
 *    拖柄是校准的唯一手段；两个键分别管显隐与校准结果。
 *
 * 三条硬约束：
 *   · 宿主**不挂 `.panel`**：Tauri 侧按矩形做命中测试（`OVERLAY_RECT_SEL`），
 *     `.panel` 会把整条横跨客户区的透明带报成点击黑洞，游戏里点不到对手手牌与英雄；
 *   · 舞台 `pointer-events: none`，只有 `.ohm-chip` 与 `.ohm-handle` 是 auto，
 *     且只有这两者进穿透白名单（「可能的牌」不逐格上报矩形——上限 64，别挥霍）；
 *   · 缩放只作用到胶囊自身（CSS `--ohm-scale`），舞台恒 1:1（P2-23：整条 transform
 *     会把弧心从 `defaultX + w/2` 推到 `defaultX + scale·w/2`，与游戏扇形脱开）。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import {
  arenaDraftStagePos,
  gameRound,
  handArcOffsetVh,
  handMarkersStageRect,
  oppHandMarkerDensity,
  oppHandAged,
  oppHandKnown,
  oppHandMarkerName,
  oppHandMarkersFpSlice,
  oppHandMarkerTurn,
  oppHandMarkersShouldShow,
  oppHandSource,
  OPP_HAND_PREPARED_ICON,
  OPP_HAND_SOURCE_I18N,
} from '../../../shared/overlay.js';
import { isBattlegroundsType } from '../../../shared/matches.js';
import { MARKER_I18N } from '../../../shared/cardMarkers.js';
import type { OppHandCardVM } from '../../../shared/contract/index.js';
import { ui, lastFp } from './state.js';
import { setTip, setTipKv } from '../ui/tip.js';
import { isPointerHeld, resolvePendingPos } from '../overlayFrame.js';
import { icon } from './ui.js';
import { poolKeyLabel } from './opp.js';

const STAGE_ID = 'opp-hand-markers';
const CHIPS_ID = 'opp-hand-markers-chips';
const HANDLE_ID = 'opp-hand-markers-handle';

/** 来源 → 角标图标（优先级取第一条命中；与面板行 `buildOppHandSection` 同一套图标） */
function sourceIcon(c: OppHandCardVM): string {
  const source = oppHandSource(c);
  if (source === 'stolen') return 'i-steal';
  if (c.forged) return 'i-forge';
  if (c.gift) return 'i-gift';
  if (source === 'created') return 'i-sparkle';
  return '';
}

/** 胶囊的 tooltip：锁定穿透时按住 Alt 仍可由坐标唤出（overlayFrame.updateAltTip） */
function chipTipRows(c: OppHandCardVM): [string, string][] {
  const rows: [string, string][] = [
    [t('overlay.oppHandSource'), t(OPP_HAND_SOURCE_I18N[oppHandSource(c)])],
  ];
  const turn = oppHandMarkerTurn(c);
  if (turn.kind === 'turn') {
    rows.push([t('overlay.oppHandEntered'), fmt('overlay.turn', { n: turn.round })]);
  }
  if (c.creatorName ?? c.creatorCardId) {
    rows.push([
      t('legend.mark.created'),
      fmt('overlay.createdBy', { name: c.creatorName ?? c.creatorCardId! }),
    ]);
  }
  if (c.turnsInHand && c.turnsInHand > 0) {
    // NUM_TURNS_IN_HAND 同样是半回合，必须过 gameRound（与右端胶囊同单位）
    rows.push([
      t('overlay.oppHandHeld'),
      fmt('overlay.turn', { n: Math.max(1, gameRound(c.turnsInHand)) }),
    ]);
  }
  if (c.buffs?.length) {
    rows.push([t('legend.mark.buffed'), c.buffs.map((b) => b.name).join(' · ')]);
  }
  // IR-F-16：「已预备」与具名生成池此前只在对手面板行里有，标记层（普通模式看对手手牌的主出口）缺
  if (c.prepared) rows.push([t('legend.mark.prepared'), t('overlay.oppHandPrepared')]);
  if (c.poolKey) rows.push([t('pop.possiblePool'), poolKeyLabel(c.poolKey)]);
  if (c.possibleCards?.length) {
    rows.push(['', fmt('overlay.possibleCount', { n: c.possibleCards.length })]);
  }
  const marker = (c.markers ?? []).map((m) => t(MARKER_I18N[m])).join(' ');
  if (marker) rows.push([t('overlay.oppHand'), marker]);
  return rows;
}

/**
 * 一枚标记胶囊。落位由调用方写（弧形表与 z 轴叠序都跟张数有关，逐张算不出来）。
 * `compact`：手牌拥挤时揭示牌不放卡名（D2-07），卡名仍在悬停提示的标题行里。
 */
function buildMarkerChip(c: OppHandCardVM, compact: boolean): HTMLElement {
  const chip = document.createElement('div');
  chip.className = 'ohm-chip';

  // 入手回合：起手 / turn 未落地归调度期，其余是游戏回合数
  const turn = oppHandMarkerTurn(c);
  const turnEl = document.createElement('span');
  turnEl.className = 'ohm-turn';
  turnEl.textContent =
    turn.kind === 'mulligan'
      ? t('overlay.oppHandMarkMull')
      : fmt('overlay.oppHandMarkTurn', { n: turn.round });
  chip.append(turnEl);

  const src = sourceIcon(c);
  if (src) {
    const badge = document.createElement('span');
    badge.className = 'ohm-src';
    badge.append(icon(src));
    chip.append(badge);
  }
  // 已预备（下回合减费）：与来源角标同款的单色小图标，图标与对手面板行 / 图例同源（IR-F-16）
  if (c.prepared) {
    const prep = document.createElement('span');
    prep.className = 'ohm-src ohm-prep';
    prep.append(icon(OPP_HAND_PREPARED_ICON));
    chip.append(prep);
  }

  // 身份已知：费用宝石 + 卡名缩写。这是标记层唯一「能直接改打法」的一格；
  // 手牌拥挤时只留宝石（D2-07：带卡名的胶囊比相邻手牌间距宽几倍，会把邻居整枚盖住）
  if (oppHandKnown(c)) {
    chip.classList.add('known');
    const gem = document.createElement('span');
    gem.className = 'ohm-gem';
    gem.textContent = String(c.cost ?? 0);
    chip.append(gem);
    if (!compact) {
      const name = document.createElement('span');
      name.className = 'ohm-name';
      name.textContent = oppHandMarkerName(c.name!);
      chip.append(name);
    }
  }

  if (c.buffs?.length) {
    const buff = document.createElement('span');
    buff.className = 'ohm-buff';
    buff.append(icon('i-buff'));
    const n = document.createElement('span');
    n.textContent = String(c.buffs.length);
    buff.append(n);
    chip.append(buff);
  }

  // 久持：只压一档字色，不整枚压暗（它不是「不可用」，是「对手在等条件」）
  if (oppHandAged(c.turnsInHand)) chip.classList.add('aged');

  // 弹层锚点：身份已知用本体，未知生成牌用创建者（两者都没有就不设，弹层不出）
  const popId = c.cardId ?? c.creatorCardId;
  if (popId) chip.dataset.cardId = popId;
  if (!c.cardId && c.creatorCardId) chip.dataset.possiblePool = '1';
  if (c.possibleCards?.length) {
    chip.dataset.possiblePool = '1';
    chip.dataset.possibleIds = c.possibleCards.map((pc) => pc.cardId).join(',');
    chip.dataset.possibleJson = JSON.stringify(c.possibleCards);
  }
  setTipKv(chip, chipTipRows(c), c.name ?? t('overlay.oppHandUnknown'));
  return chip;
}

/** 上次写进舞台的几何键；未变则整帧不碰 style，拖拽中的舞台不会被状态推送拽回原位 */
let lastStageGeom = '';

function layoutStage(stage: HTMLElement): void {
  // 拖动中的舞台归指针管：几何键也不更新，松手后按回显补写（UI-04）
  if (isPointerHeld(stage)) return;
  // 松手后到回显之前用提交值（UI-04 / D-7），否则舞台先闪回旧位置再跳到新位置
  const saved = resolvePendingPos(stage, liveState()?.settings.overlayPosOppHandMarkers);
  const rect = handMarkersStageRect(innerWidth, innerHeight);
  const { x, y } = arenaDraftStagePos(saved, rect, innerWidth, innerHeight);
  const geom = `${rect.width}x${rect.height}@${x},${y}`;
  if (geom === lastStageGeom) return;
  lastStageGeom = geom;
  stage.style.width = `${rect.width}px`;
  stage.style.height = `${rect.height}px`;
  stage.style.left = `${x}px`;
  stage.style.top = `${y}px`;
}

/** 隐藏路径与显示路径共用：DOM 清空就必须同步清指纹，否则重显时是一张空舞台（O-01） */
function hideStage(stage: HTMLElement | null): void {
  if (!stage) return;
  stage.classList.add('hidden');
  stage.setAttribute('aria-hidden', 'true');
  const chips = document.getElementById(CHIPS_ID);
  if (chips?.childElementCount) chips.innerHTML = '';
  lastFp.hand = '';
  lastStageGeom = '';
}

/** 主播模式等早退分支用：只收起，不判显隐条件 */
export function hideOppHandMarkers(): void {
  hideStage(document.getElementById(STAGE_ID));
}

/**
 * 每帧渲染一次。
 * @returns 本帧是否重建了胶囊 DOM（调用方据此决定要不要 reconcile 卡图弹层）
 */
export function renderOppHandMarkers(): boolean {
  const state = liveState();
  const stage = document.getElementById(STAGE_ID);
  if (!stage || !state) return false;
  const s = state.settings;
  const hand = state.opp.hand ?? [];
  const show = oppHandMarkersShouldShow({
    soloPanel: ui.soloPanel,
    overlayEnabled: s.overlayEnabled,
    showOppHandMarkers: s.showOppHandMarkers,
    inGame: state.game.inGame,
    battlegrounds: isBattlegroundsType(state.game.gameType),
    handLen: hand.length,
  });
  if (!show) {
    hideStage(stage);
    return false;
  }

  // 跟窗快照缺省时悬浮层是按显示器铺满的，vh 坐标系与炉石客户区对不上，必须拖一次
  const tracked = !!state.hs.hsWindow;
  const fp = contentFp(
    oppHandMarkersFpSlice({
      lang: state.lang,
      hand,
      inGame: state.game.inGame,
      gameType: state.game.gameType,
      settings: {
        showOppHandMarkers: s.showOppHandMarkers,
        overlayEnabled: s.overlayEnabled,
        overlayScale: s.overlayScale,
      },
      hsWindowTracked: tracked,
    }),
  );

  stage.classList.remove('hidden');
  stage.setAttribute('aria-hidden', 'false');
  layoutStage(stage);
  // 缩放只放大胶囊自身，舞台保持 1:1（P2-23）
  stage.style.setProperty('--ohm-scale', String(s.overlayScale));

  if (fp === lastFp.hand) return false;
  lastFp.hand = fp;

  const chips = document.getElementById(CHIPS_ID) ?? stage;
  chips.innerHTML = '';
  const n = hand.length;
  hand.forEach((c, i) => {
    // 排位按数组下标（已按 ZONE_POSITION 排好）：pos 可能缺省或不连续，直接当索引会错位
    const { compact, lower } = oppHandMarkerDensity(n, i);
    const chip = buildMarkerChip(c, compact);
    // 拥挤态错层（D2-07）：下移量随胶囊字号与 --ohm-scale 走，写在 CSS（.ohm-chip.lower）
    if (lower) chip.classList.add('lower');
    const { leftVh, topVh } = handArcOffsetVh(n, i);
    chip.style.left = `calc(50% + ${leftVh}vh)`;
    chip.style.top = `${topVh}vh`;
    // 中间的牌叠在上层，贴近游戏手牌扇形的遮挡关系。写自定义属性而不是内联 z-index：
    // 内联声明压过任何选择器，`.ohm-chip:hover` 的抬层就再也生效不了（CSS 侧同注）
    chip.style.setProperty('--ohm-z', String(1 + Math.min(i, n - 1 - i)));
    chips.append(chip);
  });

  const handle = document.getElementById(HANDLE_ID);
  if (handle) {
    const label = tracked
      ? tOr('overlay.dragHandle', 'Drag opponent hand markers')
      : t('overlay.oppHandMarkUntracked');
    setTip(handle, label);
    handle.setAttribute('aria-label', label);
  }
  return true;
}
