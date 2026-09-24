/**
 * 留牌助手：评分叠在游戏换牌展示牌上方（全屏舞台），正式进入回合后收起。
 * 普通 / 专家、战棋 / 竞技场均展示（产品决定）；战棋仍受「起手 ≥3 张」门槛约束。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { metaOf, metaNum, metaSampleSuffix, metaSourceOf } from '../overlayMath.js';
import {
  arenaDraftStagePos,
  arenaDraftStageRect,
  mullKeepAdviceTrusted,
  mullKeepTone as mullKeepToneOf,
  mulliganOfferCards,
  mulliganSectionVisible,
  mulliganStatsRects,
  overlayStageScale,
  type OverlayScreenRect,
} from '../../../shared/overlay.js';
import { ui, lastFp } from './state.js';
import { setTip } from '../ui/tip.js';
import { isPointerHeld, resolvePendingPos } from '../overlayFrame.js';
import { shape } from './ui.js';
import { compactCount } from '../../../shared/format.js';

function hideMulliganStage(): void {
  const stage = ui.mulliganStage;
  if (!stage) return;
  stage.classList.add('hidden');
  stage.setAttribute('aria-hidden', 'true');
}

/** 上次写进舞台的几何键；未变则整帧不碰 style，拖拽中的舞台不会被状态推送拽回原位 */
let lastStageGeom = '';

function layoutMulliganStage(stage: HTMLElement): void {
  // 拖动中的舞台归指针管：几何键也不更新，松手后按回显补写（UI-04）
  if (isPointerHeld(stage)) return;
  // 松手后到回显之前用提交值（UI-04 / D-7），否则舞台先闪回旧位置再跳到新位置
  const saved = resolvePendingPos(stage, liveState()?.settings.overlayPosMulligan);
  const rect = arenaDraftStageRect(innerWidth, innerHeight);
  const { x, y } = arenaDraftStagePos(saved, rect, innerWidth, innerHeight);
  const geom = `${rect.width}x${rect.height}@${x},${y}`;
  if (geom === lastStageGeom) return;
  lastStageGeom = geom;
  stage.style.width = `${rect.width}px`;
  stage.style.height = `${rect.height}px`;
  stage.style.left = `${x}px`;
  stage.style.top = `${y}px`;
}

function appendMullStat(
  host: HTMLElement,
  label: string,
  valueText: string,
  valueClass?: string,
): void {
  const cell = document.createElement('div');
  cell.className = 'mulligan-stat';
  const lab = document.createElement('span');
  lab.className = 'label';
  lab.textContent = label;
  const val = document.createElement('span');
  val.className = valueClass ? `value ${valueClass}` : 'value';
  val.textContent = valueText;
  cell.append(lab, val);
  host.append(cell);
}

function mulliganAdvice(cardId: string): {
  keepPct?: string;
  keepWr?: string;
  keepTitle?: string;
  advKey: string;
  advCls: string;
  recommended: boolean;
  lowData: boolean;
  /** 有留牌数据但不可信（样本不足 / 示例 / 聚合）：徽章挂 ○（§4.2 sample 态），与「无数据」分开 */
  lowSample: boolean;
  /** 留牌率样本量；未知时缺省 */
  sampleN?: number;
} {
  const state = liveState()!;
  const meta = metaOf(cardId);
  const keepSource = metaSourceOf(cardId, 'mullKeep');
  let keepPct: string | undefined;
  let keepWr: string | undefined;
  let keepTitle: string | undefined;
  let advKey = 'overlay.mullNoData';
  let advCls = 'mull-adv-none';
  let recommended = false;
  let lowData = true;
  let lowSample = false;
  const sampleN = meta?.mullKeepN || undefined;
  if (meta?.mullKeep != null) {
    const k = meta.mullKeep;
    keepPct = `${metaNum(k)}%`;
    if (meta.mullWr != null) keepWr = `${metaNum(meta.mullWr)}%`;
    keepTitle =
      fmt('meta.keep', {
        mullKeep: metaNum(k),
        mullWr: meta.mullWr != null ? metaNum(meta.mullWr) : '—',
      }) +
      // 这一行同时写留牌率与留牌胜率：两项有一项是从非切片总表补回的，就不能按切片标「后手 · 对阵 X」
      // （此前只看留牌率的切片标记，留牌胜率回落总表时照标，IR-G1c-04）
      metaSampleSuffix(keepSource, {
        sliced: !(
          meta.mullKeepSliced === false ||
          (meta.mullWr != null && meta.mullWrSliced === false)
        ),
      }) +
      (meta.mullKeepN ? ` · ${fmt('meta.sampleN', { n: meta.mullKeepN })}` : '');
    const trusted = mullKeepAdviceTrusted({
      sample: !!state.metaStatsSample,
      cloudAggregate: keepSource === 'cloud' && !!state.cloud?.constructed?.aggregate,
      reliable: meta.mullKeepReliable,
      n: meta.mullKeepN,
      sliced: meta.mullKeepSliced,
    });
    if (!trusted) {
      advKey = state.metaStatsSample
        ? 'overlay.mullSample'
        : meta.mullKeepSliced === false
          ? 'overlay.mullAggregate'
          : meta.mullKeepReliable !== true || !meta.mullKeepN
            ? 'overlay.mullLowSample'
            : 'overlay.mullAggregate';
      advCls = 'mull-adv-none';
      lowSample = true;
    } else {
      lowData = false;
      const tone = mullKeepToneOf(k);
      if (tone === 'high') {
        advKey = 'overlay.mullAdvKeep';
        advCls = 'mull-adv-keep';
        recommended = true;
      } else if (tone === 'low') {
        advKey = 'overlay.mullAdvSwap';
        advCls = 'mull-adv-swap';
      } else {
        advKey = 'overlay.mullAdvMid';
        advCls = 'mull-adv-mid';
      }
    }
  }
  return { keepPct, keepWr, keepTitle, advKey, advCls, recommended, lowData, lowSample, sampleN };
}

function keepValueClass(advCls: string): string | undefined {
  if (advCls === 'mull-adv-keep') return 'impact-pos';
  if (advCls === 'mull-adv-swap') return 'impact-neg';
  if (advCls === 'mull-adv-none') return 'is-empty';
  return undefined;
}

function renderMulliganOnCards(
  cards: { cardId: string; name: string; cost: number; pos?: number }[],
  fontScale: number,
): boolean {
  const stage = ui.mulliganStage;
  const options = document.getElementById('mulligan-options');
  if (!stage || !options) return false;
  stage.classList.remove('hidden');
  stage.setAttribute('aria-hidden', 'false');
  stage.style.setProperty('--mulligan-font-scale', String(fontScale));
  layoutMulliganStage(stage);
  options.dataset.count = String(cards.length);
  options.innerHTML = '';
  const advices = cards.map((c) => mulliganAdvice(c.cardId));
  // 样本量写进格子（D1-13）：评分格虽已可悬停（D1-02），锁定态要按住 Alt 才出 tip，
  // 可见面上先得有最短表达；有一格有就都出头行
  const withHead = advices.some((a) => a.sampleN != null);
  for (const [i, c] of cards.entries()) {
    const advice = advices[i]!;
    const widget = document.createElement('section');
    widget.className = 'mulligan-card-widget';
    // 协同高亮的锚点（#mulligan-options 登记在 shared/overlay.OVERLAY_HOVER_CONTAINERS）：
    // 调度期悬停评分格（舞台上唯一可命中的一块，D1-02），记牌器里受影响的行同样要亮
    widget.dataset.cardId = c.cardId;
    if (advice.recommended) widget.classList.add('mull-offer-best');
    if (advice.lowData) widget.classList.add('mull-offer-low-data');
    setTip(widget, [c.name || c.cardId, advice.keepTitle].filter(Boolean).join(' · '));
    const badge = document.createElement('div');
    badge.className = `mulligan-card-badge ${advice.advCls}`;
    // 低样本不再整块降透明：徽章前挂 ○（sample 形状通道），数值照常显示（§4.2）
    if (advice.lowSample) {
      badge.classList.add('mull-adv-sample');
      badge.append(shape('sample', 'pre'));
    }
    badge.append(document.createTextNode(t(advice.advKey)));
    widget.append(badge);
    const stats = document.createElement('div');
    stats.className = 'mulligan-card-stats';
    if (withHead) {
      const head = document.createElement('div');
      head.className = 'mulligan-card-head';
      if (advice.sampleN != null) {
        head.textContent = fmt('meta.sampleN', { n: compactCount(advice.sampleN) });
      }
      stats.append(head);
    }
    appendMullStat(
      stats,
      t('overlay.mullKeepLabel'),
      advice.keepPct ?? '—',
      advice.keepPct ? keepValueClass(advice.advCls) : 'is-empty',
    );
    appendMullStat(
      stats,
      t('overlay.mullWrLabel'),
      advice.keepWr ?? '—',
      advice.keepWr ? undefined : 'is-empty',
    );
    widget.append(stats);
    options.append(widget);
  }
  return true;
}

/**
 * 留牌期评分格在屏上的估算矩形（IR2-F-04）；调度舞台不显示时为空。
 *
 * 评分格与游戏换牌卡对位、不能挪；两侧面板贴屏边、宽 280 × 缩放——16:10 / 4:3 与放大后的 1080p 上
 * 最左 / 最右一格压住对手面板与卡组面板的头部（1280×800 压 61px、1024×768 压 169px）。overlay.ts 的
 * layoutPanels 据此把压到的面板上缘挪到评分格下方（只在留牌期，不落盘）。几何按 CSS 同一套 vh 公式估
 * （shared/overlay.mulliganStatsRects），与舞台当前落位（含拖过的位置）一致。
 */
export function mulliganAvoidRects(): OverlayScreenRect[] {
  const state = liveState();
  const stage = ui.mulliganStage;
  if (!state || !stage || ui.soloPanel) return [];
  const offer = mulliganOfferCards(state.deck?.mulliganHand);
  const active = mulliganSectionVisible(
    state.game.inGame,
    state.game.duringMulligan,
    offer.length,
    state.game.turn,
  );
  if (!active) return [];
  const pos = isPointerHeld(stage)
    ? { x: stage.offsetLeft, y: stage.offsetTop }
    : arenaDraftStagePos(
        resolvePendingPos(stage, state.settings.overlayPosMulligan),
        arenaDraftStageRect(innerWidth, innerHeight),
        innerWidth,
        innerHeight,
      );
  return mulliganStatsRects({
    innerH: innerHeight,
    stageX: pos.x,
    stageY: pos.y,
    count: offer.length,
    scale: overlayStageScale(state.settings.overlayFontScale, state.settings.overlayScale),
  });
}

/**
 * 换牌展示期把留牌建议叠在游戏卡上方；进入回合或独立面板窗则隐藏。
 * 返回 active（是否处于换牌展示）与 dirty（本帧是否重建了评分 DOM）。
 */
export function renderMulliganStage(): { active: boolean; dirty: boolean } {
  const state = liveState();
  if (!state) return { active: false, dirty: false };
  if (ui.soloPanel) {
    hideMulliganStage();
    lastFp.mulligan = '';
    return { active: false, dirty: false };
  }
  const offer = mulliganOfferCards(state.deck?.mulliganHand);
  const active = mulliganSectionVisible(
    state.game.inGame,
    state.game.duringMulligan,
    offer.length,
    state.game.turn,
  );
  if (!active) {
    hideMulliganStage();
    lastFp.mulligan = '';
    lastStageGeom = '';
    const options = document.getElementById('mulligan-options');
    if (options?.childElementCount) options.innerHTML = '';
    return { active: false, dirty: false };
  }

  // 格内字号 = 字号倍率 × 悬浮层大小（IR2-F-18）；舞台几何仍按 vh 对位游戏换牌卡
  const fontScale = overlayStageScale(state.settings.overlayFontScale, state.settings.overlayScale);
  const liveStage = ui.mulliganStage;
  if (liveStage && !liveStage.classList.contains('hidden')) {
    layoutMulliganStage(liveStage);
  }
  const fp = contentFp({
    lang: state.lang,
    offer,
    duringMulligan: state.game.duringMulligan === true,
    turn: state.game.turn,
    coinPlay: state.game.coinPlay ?? '',
    sample: !!state.metaStatsSample,
    cloud: !!state.settings.cloudStatsEnabled,
    aggregate: !!state.cloud?.constructed?.aggregate,
    fontScale,
    meta: offer.map((c) => {
      const m = metaOf(c.cardId);
      // 切片标记决定提示里标不标「后手 · 对阵 X」（IR-G1c-04），同样进指纹
      return [
        c.cardId,
        c.pos ?? 0,
        m?.mullKeep ?? null,
        m?.mullWr ?? null,
        m?.mullKeepN ?? 0,
        m?.mullKeepSliced ?? null,
        m?.mullWrSliced ?? null,
      ];
    }),
  });
  if (fp === lastFp.mulligan) return { active: true, dirty: false };
  lastFp.mulligan = fp;

  if (renderMulliganOnCards(offer, fontScale)) return { active: true, dirty: true };
  hideMulliganStage();
  return { active: true, dirty: true };
}
