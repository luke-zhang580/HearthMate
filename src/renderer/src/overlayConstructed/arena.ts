/**
 * 竞技场选秀：三选一评分叠在游戏候选卡下（全屏）或独立列表面板（solo）。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { arenaOfferWrTone, arenaImpactTone, arenaOfferParentCards } from '../overlayMath.js';
import {
  arenaDraftStagePos,
  arenaDraftStageRect,
  arenaOfferScoreLabel,
  arenaSynergyI18nKey,
  overlayStageScale,
} from '../../../shared/overlay.js';
import { ui, lastFp } from './state.js';
import { setTip } from '../ui/tip.js';
import { isPointerHeld, resolvePendingPos } from '../overlayFrame.js';
import { addMarks, icon, shape } from './ui.js';
import { compactCount } from '../../../shared/format.js';
import { arenaDraftModeAllowsOffer } from '../../../shared/arena.js';

/**
 * 选秀期没有可用候选时舞台上的一句原因（F2-10）：此前全屏悬浮层整片隐藏（「不挡画面」），
 * 权限被拒 / 偏移失配 / 读不到候选在游戏里都表现为「什么都没有」。原因按可操作性排：
 * 没开内存读取 → 权限被拒 → 偏移可能失配 → 读不到候选 → 仍在等待。
 */
function arenaDraftMissReason(state: AppState): string {
  const mr = state.hs.memReader;
  if (!state.settings.memoryReaderEnabled) return t('overlay.arenaDraftNeedMemory');
  if (mr?.accessDenied) return t('arena.missAccessDenied');
  if (mr?.offsetsSuspect) return t('arena.missOffsets');
  if (mr?.arenaMiss) return t('arena.missNoCandidates');
  return t('arena.offerWaiting');
}

type ArenaOfferCardStats = {
  drawnImpact?: number;
  deckImpact?: number;
  pickRate?: number;
  pickRateHighWins?: number;
  wr?: number;
  rankScore?: number;
  packageAvg?: number;
};

/**
 * 候选的统计是不是全缺（IR-F-17）：舞台四格（抽到影响 / 对套牌影响 / 选取率 / 6+ 胜选取率）、
 * 独立窗列表的胜率 / 评分、传说组整组分，一项都没有——云统计关着、拉取失败或本卡池还没有样本。
 * 这时舞台照画三格全「—」等于什么都没说，改出一枚原因胶囊。
 */
function arenaOfferStatsMissing(cards: readonly ArenaOfferCardStats[]): boolean {
  return (
    cards.length > 0 &&
    cards.every(
      (c) =>
        ![
          c.drawnImpact,
          c.deckImpact,
          c.pickRate,
          c.pickRateHighWins,
          c.wr,
          c.rankScore,
          c.packageAvg,
        ].some((v) => v != null && Number.isFinite(v)),
    )
  );
}

/** 统计全缺的原因：云统计关着 → 指向开关；开着 → 没拉到 / 本池无样本 */
function arenaStatsMissReason(state: AppState): string {
  return state.settings.cloudStatsEnabled === false
    ? t('arena.offerNeedCloud')
    : t('arena.statsMissNoData');
}

/**
 * 舞台只留一枚原因胶囊（`.arena-draft-miss`）：穿透、不占换牌区。
 * refHint：读不到候选时配主窗「高胜率选牌参考」指引；统计全缺时不配（那张参考榜也吃同一份云统计）。
 */
function renderArenaDraftMiss(
  stage: HTMLElement,
  reason: string,
  fontScale: number,
  refHint = true,
): void {
  const options = document.getElementById('arena-draft-options');
  if (!options) return;
  ui.arenaDraftPanel?.classList.add('hidden');
  stage.classList.remove('hidden');
  stage.setAttribute('aria-hidden', 'false');
  stage.style.setProperty('--arena-draft-font-scale', String(fontScale));
  layoutArenaDraftStage(stage);
  options.innerHTML = '';
  const pill = document.createElement('div');
  pill.className = 'arena-draft-miss';
  pill.setAttribute('role', 'status');
  pill.append(icon('i-info-f'));
  const text = document.createElement('span');
  text.textContent = refHint ? `${reason} · ${t('arena.missRefHint')}` : reason;
  pill.append(text);
  options.append(pill);
}

function hideArenaDraftUi(): void {
  ui.arenaDraftPanel?.classList.add('hidden');
  const stage = ui.arenaDraftStage;
  if (stage) {
    stage.classList.add('hidden');
    stage.setAttribute('aria-hidden', 'true');
  }
}

type ArenaOfferCardView = NonNullable<AppState['hs']['arenaOffer']>['cards'][number];
type ArenaRedraftView = NonNullable<AppState['hs']['arenaRedraft']>;

/**
 * 传说组整组分（WP-4D，F1-06 a）：「整组 均 55.2 · 低 51.0」；只有部分组员有数据时补「3/4」。
 * 没有整组分（普通三选一 / 子卡）返回空串。
 */
function arenaPackageScoreText(p: ArenaOfferCardView): string {
  if (p.packageAvg == null || !Number.isFinite(p.packageAvg)) return '';
  const text = fmt('arena.packageScore', {
    avg: p.packageAvg.toFixed(1),
    min: (p.packageMin ?? p.packageAvg).toFixed(1),
  });
  const partial =
    p.packageScored != null && p.packageSize != null && p.packageScored < p.packageSize;
  return partial ? `${text} · ${p.packageScored}/${p.packageSize}` : text;
}

/**
 * 重抽参考里标了「可考虑替换」的牌（WP-4D，F1-06 b），按分从低到高；一张两份只标一份时写「×1」。
 */
function arenaRedraftCandidates(redraft: ArenaRedraftView | undefined): string[] {
  if (!redraft) return [];
  return redraft.cards
    .filter((c) => (c.replaceCount ?? 0) > 0)
    .map((c) => {
      const name = c.name || c.cardId;
      return c.count > 1 ? `${name} ×${c.replaceCount}` : name;
    });
}

/** 舞台上的一行重抽建议（`.arena-draft-redraft`）：措辞是建议，不是定论 */
function arenaRedraftLine(redraft: ArenaRedraftView | undefined): HTMLElement | null {
  const names = arenaRedraftCandidates(redraft);
  if (!names.length) return null;
  const line = document.createElement('div');
  line.className = 'arena-draft-redraft';
  line.setAttribute('role', 'status');
  line.textContent = fmt('arena.redraftHint', { names: names.join(' · ') });
  return line;
}

function arenaOfferTip(p: ArenaOfferCardView): string {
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
          n: p.synergies.map((s) => tOr(arenaSynergyI18nKey(s), s)).join(', '),
        })
      : '',
    p.lowData ? t('arena.offerLowDeckSampleTip') : '',
    arenaPackageScoreText(p),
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
  // §3.8 形状通道：影响值正 ▲ 负 ▼（颜色只是副通道，色盲 / 投屏下仍分得清）
  if (valueClass === 'impact-pos') val.append(shape('good'));
  if (valueClass === 'impact-neg') val.append(shape('bad'));
  cell.append(lab, val);
  host.append(cell);
}

/**
 * 舞台格头行（§6.12，D1-13）：左「样本 2.4k」、右低样本「○ 样本少」。
 * 舞台 pointer-events:none，挂在格子上的 tip 永远弹不出来——样本量与「样本少」必须直接写进格子，
 * 不能再只靠整块降透明表达。三格里有一格要头行就三格都出，保持行高一致。
 */
function appendArenaCardHead(
  stats: HTMLElement,
  p: NonNullable<AppState['hs']['arenaOffer']>['cards'][number],
): void {
  const head = document.createElement('div');
  head.className = 'arena-draft-card-head';
  const sample = document.createElement('span');
  sample.className = 'sample';
  if (p.n != null && Number.isFinite(p.n)) {
    sample.textContent = fmt('meta.sampleN', { n: compactCount(p.n) });
  }
  head.append(sample);
  if (p.lowData) {
    // 左边「样本 5.9k」是胜率样本、低样本判据是入组局数（hm-data arena_pick_score：in_starting_deck
    // → deck_n → drawn_n），两个「样本」口径不同（IR2-F-17）：右边写明「入组样本少」，
    // 格子的提示（独立窗列表的胜率格提示同源）写全两个口径
    const low = document.createElement('span');
    low.className = 'low';
    low.append(shape('sample', 'pre'));
    low.append(document.createTextNode(t('arena.lowDeckSample')));
    head.append(low);
  }
  stats.append(head);
}

/** 舞台下方注记（§6.10 / §6.12）：统计模式 · 样本口径——舞台上没有 hover，出处只能直接写出来 */
function arenaDraftNote(offer: NonNullable<AppState['hs']['arenaOffer']>): HTMLElement | null {
  const bits = [
    offer.statsMode === 'normal'
      ? t('arena.mode.normal')
      : offer.statsMode === 'underground'
        ? t('arena.mode.underground')
        : '',
    offer.statsContext && offer.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: t(`class.${offer.statsContext.toUpperCase()}`) })
      : offer.statsContext === 'global'
        ? t('arena.statsGlobal')
        : '',
  ].filter(Boolean);
  if (!bits.length) return null;
  const note = document.createElement('div');
  note.className = 'arena-draft-note';
  note.textContent = bits.join(' · ');
  return note;
}

/** 上次写进舞台的几何键；未变则整帧不碰 style，拖拽中的舞台不会被状态推送拽回原位 */
let lastStageGeom = '';

/**
 * 舞台几何（P2-30）：宽高固定为 1.4H × H 像素，不再靠 CSS 的 `width:140vh; max-width:100vw`
 * ——`max-width` 会在视口宽高比 < 1.4 时夹住舞台，而内部 13vh/55vh/80vh 三列区仍按
 * 未夹取的坐标系算，评分块整体右移。落位默认水平居中（可为负，两侧溢出由 body 裁掉），
 * 用户拖过则用保存的 overlayPosArena。
 */
function layoutArenaDraftStage(stage: HTMLElement): void {
  // 拖动中的舞台归指针管：几何键也不更新，松手后按回显补写（UI-04）
  if (isPointerHeld(stage)) return;
  // 松手后到回显之前用提交值（UI-04 / D-7），否则舞台先闪回旧位置再跳到新位置
  const saved = resolvePendingPos(stage, liveState()?.settings.overlayPosArena);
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

/**
 * 地下竞技场重抽、此刻没有三张候选（改牌阶段）：舞台上不再挂「读不到候选」，
 * 改出一枚重抽建议胶囊（WP-4D）。没有可标的牌时返回 false，调用方退回原因胶囊。
 */
function renderArenaRedraftStage(
  stage: HTMLElement,
  redraft: ArenaRedraftView | undefined,
  fontScale: number,
): boolean {
  const options = document.getElementById('arena-draft-options');
  const line = arenaRedraftLine(redraft);
  if (!options || !line) return false;
  ui.arenaDraftPanel?.classList.add('hidden');
  stage.classList.remove('hidden');
  stage.setAttribute('aria-hidden', 'false');
  stage.style.setProperty('--arena-draft-font-scale', String(fontScale));
  layoutArenaDraftStage(stage);
  options.innerHTML = '';
  options.append(line);
  return true;
}

/** 整组分格（WP-4D，F1-06 a）：横跨两列，写在四格下面 */
function appendArenaPackageStat(host: HTMLElement, p: ArenaOfferCardView): void {
  if (p.packageAvg == null || !Number.isFinite(p.packageAvg)) return;
  const cell = document.createElement('div');
  cell.className = 'arena-draft-stat arena-draft-package';
  const lab = document.createElement('span');
  lab.className = 'label';
  lab.textContent = t('arena.packageCellLabel');
  const val = document.createElement('span');
  val.className = 'value';
  const partial =
    p.packageScored != null && p.packageSize != null && p.packageScored < p.packageSize;
  val.textContent = `${p.packageAvg.toFixed(1)} / ${(p.packageMin ?? p.packageAvg).toFixed(1)}${
    partial ? ` · ${p.packageScored}/${p.packageSize}` : ''
  }`;
  cell.append(lab, val);
  host.append(cell);
}

/** Firestone 风格：三张父卡评分叠在游戏候选卡下方 */
function renderArenaDraftUnderCards(
  offer: NonNullable<AppState['hs']['arenaOffer']>,
  fontScale: number,
  redraft?: ArenaRedraftView,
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
  // 三张父卡的统计全缺：三格「—」不画了，与 F2-10 同位出一枚原因胶囊（IR-F-17）
  const live = liveState();
  if (live && arenaOfferStatsMissing(parents)) {
    renderArenaDraftMiss(stage, arenaStatsMissReason(live), fontScale, false);
    return true;
  }
  ui.arenaDraftPanel?.classList.add('hidden');
  stage.classList.remove('hidden');
  stage.setAttribute('aria-hidden', 'false');
  stage.style.setProperty('--arena-draft-font-scale', String(fontScale));
  layoutArenaDraftStage(stage);
  options.innerHTML = '';
  const withHead = parents.some((p) => p.lowData || (p.n != null && Number.isFinite(p.n)));
  for (const p of parents) {
    const widget = document.createElement('section');
    widget.className = 'arena-draft-card-widget';
    if (p.recommended) widget.classList.add('arena-offer-best');
    if (p.lowData) widget.classList.add('arena-offer-low-data');
    setTip(widget, [p.name || p.cardId, arenaOfferTip(p)].filter(Boolean).join(' · '));
    if (p.recommended) {
      const badge = document.createElement('div');
      badge.className = 'arena-draft-card-badge';
      badge.textContent = t('arena.offerRecommended');
      widget.append(badge);
    }
    const stats = document.createElement('div');
    stats.className = 'arena-draft-card-stats';
    if (withHead) appendArenaCardHead(stats, p);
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
    appendArenaPackageStat(stats, p);
    widget.append(stats);
    options.append(widget);
  }
  const note = arenaDraftNote(offer);
  if (note) options.append(note);
  // 地下竞技场重抽中：三选一下面再给一行「可考虑替换」（WP-4D，F1-06 b）
  const redraftLine = arenaRedraftLine(redraft);
  if (redraftLine) options.append(redraftLine);
  return true;
}

/**
 * 独立竞技场窗口里的重抽参考（WP-4D，F1-06 b）：整副按云端分从低到高，最低的几张标「可考虑替换」。
 * 只按云端胜率排，不看曲线与协同——标记是建议，分节注记与行提示都这么说。
 */
function appendArenaRedraftSection(body: HTMLElement, redraft: ArenaRedraftView): void {
  const sep = document.createElement('div');
  sep.className = 'sep';
  sep.textContent = t('arena.redraftTitle');
  setTip(sep, t('arena.redraftTip'));
  body.append(sep);
  const sub = document.createElement('div');
  sub.className = 'arena-redraft-sub';
  sub.textContent = fmt('arena.redraftSub', { n: redraft.replaceN });
  body.append(sub);
  for (const c of redraft.cards) {
    const replace = c.replaceCount ?? 0;
    const row = ui.mkRow({
      cost: c.cost,
      name: c.name || c.cardId,
      right:
        replace > 0
          ? c.count > 1
            ? fmt('arena.redraftReplaceN', { n: replace })
            : t('arena.redraftReplace')
          : '',
      pct:
        c.score != null && Number.isFinite(c.score)
          ? c.score.toFixed(1)
          : t('arena.redraftNoScore'),
      cardId: c.cardId,
    });
    row.dataset.redraftCard = '1';
    if (replace > 0) {
      row.classList.add('arena-redraft-replace');
      addMarks(row, ['i-warn-f']);
    }
    if (c.lowData) row.querySelector('.pct')?.append(shape('sample'));
    const bits = [
      c.wr != null ? fmt('cloud.wr', { n: Math.round(c.wr) }) : '',
      c.n != null ? fmt('meta.sampleN', { n: c.n }) : '',
      c.lowData ? t('arena.offerLowData') : '',
      replace > 0 ? t('arena.redraftTip') : '',
    ].filter(Boolean);
    if (bits.length) setTip(row, bits.join(' · '));
    body.append(row);
  }
}

/** 独立竞技场窗口：保留列表面板 */
function renderArenaDraftListPanel(
  offer: NonNullable<AppState['hs']['arenaOffer']> | undefined,
  fontScale: number,
  redraft?: ArenaRedraftView,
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
  // 重抽的改牌阶段没有三选一：直接给重抽参考，不挂「等待选牌」卡（WP-4D）
  if (!offer?.cards.length && redraft?.cards.length) {
    appendArenaRedraftSection(body, redraft);
    return;
  }
  if (!offer?.cards.length) {
    const empty = document.createElement('div');
    empty.className = 'waiting-card';
    const head = document.createElement('div');
    head.className = 'head';
    head.append(icon('i-hourglass'));
    const title = document.createElement('span');
    title.className = 't';
    title.textContent = t('overlay.arenaDraft');
    head.append(title);
    const status = document.createElement('div');
    status.className = 'state';
    // 与全屏舞台同一套五档原因（IR-F-17）：此前只分「开内存读取 / 等待中」
    status.textContent = arenaDraftMissReason(liveState()!);
    empty.append(head, status);
    body.append(empty);
    return;
  }
  // 候选读到了但统计全缺：牌照常列出（名字 / 费用有用），顶上一行说明为什么没有胜率（IR-F-17）
  if (arenaOfferStatsMissing(offer.cards)) {
    const note = document.createElement('div');
    note.className = 'placeholder arena-draft-miss-note';
    note.dataset.state = 'info';
    note.textContent = arenaStatsMissReason(liveState()!);
    body.append(note);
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
      // IR2-E-19：独立竞技场窗的候选行宝石按稀有度着色（宿主 ArenaOfferCard.rarity）
      rarity: p.rarity,
    });
    if (p.wr != null) {
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        pct.classList.add(arenaOfferWrTone(p.wr));
        setTip(pct, arenaOfferTip(p));
      }
    }
    // §6.5 通道⑤：推荐用 1px ok 外框（CSS .arena-offer-best）+ marks 槽图标
    if (p.recommended) {
      row.classList.add('arena-offer-best');
      addMarks(row, ['i-ok-f']);
    }
    if (p.lowData) {
      // 低样本：通道 sample ○ 跟在胜率后（§6.12 solo 列表），不再整行降透明
      row.classList.add('arena-offer-low-data');
      row.querySelector('.pct')?.append(shape('sample'));
    }
    if (p.isPackageCard) {
      row.classList.add('arena-offer-package');
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      row.append(mark);
    }
    // 传说组父卡：整组分跟在行尾（WP-4D，F1-06 a）
    const groupText = arenaPackageScoreText(p);
    if (groupText) {
      const group = document.createElement('span');
      group.className = 'arena-offer-package-score';
      group.textContent = groupText;
      setTip(group, t('arena.packageTip'));
      row.append(group);
    }
    body.append(row);
  }
  if (redraft?.cards.length) appendArenaRedraftSection(body, redraft);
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
  const redraft = state.hs.arenaRedraft;
  const draftMode = state.hs.arenaDraftMode;
  const drafting =
    arenaDraftModeAllowsOffer(draftMode) && (state.hs.scene === 'DRAFT' || !!offer?.cards.length); // arenaDraftActive
  if (!drafting || state.game.inGame) {
    hideArenaDraftUi();
    lastFp.arena = '';
    return { drafting: false, dirty: false };
  }
  ui.deckPanel.classList.add('hidden');
  ui.oppPanel.classList.add('hidden');
  if (ui.bgPanel) ui.bgPanel.classList.add('hidden');

  const underCards = !ui.soloPanel;
  // 全屏舞台格内字号 = 字号倍率 × 悬浮层大小（IR2-F-18）：此前只乘字号倍率，「悬浮层大小」四档截图
  // 逐字节相同。独立竞技场窗由系统缩放、全屏层的用户倍率不适用，只乘字号倍率（与列表面板同口径）
  const fontScale = underCards
    ? overlayStageScale(state.settings.overlayFontScale, state.settings.overlayScale)
    : (state.settings.overlayFontScale ?? 1);
  // 舞台已在屏上时每帧核对几何：窗口尺寸变化 / 拖拽落盘后的新坐标不受内容指纹早退影响
  const liveStage = ui.arenaDraftStage;
  if (underCards && liveStage && !liveStage.classList.contains('hidden')) {
    layoutArenaDraftStage(liveStage);
  }
  const missReason = arenaDraftMissReason(state);
  const fp = contentFp({
    lang: state.lang,
    offer,
    redraft,
    mem: !!state.settings.memoryReaderEnabled,
    cloud: !!state.settings.cloudStatsEnabled,
    underCards,
    fontScale,
    missReason,
  });
  if (fp === lastFp.arena) return { drafting: true, dirty: false };
  lastFp.arena = fp;

  if (underCards) {
    if (offer && renderArenaDraftUnderCards(offer, fontScale, redraft))
      return { drafting: true, dirty: true };
    // 地下竞技场重抽的改牌阶段：没有三选一，舞台给「可考虑替换」（WP-4D）
    if (liveStage && renderArenaRedraftStage(liveStage, redraft, fontScale))
      return { drafting: true, dirty: true };
    // 全屏：尚未读到三张父卡时只出一枚原因胶囊（F2-10），不再整片隐藏
    if (liveStage) renderArenaDraftMiss(liveStage, missReason, fontScale);
    else hideArenaDraftUi();
    return { drafting: true, dirty: true };
  }
  renderArenaDraftListPanel(offer, fontScale, redraft);
  return { drafting: true, dirty: true };
}
