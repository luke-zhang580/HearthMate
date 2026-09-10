/**
 * 竞技场选秀：三选一评分叠在游戏候选卡下（全屏）或独立列表面板（solo）。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { arenaOfferWrTone, arenaImpactTone, arenaOfferParentCards } from '../overlayMath.js';
import { arenaOfferScoreLabel } from '../../../shared/overlay.js';
import { ui, lastFp } from './state.js';

function hideArenaDraftUi(): void {
  ui.arenaDraftPanel?.classList.add('hidden');
  const stage = ui.arenaDraftStage;
  if (stage) {
    stage.classList.add('hidden');
    stage.setAttribute('aria-hidden', 'true');
  }
}

function arenaOfferTip(p: NonNullable<AppState['hs']['arenaOffer']>['cards'][number]): string {
  return [
    p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
    p.wr != null ? fmt('cloud.wr', { n: Math.round(p.wr) }) : '',
    p.n != null ? fmt('meta.sampleN', { n: p.n }) : '',
    p.playedWr != null
      ? `${t('arena.refPlayedWr')} ${Math.round(p.playedWr)}%${p.playedN != null ? ` (${p.playedN})` : ''}`
      : '',
    p.pickRateImpact != null
      ? fmt('arena.offerPickRateImpact', { n: p.pickRateImpact.toFixed(1) })
      : '',
    p.projectedDeckScore != null
      ? fmt('arena.offerProjected', { n: p.projectedDeckScore.toFixed(1) })
      : '',
    arenaOfferScoreLabel(p.rankScore)
      ? fmt('arena.offerScore', { n: arenaOfferScoreLabel(p.rankScore)! })
      : '',
    p.deckAdj ? fmt('arena.offerDeckAdj', { n: p.deckAdj }) : '',
    p.synergies?.length
      ? fmt('arena.offerSynergy', {
          n: p.synergies
            .map((s) => {
              const tr = t(`arena.synergy.${s}`);
              return tr === `arena.synergy.${s}` ? s : tr;
            })
            .join(', '),
        })
      : '',
    p.lowData ? t('arena.offerLowData') : '',
  ]
    .filter(Boolean)
    .join(' · ');
}

function appendArenaStat(
  host: HTMLElement,
  label: string,
  valueText: string,
  valueClass?: string,
): void {
  const cell = document.createElement('div');
  cell.className = 'arena-draft-stat';
  const lab = document.createElement('span');
  lab.className = 'label';
  lab.textContent = label;
  const val = document.createElement('span');
  val.className = valueClass ? `value ${valueClass}` : 'value';
  val.textContent = valueText;
  cell.append(lab, val);
  host.append(cell);
}

/** Firestone 风格：三张父卡评分叠在游戏候选卡下方 */
function renderArenaDraftUnderCards(
  offer: NonNullable<AppState['hs']['arenaOffer']>,
  fontScale: number,
): boolean {
  const stage = ui.arenaDraftStage;
  const options = document.getElementById('arena-draft-options');
  if (!stage || !options) return false;
  const parents = arenaOfferParentCards(offer.cards);
  if (parents.length !== 3) {
    stage.classList.add('hidden');
    stage.setAttribute('aria-hidden', 'true');
    options.innerHTML = '';
    return false;
  }
  ui.arenaDraftPanel?.classList.add('hidden');
  stage.classList.remove('hidden');
  stage.setAttribute('aria-hidden', 'false');
  stage.style.setProperty('--arena-draft-font-scale', String(fontScale));
  options.innerHTML = '';
  for (const p of parents) {
    const widget = document.createElement('section');
    widget.className = 'arena-draft-card-widget';
    if (p.recommended) widget.classList.add('arena-offer-best');
    if (p.lowData) widget.classList.add('arena-offer-low-data');
    widget.title = [p.name || p.cardId, arenaOfferTip(p)].filter(Boolean).join('\n');
    if (p.recommended) {
      const badge = document.createElement('div');
      badge.className = 'arena-draft-card-badge';
      badge.textContent = t('arena.offerRecommended');
      widget.append(badge);
    }
    const stats = document.createElement('div');
    stats.className = 'arena-draft-card-stats';
    if (p.drawnImpact != null && Number.isFinite(p.drawnImpact)) {
      appendArenaStat(
        stats,
        t('arena.offerDrawnImpactLabel'),
        p.drawnImpact.toFixed(2),
        arenaImpactTone(p.drawnImpact),
      );
    } else {
      appendArenaStat(stats, t('arena.offerDrawnImpactLabel'), '—', 'is-empty');
    }
    if (p.deckImpact != null && Number.isFinite(p.deckImpact)) {
      appendArenaStat(
        stats,
        t('arena.offerDeckImpactLabel'),
        p.deckImpact.toFixed(2),
        arenaImpactTone(p.deckImpact),
      );
    } else {
      appendArenaStat(stats, t('arena.offerDeckImpactLabel'), '—', 'is-empty');
    }
    appendArenaStat(
      stats,
      t('arena.offerPickRateLabel'),
      p.pickRate != null && Number.isFinite(p.pickRate) ? `${p.pickRate.toFixed(1)}%` : '—',
      p.pickRate == null ? 'is-empty' : undefined,
    );
    appendArenaStat(
      stats,
      t('arena.offerPickRateHighLabel'),
      p.pickRateHighWins != null && Number.isFinite(p.pickRateHighWins)
        ? `${p.pickRateHighWins.toFixed(1)}%`
        : '—',
      p.pickRateHighWins == null ? 'is-empty' : undefined,
    );
    widget.append(stats);
    options.append(widget);
  }
  return true;
}

/** 独立竞技场窗口：保留列表面板 */
function renderArenaDraftListPanel(
  offer: NonNullable<AppState['hs']['arenaOffer']> | undefined,
  fontScale: number,
): void {
  if (!ui.arenaDraftPanel) return;
  ui.arenaDraftStage?.classList.add('hidden');
  ui.arenaDraftStage?.setAttribute('aria-hidden', 'true');
  ui.arenaDraftPanel.classList.remove('hidden');
  ui.arenaDraftPanel.style.fontSize = `${Math.round(13 * fontScale)}px`;
  ui.$('#arena-draft-title').textContent = t('overlay.arenaDraft');
  const sub = ui.$('#arena-draft-sub');
  const modeLabel =
    offer?.statsMode === 'normal'
      ? t('arena.mode.normal')
      : offer?.statsMode === 'underground'
        ? t('arena.mode.underground')
        : '';
  const ctxLabel =
    offer?.statsContext && offer.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: t(`class.${offer.statsContext.toUpperCase()}`) })
      : offer?.cards.length
        ? t('arena.statsGlobal')
        : '';
  sub.textContent = [modeLabel, ctxLabel].filter(Boolean).join(' · ');
  const body = ui.$('#arena-draft-body');
  body.innerHTML = '';
  if (!offer?.cards.length) {
    const empty = document.createElement('p');
    empty.className = 'empty-state';
    empty.textContent = liveState()!.settings.memoryReaderEnabled
      ? t('arena.offerWaiting')
      : t('overlay.arenaDraftNeedMemory');
    body.append(empty);
    return;
  }
  for (const p of offer.cards) {
    const row = ui.mkRow({
      cost: p.cost,
      name: p.name || p.cardId,
      right: p.recommended
        ? t('arena.offerRecommended')
        : arenaOfferScoreLabel(p.rankScore)
          ? fmt('arena.offerScore', { n: arenaOfferScoreLabel(p.rankScore)! })
          : '',
      pct: p.wr != null ? fmt('cloud.wr', { n: Math.round(p.wr) }) : '',
      cardId: p.cardId,
    });
    if (p.wr != null) {
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        pct.classList.add(arenaOfferWrTone(p.wr));
        pct.title = arenaOfferTip(p);
      }
    }
    if (p.recommended) row.classList.add('arena-offer-best');
    if (p.lowData) row.classList.add('arena-offer-low-data');
    if (p.isPackageCard) {
      row.classList.add('arena-offer-package');
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      row.append(mark);
    }
    body.append(row);
  }
}

/**
 * 选秀中显示三选一评分，并隐藏对局面板。
 * 返回 drafting（是否处于选秀）与 dirty（本帧是否重建了评分 DOM：内存读卡悬停高亮据此重涂）。
 */
export function renderArenaDraftPanel(): { drafting: boolean; dirty: boolean } {
  const state = liveState();
  if (!state) return { drafting: false, dirty: false };
  if (ui.soloPanel && ui.soloPanel !== 'arena') {
    hideArenaDraftUi();
    return { drafting: false, dirty: false };
  }
  const offer = state.hs.arenaOffer;
  const draftMode = state.hs.arenaDraftMode;
  const drafting =
    !(draftMode && draftMode !== 'DRAFTING') &&
    (state.hs.scene === 'DRAFT' || !!offer?.cards.length); // arenaDraftActive
  if (!drafting || state.game.inGame) {
    hideArenaDraftUi();
    lastFp.arena = '';
    return { drafting: false, dirty: false };
  }
  ui.deckPanel.classList.add('hidden');
  ui.oppPanel.classList.add('hidden');
  if (ui.bgPanel) ui.bgPanel.classList.add('hidden');
  if (ui.handMarksStrip) ui.handMarksStrip.classList.add('hidden');

  const fontScale = state.settings.overlayFontScale ?? 1;
  const underCards = !ui.soloPanel;
  const fp = contentFp({
    lang: state.lang,
    offer,
    mem: !!state.settings.memoryReaderEnabled,
    cloud: !!state.settings.cloudStatsEnabled,
    underCards,
    fontScale,
  });
  if (fp === lastFp.arena) return { drafting: true, dirty: false };
  lastFp.arena = fp;

  if (underCards) {
    if (offer && renderArenaDraftUnderCards(offer, fontScale))
      return { drafting: true, dirty: true };
    // 全屏：尚未读到三张父卡时不挡画面（侧车等待中）
    hideArenaDraftUi();
    return { drafting: true, dirty: true };
  }
  renderArenaDraftListPanel(offer, fontScale);
  return { drafting: true, dirty: true };
}
