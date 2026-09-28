/**
 * 主窗竞技场页。
 */
import { currentState as liveState } from './shared/context.js';
import { picksToCurve } from '../../shared/curve.js';
import { t, fmt, fmtPlural, tOr } from './shared/i18n.js';
import { getMatchesCache } from './appMatches.js';
import {
  mkBadge,
  mkChip,
  mkCurveChart,
  mkIcon,
  mkKlassTile,
  mkMetric,
  mkNote,
  wrShapeClass,
} from './appDeckLib.js';
import { deepLinkSetting } from './ui/deepLink.js';
import { setTip, setTipKv } from './ui/tip.js';
import { toast, setButtonLoading } from './ui/toast.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import {
  bindImgSrcFallback,
  cardArtTileUrls,
  restoreScrollTop,
  makeTileLazyLoader,
  onAsync,
  preserveFocus,
} from './shared/dom.js';
import { withTileLoader } from './shared/tileLoader.js';
import { tEnum, fmtTime, wrTone } from './shared/format.js';
import type { CardRowOpts } from './shared/cardRow.js';
import { arenaPanelSlice } from '../../shared/fpSlices.js';
import { arenaRecordTone, arenaHighWinRuns, arenaRunFormat } from '../../shared/arena.js';
import { arenaSynergyI18nKey } from '../../shared/overlay.js';

interface AppArenaHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  mkDeckRow(opts: CardRowOpts): HTMLElement;
  reconcileMainCardPop(): void;
}

let ui: AppArenaHost;
let lastArenaFp = '';
const arenaTiles = makeTileLazyLoader();

export function initAppArena(h: AppArenaHost): void {
  ui = h;
}

export function isArenaLoaded(): boolean {
  return arenaLoaded;
}

let arenaCache: ArenaRunVM[] = [];
let arenaKey = '';
let arenaLoaded = false;
/** 最近一次拉取失败（R-06）：页面显示失败提示而不是永不渲染 */
let arenaLoadError = false;
/** 拉取序号：乱序返回的旧列表不得覆盖新列表（R-06） */
let arenaFetchSeq = 0;
let arenaRefetchTimer: number | null = null;
/** 竞技场列表折叠：默认只渲染前 50 条，点「显示更多」后展开 */
let arenaShowAll = false;
const ARENA_LIST_LIMIT = 50; // 与 arenaPickScore.ARENA_LIST_LIMIT 同口径
/** 高胜率参考区块折叠（内存即可；render 重建时保留） */
let arenaRefCollapsed = false;
/**
 * 已展开选牌的历史轮次（IR2-E-40）：已结束的轮次默认折叠成一行摘要（时间 · 英雄 · 战绩 · 套分），
 * 点「选牌 N 张」才铺开 26–30 张卡图行——此前一律整段展开，50 局就是上千行卡图。
 * 进行中的轮次始终展开。内存即可，render 重建时保留。
 */
const expandedArenaRuns = new Set<string>();

function toggleArenaRunPicks(runId: string): void {
  if (expandedArenaRuns.has(runId)) expandedArenaRuns.delete(runId);
  else expandedArenaRuns.add(runId);
  renderArena();
}

/** 竞技场缓存拉取版本号 */
let arenaRev = 0;

/**
 * 参考榜「拉取中」的超时重试（IR2-E-39，r8）：r7 起拉取中不再同时给「重试」，带重试的只有宿主置了云端降级
 * 那一支——拉取悄悄卡住、宿主又没置降级时用户没有任何手动出口（IR-H2-09 当初加重试正为此）。
 * 进入「拉取中」按轮次记起点，持续这么久仍没表才补「重试」；拿到表或换成别的原因即清掉，点「重试」重新计时。
 */
const ARENA_REF_RETRY_AFTER_MS = 20_000;
/** 参考榜落在「拉取中」的起点（轮次 id → ms） */
const arenaRefLoadingSince = new Map<string, number>();
/** 已超时、该露出「重试」的轮次（进指纹：到点那一帧必须重画） */
const arenaRefStalled = new Set<string>();
let arenaRefStallTimer: number | null = null;

function clearArenaRefLoading(runId: string): void {
  arenaRefLoadingSince.delete(runId);
  arenaRefStalled.delete(runId);
}

/** 记下「拉取中」起点，返回是否已超时；未超时时定一个到点重画的定时器（到点只翻指纹里的超时集） */
function arenaRefLoadingStalled(runId: string): boolean {
  const now = Date.now();
  const since = arenaRefLoadingSince.get(runId) ?? now;
  arenaRefLoadingSince.set(runId, since);
  const left = ARENA_REF_RETRY_AFTER_MS - (now - since);
  if (left <= 0) {
    arenaRefStalled.add(runId);
    return true;
  }
  if (arenaRefStallTimer == null) {
    arenaRefStallTimer = window.setTimeout(() => {
      arenaRefStallTimer = null;
      const at = Date.now();
      for (const [id, t0] of arenaRefLoadingSince) {
        if (at - t0 >= ARENA_REF_RETRY_AFTER_MS) arenaRefStalled.add(id);
      }
      renderArena();
    }, left);
  }
  return false;
}

/**
 * 三选一候选行下行的 mini stat（§5.6）：11px tabular「标签 值」，
 * 正值 `.pos` / 负值 `.neg` + 形状。主窗没有这几个类的着色规则（只有悬浮层有），
 * 所以颜色就地写 token，形状仍是主通道（§3.8）。
 */
/** 大样本压缩成 1.2k / 3.4M：行内格子只有一两个字的余量（U9） */
function compactCount(n: number): string {
  if (!Number.isFinite(n)) return '';
  const abs = Math.abs(n);
  if (abs >= 1_000_000) return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, '')}M`;
  if (abs >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
  return String(Math.round(n));
}

function mkOfferStat(
  label: string,
  value: string,
  tone: '' | 'pos' | 'neg' = '',
  shape: '' | 'good' | 'bad' | 'neutral' = '',
  /** 样本量尾注：跟在数值后面的小一号灰字，不另占一格（U9） */
  sample?: number,
): HTMLElement {
  const el = document.createElement('span');
  el.className = ['arena-offer-stat', tone, shape ? `shape ${shape}` : '']
    .filter(Boolean)
    .join(' ');
  el.textContent = `${label} ${value}`;
  if (sample != null && Number.isFinite(sample) && sample > 0) {
    const n = document.createElement('i');
    n.className = 'arena-stat-n';
    n.textContent = compactCount(sample);
    setTip(n, fmt('meta.sampleN', { n: sample }));
    el.append(n);
  }
  // 字号 / 数字对齐 / pos-neg 配色都在 main.css 的 .arena-offer-stat，不再就地写 style
  el.style.whiteSpace = 'nowrap';
  return el;
}

/**
 * 把一行 `.hm-cardrow` 改成 44px 两行（§5.6）：宝石保持整行高，
 * 名字 / 计数 / 徽章进上行，mini stat 进下行。
 * 布局在 main.css 的 `.arena-offer-body` / `.arena-offer-line1` / `.arena-offer-line2`——
 * 这里原先逐条写 element.style，样式散在 TS 里既改不动也查不到。
 */
function makeTwoLineRow(row: HTMLElement, line1Extra: HTMLElement[], stats: HTMLElement[]): void {
  row.classList.add('hm-cardrow', 'two-line');
  const body = document.createElement('div');
  body.className = 'arena-offer-body';
  const line1 = document.createElement('div');
  line1.className = 'arena-offer-line1';
  const line2 = document.createElement('div');
  line2.className = 'arena-offer-line2';
  for (const cls of ['.name', '.cnt', '.pct']) {
    const el = row.querySelector<HTMLElement>(cls);
    if (el) line1.append(el);
  }
  line1.append(...line1Extra);
  line2.append(...stats);
  body.append(line1);
  if (stats.length) body.append(line2);
  row.append(body);
}

/* ---------- 竞技场页 ---------- */
/**
 * 「选牌（N）」/「已选 N 张」的张数 = 下方牌表的行数（NEW-core-data-03）。宿主的 `picks` 在有权威牌集时
 * 就是按它逐张展开的（含「组卡时并入牌库」类备牌区按份数并入，IR2-I-08），法力曲线也按 `picks` 画；
 * 没有权威牌集时是选牌流水。此前取 `deck` 合计（并入前的主牌区）：贝阿特丽克丝轮次标题写 30，
 * 牌表与曲线却是 40。并入的那 10 张由牌表下方的出处说明交代来由。
 */
function arenaRunDisplayCount(run: { picks: readonly unknown[] }): number {
  return run.picks.length;
}

/** 参考副标题职业：与 arenaPickScore.arenaRefKlass 同口径，全中立走 arena.refNeutral */
function arenaRefKlassLabel(run: ArenaRunVM): string {
  const found = (run.refCards ?? []).find((c) => c.klass && c.klass !== 'NEUTRAL');
  return found ? tEnum('class', found.klass) : t('arena.refNeutral');
}

/** 进行中 run：已选计数 + 法力曲线 */
function mkArenaDraftMeta(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-draft-meta';
  const picked = document.createElement('div');
  picked.className = 'arena-picked';
  // IR2-G-24：只写已选张数——统计口径就在旁边的下拉里，此前「已选 26 张 · 地下竞技场统计」与下拉值重复
  picked.textContent = fmt('arena.picked', { n: arenaRunDisplayCount(run) });
  const modeWrap = document.createElement('label');
  modeWrap.className = 'arena-mode-wrap';
  const modeLab = document.createElement('span');
  modeLab.className = 'arena-mode-label';
  modeLab.textContent = t('arena.mode.label');
  const mode = document.createElement('select');
  mode.className = 'arena-mode-select';
  mode.dataset.focusKey = `arena:mode:${run.id}`;
  setTip(mode, t('arena.mode.choose'));
  mode.setAttribute('aria-label', t('arena.mode.choose'));
  // 尚未确定时显示「自动（首局后确定）」：宿主在首局开打（或内存读到地下标记）时自动回写模式，
  // 选秀期间参考数据先按普通竞技场统计回落（IR2-G-24）。此前这里是 warn 边 + 警告图标「选择本轮
  // 模式」，把一个会自己确定的状态呈现成「待你处理的警告」。
  // 占位项必须**先**插入：<select> 在「没有任何选中项」时插入第一个可选项会自动选中它（HTML
  // selectedness 算法），之后再 prepend 一个预选的占位项就成了两个选中项、按规范留最后一个——
  // 下拉显示的是「普通竞技场」而不是「自动」（门禁 r7UiBArena IR2-G-24 即此红）
  if (!run.mode) {
    const ph = document.createElement('option');
    ph.value = '';
    ph.textContent = t('arena.mode.auto');
    ph.selected = true;
    ph.disabled = true;
    mode.append(ph);
  }
  for (const [value, label] of [
    ['normal', t('arena.mode.normal')],
    ['underground', t('arena.mode.underground')],
  ] as const) {
    const option = document.createElement('option');
    option.value = value;
    option.textContent = label;
    option.selected = (run.mode ?? '') === value;
    mode.append(option);
  }
  modeWrap.append(modeLab, mode);
  onAsync(mode, 'change', async () => {
    const selected = mode.value;
    if (selected !== 'normal' && selected !== 'underground') return;
    const previous = run.mode ?? '';
    mode.disabled = true;
    try {
      // R-21：只有「轮次已不存在」才回滚显示值；「值没变」保留用户的选择不动
      const result = await ui.api.setArenaMode(run.id, selected);
      if (result === 'notfound') {
        mode.value = previous;
        // IR-E-14：此前静默回退，下拉自己跳回去，用户不知道为什么
        toast('err', t('arena.mode.notFound'));
      } else if (result === 'ok') scheduleArenaRefetch();
    } catch {
      mode.value = previous;
      toast('err', t('arena.mode.saveFailed'));
    } finally {
      mode.disabled = false;
    }
  });
  const chart = mkCurveChart(picksToCurve(run.picks), 'arena.curveTitle');
  chart.classList.add('arena-curve');
  wrap.append(picked, modeWrap, chart);
  return wrap;
}

/**
 * 传说组整组分（WP-4D，F1-06 a）：「整组 均 55.2 · 低 51.0」，只有部分组员有数据时补「3/4」；
 * 普通三选一 / 子卡返回空串。
 */
function arenaPackageScoreText(p: ArenaOfferCardVM): string {
  if (p.packageAvg == null || !Number.isFinite(p.packageAvg)) return '';
  const text = fmt('arena.packageScore', {
    avg: p.packageAvg.toFixed(1),
    min: (p.packageMin ?? p.packageAvg).toFixed(1),
  });
  const partial =
    p.packageScored != null && p.packageSize != null && p.packageScored < p.packageSize;
  return partial ? `${text} · ${p.packageScored}/${p.packageSize}` : text;
}

/** 与 arenaPickScore.arenaOfferPreferLive 同口径：直播三选一优先于 run 快照 */
function currentArenaOffer(run: ArenaRunVM): ArenaOfferVM | undefined {
  return liveState()?.hs.arenaOffer ?? run.offer;
}

function mkArenaOfferPanel(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-offer';
  const title = document.createElement('div');
  title.className = 'arena-offer-title';
  title.textContent = t('arena.offerTitle');
  const offerHead = currentArenaOffer(run);
  // tEnum：缺译时显示原始职业名而不是裸 class.X 键（R-21）
  const ctxLabel =
    offerHead?.statsContext && offerHead.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: tEnum('class', offerHead.statsContext.toUpperCase()) })
      : offerHead?.cards.length
        ? t('arena.statsGlobal')
        : '';
  // 样本口径进标题右侧的 chip（§4.2「聚合估算 / 样本」一律 chip 承载）
  if (ctxLabel) title.append(mkChip(ctxLabel, 'sample'));
  wrap.append(title);

  const offer = currentArenaOffer(run);
  if (!offer?.cards.length) {
    // 三种空态各带深链（§5.6 / §4.2）：侧车未开 / 云统计关 → info +「去开启」；等待选牌 → unknown
    if (!liveState()?.settings.memoryReaderEnabled) {
      wrap.append(
        // 引号里的名字取设置行本身的标签（IR2-G-06：此前写「只读内存侧车」，设置页并无此名）；
        // 按钮只跳设置行，文案「去设置」（IR2-E-39）
        mkNote('info', fmt('arena.offerNeedMemory', { name: t('settings.memoryReader') }), {
          label: t('act.goSettings'),
          onClick: () => deepLinkSetting('set-memory-reader'),
        }),
      );
    } else if (!liveState()?.settings.cloudStatsEnabled) {
      wrap.append(
        mkNote('info', t('arena.offerNeedCloud'), {
          label: t('act.goSettings'),
          onClick: () => deepLinkSetting('set-cloud-stats'),
        }),
      );
    } else {
      wrap.append(mkNote('unknown', t('arena.offerWaiting')));
    }
    return wrap;
  }

  const list = document.createElement('div');
  list.className = 'deck-list arena-picks arena-offer-list';
  for (const p of offer.cards) {
    const row = ui.mkDeckRow({
      cost: p.cost,
      name: p.name || p.cardId,
      right: p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
      cardId: p.cardId,
      // IR2-E-19：宝石按稀有度着色（宿主 ArenaOfferCard.rarity），此前三选一候选一律灰底、传说无星标
      rarity: p.rarity,
    });
    // 通道 ⑤：推荐行整行 1px ok inset（CSS 已有），推荐胶囊占 pct 槽
    if (p.recommended) row.classList.add('arena-offer-best');
    if (p.lowData) row.classList.add('arena-offer-low-data');
    if (p.isPackageCard) row.classList.add('arena-offer-package');

    const line1: HTMLElement[] = [];
    if (p.recommended) {
      row.querySelector('.pct')?.remove();
      line1.push(mkBadge(t('arena.offerRecommended'), 'ok'));
    }
    // 低样本（§4.2）：○ +「样本少」，**数值不变灰**
    if (p.lowData) line1.push(mkBadge(t('state.lowSample'), 'sample'));
    // 协同原先也只在 tooltip 里，而选牌时它恰恰要跟卡名一起看；取首个，其余折成 +N（U9）
    if (p.synergies?.length) {
      const first = tOr(arenaSynergyI18nKey(p.synergies[0]!), p.synergies[0]!);
      const extra = p.synergies.length - 1;
      const chip = mkChip(extra > 0 ? `${first} +${extra}` : first);
      chip.classList.add('arena-offer-synergy');
      setTip(
        chip,
        `${t('arena.synergyLabel')}: ${p.synergies
          .map((x) => tOr(arenaSynergyI18nKey(x), x))
          .join(', ')}`,
      );
      line1.push(chip);
    }
    if (p.isPackageCard) {
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      line1.push(mark);
    }
    // 传说组父卡：整组分 chip（WP-4D，F1-06 a）——选的是整组，逐张分只说了一半
    const groupText = arenaPackageScoreText(p);
    if (groupText) {
      const chip = mkChip(groupText);
      chip.classList.add('arena-offer-group');
      setTip(chip, t('arena.packageTip'));
      line1.push(chip);
    }

    // 下行四格：入组 / 抽到胜率 · 选取率 · 对套牌影响 · 6+胜选取率
    const stats: HTMLElement[] = [];
    if (p.wr != null && Number.isFinite(p.wr)) {
      stats.push(
        mkOfferStat(
          p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
          fmt('cloud.wr', { n: p.wr.toFixed(1) }),
          '',
          wrShapeClass(p.wr),
          // 样本量原先只在 tooltip 里；它是胜率可信度的前提，跟着胜率一起上行内（U9）
          p.n ?? undefined,
        ),
      );
    }
    if (p.pickRate != null && Number.isFinite(p.pickRate)) {
      stats.push(
        mkOfferStat(t('arena.offerPickRateLabel'), fmt('cloud.wr', { n: Math.round(p.pickRate) })),
      );
    }
    if (p.deckImpact != null && Number.isFinite(p.deckImpact)) {
      const v = p.deckImpact;
      stats.push(
        mkOfferStat(
          t('arena.offerDeckImpactLabel'),
          `${v > 0 ? '+' : ''}${v.toFixed(2)}`,
          v > 0 ? 'pos' : v < 0 ? 'neg' : '',
          v > 0 ? 'good' : v < 0 ? 'bad' : 'neutral',
        ),
      );
    }
    if (p.pickRateHighWins != null && Number.isFinite(p.pickRateHighWins)) {
      stats.push(
        mkOfferStat(
          t('arena.offerPickRateHighLabel'),
          fmt('cloud.wr', { n: Math.round(p.pickRateHighWins) }),
        ),
      );
    }
    makeTwoLineRow(row, line1, stats);

    // 原先压在 `.pct` title 里的十二段说明改键值表（§5.6 / §6.10）
    const kv: [string, string][] = [];
    if (p.wr != null) {
      kv.push([
        p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
        fmt('cloud.wr', { n: p.wr.toFixed(1) }),
      ]);
    }
    if (p.n != null) kv.push([t('arena.sampleLabel'), String(p.n)]);
    if (p.playedWr != null) {
      kv.push([
        t('arena.refPlayedWr'),
        p.playedN != null
          ? `${Math.round(p.playedWr)}% (${p.playedN})`
          : fmt('cloud.wr', { n: Math.round(p.playedWr) }),
      ]);
    }
    if (p.pickRate != null) {
      kv.push([t('arena.refPickRate'), fmt('cloud.wr', { n: Math.round(p.pickRate) })]);
    }
    if (p.pickRateHighWins != null) {
      kv.push([t('arena.refPickRateHigh'), fmt('cloud.wr', { n: Math.round(p.pickRateHighWins) })]);
    }
    if (p.pickRateImpact != null) {
      kv.push([t('arena.pickRateImpactLabel'), p.pickRateImpact.toFixed(1)]);
    }
    if (p.deckImpact != null) {
      kv.push([t('arena.offerDeckImpactLabel'), p.deckImpact.toFixed(1)]);
    }
    if (p.projectedDeckScore != null) {
      kv.push([t('arena.projectedLabel'), p.projectedDeckScore.toFixed(1)]);
    }
    if (p.rankScore != null) {
      kv.push([t('arena.scoreLabel'), p.rankScore.toFixed(1)]);
    }
    if (p.deckAdj) kv.push([t('arena.deckAdjLabel'), String(p.deckAdj)]);
    if (p.synergies?.length) {
      kv.push([
        t('arena.synergyLabel'),
        p.synergies.map((s) => tOr(arenaSynergyI18nKey(s), s)).join(', '),
      ]);
    }
    if (p.lowData) kv.push([t('state.lowSample'), t('arena.offerLowData')]);
    if (p.packageAvg != null) kv.push([t('arena.packageAvgLabel'), p.packageAvg.toFixed(1)]);
    if (p.packageMin != null) kv.push([t('arena.packageMinLabel'), p.packageMin.toFixed(1)]);
    if (p.packageScored != null && p.packageSize != null && p.packageScored < p.packageSize) {
      kv.push([
        t('arena.packageCellLabel'),
        fmt('arena.packageScored', { m: p.packageScored, n: p.packageSize }),
      ]);
    }
    if (kv.length) setTipKv(row, kv, p.name || p.cardId);
    list.append(row);
  }
  wrap.append(list);
  if (!offer.cards.some((c) => c.wr != null) && !liveState()?.settings.cloudStatsEnabled) {
    wrap.append(
      mkNote('info', t('arena.offerNeedCloud'), {
        label: t('act.goSettings'),
        onClick: () => deepLinkSetting('set-cloud-stats'),
      }),
    );
  }
  return wrap;
}

type ArenaRedraftVM = NonNullable<AppState['hs']['arenaRedraft']>;

/**
 * 地下竞技场重抽参考（WP-4D，F1-06 b）：当前牌组按云端分从低到高，分数最低的几张挂
 * 「可考虑替换」徽章。只按云端胜率排、不看曲线与协同——徽章是建议，注记与提示都写明「仅供参考」。
 */
function mkArenaRedraftPanel(redraft: ArenaRedraftVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-offer arena-redraft';
  const title = document.createElement('div');
  title.className = 'arena-offer-title';
  title.textContent = t('arena.redraftTitle');
  const ctxLabel =
    redraft.statsContext && redraft.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: tEnum('class', redraft.statsContext.toUpperCase()) })
      : t('arena.statsGlobal');
  title.append(mkChip(ctxLabel, 'sample'));
  wrap.append(title);
  wrap.append(mkNote('info', fmt('arena.redraftSub', { n: redraft.replaceN })));

  const list = document.createElement('div');
  list.className = 'deck-list arena-picks arena-redraft-list';
  for (const c of redraft.cards) {
    const replace = c.replaceCount ?? 0;
    const row = ui.mkDeckRow({
      cost: c.cost,
      name: c.name || c.cardId,
      right: c.count > 1 ? `×${c.count}` : '',
      cardId: c.cardId,
    });
    row.dataset.redraftCard = '1';
    const line1: HTMLElement[] = [];
    if (replace > 0) {
      row.classList.add('arena-redraft-replace');
      line1.push(
        mkBadge(
          c.count > 1 ? fmt('arena.redraftReplaceN', { n: replace }) : t('arena.redraftReplace'),
          'warn',
        ),
      );
    }
    if (c.lowData) line1.push(mkBadge(t('state.lowSample'), 'sample'));
    const stats: HTMLElement[] = [
      mkOfferStat(
        t('arena.scoreLabel'),
        c.score != null && Number.isFinite(c.score)
          ? c.score.toFixed(1)
          : t('arena.redraftNoScore'),
        '',
        '',
        c.n ?? undefined,
      ),
    ];
    if (c.deckImpact != null && Number.isFinite(c.deckImpact)) {
      const v = c.deckImpact;
      stats.push(
        mkOfferStat(
          t('arena.offerDeckImpactLabel'),
          `${v > 0 ? '+' : ''}${v.toFixed(2)}`,
          v > 0 ? 'pos' : v < 0 ? 'neg' : '',
          v > 0 ? 'good' : v < 0 ? 'bad' : 'neutral',
        ),
      );
    }
    makeTwoLineRow(row, line1, stats);
    const kv: [string, string][] = [];
    if (c.wr != null) {
      kv.push([
        c.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
        fmt('cloud.wr', { n: c.wr.toFixed(1) }),
      ]);
    }
    if (c.n != null) kv.push([t('arena.sampleLabel'), String(c.n)]);
    if (c.lowData) kv.push([t('state.lowSample'), t('arena.offerLowData')]);
    if (replace > 0) kv.push([t('arena.redraftReplace'), t('arena.redraftTip')]);
    if (kv.length) setTipKv(row, kv, c.name || c.cardId);
    list.append(row);
  }
  wrap.append(list);
  return wrap;
}

/**
 * 参考榜为空的原因（IR-H2-09）：此前一律「数据源未就绪」+「请开启云端环境数据并选择模式」，
 * 已开云统计、已选模式、只是该职业表还没拉到的用户也被叫去做这两件事，且没有重试入口。
 * 顺序即优先级：云统计关 → 拉取失败 → 该职业无数据（宿主给了空表）→ 未选模式 → 还在拉取 / 未就绪。
 *
 * IR2-E-39：按钮文案与行为一致——云统计关着时那颗按钮只是跳到设置行（不替用户直接开联网），
 * 文案是「去设置」而不是「重新启用」；「拉取中」不再同时给「重试」（真失败有云端降级那一支，带重试），
 * 但持续 ARENA_REF_RETRY_AFTER_MS 仍没表时补上（r8：拉取卡住而宿主没置降级时不能没有出口）。
 * IR2-G-24：模式未定是「首局后自动确定」，不是待处理的警告：宿主选秀期按普通竞技场统计回落，
 * 表还没拉到时说「拉取中」并注明回落口径。
 */
function arenaRefEmptyReason(run: ArenaRunVM): { sub: string; note: () => HTMLElement } {
  const state = liveState();
  const retry = { label: t('act.retry'), onClick: () => void maybeRefetchArena(true) };
  // 「拉取中」超时后补的重试（IR2-E-39 r8）：点了从头计时，免得刚点完又立刻挂着「重试」
  const stalledRetry = (): { label: string; onClick: () => void } | undefined =>
    arenaRefLoadingStalled(run.id)
      ? {
          label: t('act.retry'),
          onClick: () => {
            clearArenaRefLoading(run.id);
            void maybeRefetchArena(true);
          },
        }
      : undefined;
  const loading =
    run.refCards == null && !!state && state.settings.cloudStatsEnabled && !state.cloud?.degraded;
  if (!loading) clearArenaRefLoading(run.id);
  if (!state?.settings.cloudStatsEnabled) {
    return {
      sub: t('arena.refUnavailable'),
      note: () =>
        mkNote('info', t('arena.refEmpty.cloudOff'), {
          label: t('act.goSettings'),
          onClick: () => deepLinkSetting('set-cloud-stats'),
        }),
    };
  }
  if (state.cloud?.degraded) {
    return {
      sub: t('arena.refEmpty.failedSub'),
      note: () => mkNote('err', t('arena.refEmpty.fetchFailed'), retry),
    };
  }
  // 宿主只在职业统计表确实在手时产出 refCards；给了空表 = 该职业（+中立）在当前统计里没有数据
  if (run.refCards) {
    return {
      sub: t('arena.refEmpty.noDataSub'),
      note: () => mkNote('unknown', t('arena.refEmpty.noClassData')),
    };
  }
  // 以下两支都是「还在拉取」：超时才补「重试」（起点只记一次，sub / note 各调一次本函数不会重置它）
  const act = stalledRetry();
  if (!run.mode) {
    return {
      sub: t('arena.refEmpty.loadingSub'),
      note: () => mkNote('info', t('arena.refEmpty.autoMode'), act),
    };
  }
  return {
    sub: t('arena.refEmpty.loadingSub'),
    note: () => mkNote('info', t('arena.refEmpty.loading'), act),
  };
}

/** 进行中 run：可折叠高胜率选牌参考 */
function mkArenaRefPanel(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-ref' + (arenaRefCollapsed ? ' collapsed' : '');

  const head = document.createElement('button');
  head.type = 'button';
  head.className = 'arena-ref-head';
  head.dataset.focusKey = 'arena:ref';
  head.setAttribute('aria-expanded', String(!arenaRefCollapsed));
  const title = document.createElement('span');
  title.className = 'arena-ref-title';
  // 折叠箭头用图标，不用 ▸ / ▾ 字符（§2.4）
  title.append(mkIcon(arenaRefCollapsed ? 'i-chevron-right' : 'i-chevron-down', 'ic sm'));
  const titleText = document.createElement('span');
  titleText.textContent = t('arena.refTitle');
  title.append(titleText);
  const sub = document.createElement('span');
  sub.className = 'arena-ref-sub';
  const statsMode =
    run.statsMode === 'underground'
      ? tOr('arena.mode.underground', 'Underground')
      : tOr('arena.mode.normal', 'Arena');
  sub.textContent = run.refCards?.length
    ? `${fmt('arena.refSub', { klass: arenaRefKlassLabel(run) })} · ${statsMode}`
    : arenaRefEmptyReason(run).sub;
  head.append(title, sub);
  head.addEventListener('click', () => {
    arenaRefCollapsed = !arenaRefCollapsed;
    renderArena();
  });
  wrap.append(head);

  const body = document.createElement('div');
  body.className = 'arena-ref-body';
  const cards = run.refCards;
  if (!cards || !cards.length) {
    body.append(arenaRefEmptyReason(run).note());
  } else {
    clearArenaRefLoading(run.id);
    // IR2-G-24：模式还没定时，宿主按普通竞技场统计回落——注明口径与「首局后自动校正」
    if (!run.mode) body.append(mkNote('info', t('arena.ref.autoModeNote')));
    const list = document.createElement('div');
    list.className = 'deck-list arena-picks arena-ref-list';
    // ≤30 行（§5.6）：参考列表只是旁证，不做无限长表
    for (const p of cards.slice(0, 30)) {
      const wrLabel = p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr');
      const row = ui.mkDeckRow({
        cost: p.cost,
        name: p.name || p.cardId,
        right: '',
        pct: fmt('cloud.wr', { n: Math.round(p.wr) }),
        pctClass: `${wrTone(p.wr)} shape ${wrShapeClass(p.wr)}`,
        cardId: p.cardId,
      });
      const kv: [string, string][] = [[wrLabel, fmt('cloud.wr', { n: Math.round(p.wr) })]];
      // 参考榜原先页面上只有一个胜率百分比，样本与选取率全压在 tooltip 里：
      // 鼠标不悬停就判断不了这个胜率可不可信。改成与候选行一致的两行形态，
      // 下行给带标签的 mini stat（U9）。
      const stats: HTMLElement[] = [];
      if (p.n > 0 && Number.isFinite(p.n)) {
        kv.push([t('arena.sampleLabel'), String(p.n)]);
        stats.push(mkOfferStat(t('arena.sampleLabel'), compactCount(p.n)));
      }
      if (p.pickRate != null && Number.isFinite(p.pickRate)) {
        kv.push([t('arena.refPickRate'), fmt('cloud.wr', { n: Math.round(p.pickRate) })]);
        stats.push(
          mkOfferStat(t('arena.refPickRate'), fmt('cloud.wr', { n: Math.round(p.pickRate) })),
        );
      }
      if (p.offeredN > 0 && Number.isFinite(p.offeredN)) {
        kv.push([t('arena.offeredLabel'), String(p.offeredN)]);
        stats.push(mkOfferStat(t('arena.offeredLabel'), compactCount(p.offeredN)));
      }
      makeTwoLineRow(row, [], stats);
      setTipKv(row, kv, p.name || p.cardId);
      list.append(row);
    }
    body.append(list);
  }
  wrap.append(body);
  return wrap;
}

export function renderArena(): void {
  const state = liveState();
  if (!state) return;
  // 切片是 src/shared/fpSlices 的纯函数：赛季摘要整体进指纹（R-20），失败态进指纹（R-06）
  const fp = contentFp({
    panel: arenaPanelSlice({
      lang: state.lang,
      rev: arenaRev,
      showAll: arenaShowAll,
      refCollapsed: arenaRefCollapsed,
      offer: state.hs.arenaOffer,
      memoryReaderEnabled: state.settings.memoryReaderEnabled,
      cloudStatsEnabled: state.settings.cloudStatsEnabled,
      classLadder: state.cloud?.arenaClasses,
      season: state.hs.arenaSeason,
      loadError: arenaLoadError,
      redraft: state.hs.arenaRedraft,
    }),
    // 参考榜空态按原因分文案（IR-H2-09）：云端降级翻转也要重画
    cloudDegraded: !!state.cloud?.degraded,
    // 历史轮次的展开集（IR2-E-40）
    expanded: [...expandedArenaRuns].sort().join(','),
    // 参考榜「拉取中」超时的轮次（IR2-E-39 r8）：到点要重画出「重试」
    refStalled: [...arenaRefStalled].sort().join(','),
  });
  if (fp === lastArenaFp) return;
  lastArenaFp = fp;
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const contentScroll = ui.$('#content').scrollTop;
  // 竞技场列表可达数千行卡牌：tile 背景懒加载（P2-15c）；作用域槽位 try/finally 保证出口恢复（R-08）
  arenaTiles.reset();
  bindArenaRetry();
  // 整块重建保住键盘焦点（D1-07）：折叠头 / 模式下拉按 data-focus-key 找回
  const list = document.getElementById('arena-list');
  const rebuild = (): void => withTileLoader(arenaTiles, () => renderArenaContent(state));
  if (list) preserveFocus(list, rebuild);
  else rebuild();
  restoreScrollTop(ui.$('#content'), contentScroll);
  ui.reconcileMainCardPop();
}

/**
 * 右栏三个 host（§5.6 两列 8/4）都要每轮清空，缺 host 的旧壳退回主列表，内容不丢（铁律 5）。
 */
function sideHost(id: string, fallback: HTMLElement): HTMLElement {
  const el = document.getElementById(id);
  if (!el) return fallback;
  el.innerHTML = '';
  return el;
}

type ArenaSeasonVM = NonNullable<AppState['hs']['arenaSeason']>;

/**
 * 赛季摘要（§5.6，D-15）：普通（5 胜 2 负）与地下（12 胜 3 负）分列，各一行四格——
 * 场均胜场与高胜口径两种赛制不可混算（普通满胜 5，地下 10+ 才够得着）。
 * 旧宿主没给分列时退回合并的一行。
 */
function mkArenaSeasonSummary(season: ArenaSeasonVM): HTMLElement {
  const modes = (['normal', 'underground'] as const).filter((m) => season[m]?.games);
  if (!modes.length) return mkArenaSeasonMetrics(season);
  const box = document.createElement('div');
  box.className = 'arena-season-modes';
  for (const mode of modes) {
    const part = season[mode]!;
    const head = document.createElement('div');
    head.className = 'arena-season-mode t-3';
    head.textContent = t(
      mode === 'normal' ? 'arena.seasonMode.normal' : 'arena.seasonMode.underground',
    );
    box.append(head, mkArenaSeasonMetrics(part, mode));
  }
  return box;
}

/** 赛季摘要四格 `.metric.mini`（§5.6）：本季场次 / W-L / 场均胜 / 高胜（普通 = 满 5 胜，地下 = 10+） */
function mkArenaSeasonMetrics(
  season: Pick<ArenaSeasonVM, 'games' | 'wins' | 'losses' | 'avgWins' | 'highWins'> & {
    avgScore?: number;
  },
  mode?: 'normal' | 'underground',
): HTMLElement {
  const bar = document.createElement('div');
  bar.className = 'arena-season metric-row';
  const games = mkMetric(t('arena.seasonGamesLabel'), String(season.games));
  setTip(games, fmtPlural('arena.seasonGames', season.games));
  const record = mkMetric(
    t('nav.matches'),
    fmt('arena.record', { w: season.wins, l: season.losses }),
  );
  const avg = mkMetric(
    t('arena.seasonAvgWinsLabel'),
    season.avgWins != null ? String(season.avgWins) : '',
    season.avgScore != null ? fmt('arena.seasonAvgScore', { n: season.avgScore }) : undefined,
  );
  if (season.avgWins != null) setTip(avg, fmtPlural('arena.seasonAvgWins', season.avgWins));
  const perfect = mode === 'normal';
  const high = mkMetric(
    t(perfect ? 'arena.seasonPerfectLabel' : 'arena.seasonHighWinsLabel'),
    season.highWins ? String(season.highWins) : '',
  );
  if (season.highWins) {
    setTip(
      high,
      fmt(perfect ? 'arena.seasonPerfect' : 'arena.seasonHighWins', { n: season.highWins }),
    );
  }
  bar.append(games, record, avg, high);
  return bar;
}

/** 职业梯队一行（§5.6）：名次 + 20px 职业 tile + 职业名 + 胜率（wrTone + 形状）+ 100px 细条 */
function mkLadderRow(
  i: number,
  row: { playerClass: string; games: number; wins: number; wr: number },
): HTMLElement {
  const klassKey = row.playerClass.toUpperCase();
  const klass = tEnum('class', klassKey);
  const line = document.createElement('div');
  line.className = 'row arena-ladder-row';
  const rank = document.createElement('span');
  rank.className = 't-3 arena-ladder-rank';
  rank.textContent = String(i + 1);
  const name = document.createElement('span');
  name.className = 'arena-ladder-name';
  name.textContent = klass;
  const wr = document.createElement('span');
  wr.className = `shape ${wrShapeClass(row.wr)} ${wrTone(row.wr)} arena-ladder-wr`;
  wr.textContent = fmt('cloud.wr', { n: row.wr.toFixed(1) });
  const track = document.createElement('span');
  track.className = 'bar-track arena-ladder-track';
  const fill = document.createElement('span');
  // 配色跟着 wrTone 类走（main.css 的 .bar-fill.wr-*），这里只剩「多长」这一个动态量
  fill.className = `bar-fill ${wrTone(row.wr)} arena-ladder-fill`;
  fill.style.width = `${Math.max(0, Math.min(100, row.wr))}%`;
  track.append(fill);
  line.append(rank, mkKlassTile(klassKey, 'md'), name, wr, track);
  setTipKv(
    line,
    [
      [t('matches.metric.winrate'), fmt('cloud.wr', { n: row.wr.toFixed(1) })],
      [t('matches.metric.games'), String(row.games)],
      [t('matches.filter.won'), String(row.wins)],
    ],
    klass,
  );
  return line;
}

/**
 * 「选牌 N 张」标题：进行中的轮次是普通小标题；已结束的轮次是展开 / 收起开关（IR2-E-40），
 * 带 `data-focus-key`，整块重建后 preserveFocus 能把键盘焦点找回来。
 */
function mkArenaPicksTitle(run: ArenaRunVM, collapsible: boolean, expanded: boolean): HTMLElement {
  const text = fmt('arena.picks', { n: arenaRunDisplayCount(run) });
  if (!collapsible) {
    const title = document.createElement('div');
    title.className = 'arena-picks-title';
    title.textContent = text;
    return title;
  }
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'arena-picks-title arena-picks-toggle';
  btn.dataset.focusKey = `arena:picks:${run.id}`;
  btn.setAttribute('aria-expanded', String(expanded));
  btn.append(mkIcon(expanded ? 'i-chevron-down' : 'i-chevron-right', 'ic sm'));
  const label = document.createElement('span');
  label.textContent = text;
  btn.append(label);
  btn.addEventListener('click', () => toggleArenaRunPicks(run.id));
  return btn;
}

function renderArenaContent(state: AppState): void {
  const list = document.getElementById('arena-list');
  if (!list) return;
  const empty = document.getElementById('arena-empty');
  const emptyErr = document.getElementById('arena-empty-err');
  const legend = document.getElementById('arena-legend');
  list.innerHTML = '';
  const season = state.hs.arenaSeason;
  // 赛季窗口由宿主定：get-arena-runs 的载荷已按 hs.arenaSeason 的同一个起点筛过（R-27）；
  // 渲染层不再对它再筛一遍（C1-11），起点变了 maybeRefetchArena 会重新拉取
  const visible = arenaCache;
  const has = visible.length > 0;
  // 两份空态壳按加载结果切换（§5.6）：有缓存时失败只在列表顶上挂一行 `.note.err`，不吞列表
  empty?.classList.toggle('hidden', has || arenaLoadError);
  emptyErr?.classList.toggle('hidden', !arenaLoadError || has);
  legend?.classList.toggle('hidden', !has);
  if (arenaLoadError && has) {
    list.append(
      mkNote('err', t('arena.loadFailed'), {
        label: t('act.retry'),
        onClick: () => void maybeRefetchArena(true),
      }),
    );
  }

  // 赛季摘要单源：主进程随 get-arena-runs 计算并经 state.hs.arenaSeason 下发（R-12）
  const seasonHost = sideHost('arena-season-host', list);
  if (season && season.games > 0) seasonHost.append(mkArenaSeasonSummary(season));

  const ladderHost = sideHost('arena-class-ladder-host', list);
  const ladders = state.cloud?.arenaClasses;
  if (ladders && (ladders.underground?.length || ladders.normal?.length)) {
    const mkLadder = (
      titleKey: string,
      rows: { playerClass: string; games: number; wins: number; wr: number }[] | undefined,
    ) => {
      if (!rows?.length) return;
      const box = document.createElement('div');
      box.className = 'arena-class-ladder';
      const h = document.createElement('h3');
      h.textContent = `${t('arena.classLadder')} · ${t(titleKey)}`;
      box.append(h);
      rows.slice(0, 12).forEach((row, i) => box.append(mkLadderRow(i, row)));
      ladderHost.append(box);
    };
    mkLadder('arena.classLadderUg', ladders.underground);
    mkLadder('arena.classLadderNormal', ladders.normal);
  }

  // 「高胜场次」与 season.highWins 同门槛（按赛制：普通满 5 胜、地下 10 胜以上，C1-11）
  const high = arenaHighWinRuns(visible).sort(
    (a, b) => b.wins - a.wins || (b.score ?? 0) - (a.score ?? 0),
  );
  const highHost = sideHost('arena-high-wins-host', list);
  if (high.length) {
    const wrap = document.createElement('div');
    wrap.className = 'arena-high-wins';
    const hi = document.createElement('div');
    hi.className = 'arena-season';
    hi.textContent = fmtPlural('arena.highWinList', high.length);
    wrap.append(hi);
    for (const run of high) {
      const row = document.createElement('button');
      row.type = 'button';
      row.className = 'arena-high-win-row';
      row.textContent = [
        fmtTime(run.startTs),
        run.heroName || run.heroCardId || t('arena.hero'),
        fmt('arena.record', { w: run.wins, l: run.losses }),
        run.score != null ? fmt('arena.runScore', { n: run.score.toFixed(1) }) : '',
      ]
        .filter(Boolean)
        .join(' · ');
      row.addEventListener('click', () => {
        // 历史轮次默认折叠（IR2-E-40）：点高胜条目顺带把那一轮的选牌展开
        const wasExpanded = expandedArenaRuns.has(run.id);
        expandedArenaRuns.add(run.id);
        const target = list.querySelector(`[data-run-id="${CSS.escape(run.id)}"]`);
        if (target && wasExpanded) {
          // 已渲染行：直接跳转，不改 arenaShowAll（改了不重渲染会让指纹与 DOM 脱节，R-19）
          target.scrollIntoView({ block: 'nearest' });
          return;
        }
        // 展开集进指纹，renderArena 必然重建；不在列表里才需要放开 50 条上限
        if (!target) arenaShowAll = true;
        renderArena();
        list.querySelector(`[data-run-id="${CSS.escape(run.id)}"]`)?.scrollIntoView({
          block: 'nearest',
        });
      });
      wrap.append(row);
    }
    highHost.append(wrap);
  }

  // 列表很长时默认只渲染前 N 条，减轻 DOM 压力
  const runs =
    arenaShowAll || visible.length <= ARENA_LIST_LIMIT
      ? visible
      : visible.slice(0, ARENA_LIST_LIMIT);

  for (const run of runs) {
    const card = document.createElement('div');
    card.className = 'card arena-run' + (run.done ? '' : ' in-progress');
    card.dataset.runId = run.id;

    const head = document.createElement('div');
    head.className = 'arena-run-head';
    const time = document.createElement('div');
    time.className = 'arena-run-time';
    time.textContent = fmtTime(run.startTs);
    const hero = document.createElement('div');
    hero.className = 'arena-run-hero';
    const heroTile = document.createElement('span');
    heroTile.className = 'arena-run-hero-tile';
    heroTile.setAttribute('aria-hidden', 'true');
    heroTile.append(mkIcon('i-arena'));
    if (run.heroCardId) {
      const art = document.createElement('img');
      art.alt = '';
      bindImgSrcFallback(art, cardArtTileUrls(run.heroCardId), () => art.remove());
      heroTile.append(art);
    }
    const heroName = document.createElement('span');
    heroName.className = 'arena-run-hero-name';
    heroName.textContent = run.heroName || run.heroCardId || t('arena.hero'); // arenaHeroLabel
    hero.append(heroTile, heroName);
    setTip(hero, heroName.textContent);
    const rec = document.createElement('div');
    rec.className = 'arena-run-record';
    // W-L 胶囊（§5.6，D-15）：按赛制判色——普通满 5 胜 ok / 结束且 ≤1 胜 err，
    // 地下 ≥7 胜 ok / 结束且 ≤3 胜 err；套分跟在后面
    const recPill = document.createElement('span');
    const tone = arenaRecordTone(arenaRunFormat(run), run.wins, !!run.done);
    recPill.className = `pill${tone ? ` ${tone}` : ''}`;
    recPill.textContent = fmt('arena.record', { w: run.wins, l: run.losses });
    rec.append(recPill);
    if (run.score != null) {
      const score = document.createElement('span');
      score.textContent = ` ${fmt('arena.runScore', { n: run.score.toFixed(1) })}`;
      rec.append(score);
    }
    if (!run.done) {
      const badge = document.createElement('span');
      badge.className = 'arena-run-badge';
      badge.textContent = t('arena.inProgress');
      head.append(time, hero, rec, badge);
    } else {
      head.append(time, hero, rec);
    }
    // 地下竞技场重抽进行中：追加醒目徽章（复用 arena-run-badge 底样式）
    if (run.redrafting) {
      const redraft = document.createElement('span');
      redraft.className = 'arena-run-badge redraft';
      redraft.textContent = tOr('arena.redrafting', 'Redrafting');
      head.append(redraft);
    }
    card.append(head);

    if (!run.done) {
      card.append(mkArenaDraftMeta(run), mkArenaOfferPanel(run));
      // 地下竞技场重抽中：整副排序 + 「可考虑替换」（WP-4D，F1-06 b），挂在所属轮次上
      const redraft = state.hs.arenaRedraft;
      if (redraft && redraft.runId === run.id && redraft.cards.length) {
        card.append(mkArenaRedraftPanel(redraft));
      }
      card.append(mkArenaRefPanel(run));
    }

    // 已结束的轮次默认只剩头行摘要，「选牌 N 张」是展开 / 收起开关（IR2-E-40）
    const collapsible = !!run.done;
    const expanded = !collapsible || expandedArenaRuns.has(run.id);
    card.append(mkArenaPicksTitle(run, collapsible, expanded));
    if (!expanded) {
      list.append(card);
      continue;
    }

    if (!run.picks.length) {
      card.append(mkNote('unknown', t('arena.noPicks')));
      list.append(card);
      continue;
    }

    const picks = document.createElement('div');
    picks.className = 'deck-list arena-picks';
    for (const p of run.picks) {
      let pctClass = '';
      let pct = '';
      if (p.wr != null && Number.isFinite(p.wr)) {
        pct = fmt('cloud.wr', { n: Math.round(p.wr) });
        pctClass = `${wrTone(p.wr)} shape ${wrShapeClass(p.wr)}`;
      }
      const row = ui.mkDeckRow({
        cost: p.cost,
        name: p.name || p.cardId,
        // 选牌格只写评分数字，「评分」二字进悬停键值表（IR2-E-32：1280 宽英文两列时「Score 48.0」占 78px，
        // 26 张卡名被截 11 张；只写数字约省 40px，卡名列从 154px 放宽到约 194px）
        right: p.rankScore != null ? p.rankScore.toFixed(1) : '',
        pct,
        pctClass,
        cardId: p.cardId,
        // IR2-E-19：选牌行宝石按稀有度着色（宿主逐抓评分行带 rarity），与卡组页 / 悬浮层同类行一致
        rarity: p.rarity,
      });
      row.classList.add('hm-cardrow');
      // 原先挤在一个 title 里的十二段说明改键值表（§5.6）；右侧只剩数字后，有评分无胜率的行也要有悬停说明
      const kv: [string, string][] = [];
      if (p.wr != null) {
        kv.push([
          p.wrKind === 'deck' ? t('arena.refDeckWr') : t('arena.refDrawnWr'),
          fmt('cloud.wr', { n: Math.round(p.wr) }),
        ]);
        // 样本量：宿主的每抓评分序列化自 ArenaOfferCard，只有 n（C2-07）
        if (p.n != null && p.n > 0) kv.push([t('arena.sampleLabel'), String(Math.round(p.n))]);
      }
      if (p.rankScore != null) kv.push([t('arena.scoreLabel'), p.rankScore.toFixed(1)]);
      if (p.wr != null) {
        if (p.deckAdj) kv.push([t('arena.deckAdjLabel'), String(p.deckAdj)]);
        if (p.synergies?.length) {
          kv.push([
            t('arena.tribeLabel'),
            p.synergies.map((s) => tOr(arenaSynergyI18nKey(s), s)).join(', '),
          ]);
        }
      }
      if (kv.length) setTipKv(row, kv, p.name || p.cardId);
      picks.append(row);
    }
    card.append(picks);
    appendArenaSideboards(card, run);
    list.append(card);
  }

  syncArenaMoreButton(visible.length);
}

/**
 * 备牌区（IR2-I-08）：开局码里随主人带进对局的牌（E.T.C. 的乐队、奇利亚斯的模块、贝阿特丽克丝的并入随从、
 * 下水道之王的违禁野兽）。此前开局码的备牌区整段丢弃，竞技场页牌表比悬浮层记牌少这几张。
 *
 * 用户裁决：「组卡时并入牌库」类（带 `mergeCopies`，贝阿特丽克丝 ×10）宿主已按份数并进上方牌表
 * （`picks`，与悬浮层记牌同口径），这里不再重复列卡，只写一行出处说明（主人 · 牌 × 并入张数），
 * 免得牌表里平白多出十张同名随从却看不出来由；其余类型不进牌库，按主人分组、每组一个小标题列出。
 */
function appendArenaSideboards(card: HTMLElement, run: ArenaRunVM): void {
  const entries = run.sideboards ?? [];
  if (!entries.length) return;
  const separate = entries.filter((e) => !e.mergeCopies);
  const owners = [...new Set(separate.map((e) => e.ownerCardId))];
  for (const owner of owners) {
    const group = separate.filter((e) => e.ownerCardId === owner);
    const title = document.createElement('div');
    title.className = 'arena-picks-title arena-sideboard-title';
    title.textContent = fmt('arena.sideboard', { owner: group[0]!.ownerName || owner });
    const rows = document.createElement('div');
    rows.className = 'deck-list arena-picks arena-sideboard';
    for (const e of group) {
      const row = ui.mkDeckRow({
        cost: e.cost,
        name: e.count > 1 ? `${e.name || e.cardId} ×${e.count}` : e.name || e.cardId,
        right: '',
        pct: '',
        pctClass: '',
        cardId: e.cardId,
      });
      row.classList.add('hm-cardrow');
      rows.append(row);
    }
    card.append(title, rows);
  }
  for (const e of entries) {
    if (!e.mergeCopies) continue;
    const note = mkNote(
      'info',
      fmt('arena.sideboardMerge', {
        owner: e.ownerName || e.ownerCardId,
        name: e.name || e.cardId,
        n: e.count * e.mergeCopies,
      }),
    );
    note.classList.add('arena-sideboard-merge');
    card.append(note);
  }
}

/** 「加载更早轮次」（§5.6，与战绩页 `#btn-matches-more` 同构）：>50 轮才出场，点击进 loading 态 */
function syncArenaMoreButton(visibleLen: number): void {
  const more = document.getElementById('btn-arena-more') as HTMLButtonElement | null;
  if (!more) return;
  const show = !arenaShowAll && visibleLen > ARENA_LIST_LIMIT;
  more.classList.toggle('hidden', !show);
  if (more.dataset.bound) return;
  more.dataset.bound = '1';
  more.addEventListener('click', () => {
    setButtonLoading(more, true);
    arenaShowAll = true;
    // 指纹里带 showAll，renderArena 必然重建；loading 态在重建后由 syncArenaMoreButton 收尾
    renderArena();
    setButtonLoading(more, false);
  });
}

/** 失败空态的「重试」（`#btn-arena-retry`）：只绑一次，进 loading 态、结果走 toast */
function bindArenaRetry(): void {
  const btn = document.getElementById('btn-arena-retry') as HTMLButtonElement | null;
  if (!btn || btn.dataset.bound) return;
  btn.dataset.bound = '1';
  onAsync(btn, 'click', async () => {
    setButtonLoading(btn, true);
    try {
      await maybeRefetchArena(true);
      if (arenaLoadError) toast('err', t('arena.loadFailed'));
    } finally {
      setButtonLoading(btn, false);
    }
  });
}

/**
 * 拉取竞技场轮次（R-06）：请求序号丢弃乱序旧响应；失败不再让 arenaLoaded 恒 false，
 * 而是保留上次缓存、标记失败态并照常渲染（页面显示失败提示），下次 state 变化 / 切回本页重试。
 */
export async function maybeRefetchArena(force = false): Promise<void> {
  const state = liveState();
  if (!state) return;
  // 赛季起点进键：载荷按它筛（C1-11），补丁日起点一变就得重拉，否则上个补丁的轮次会挂着
  const key = `${state.game.inGame}|${state.game.result ?? ''}|${getMatchesCache().length}|${state.hs.arenaSeason?.startTs ?? 0}`;
  if (!force && key === arenaKey && arenaLoaded && !arenaLoadError) return;
  arenaKey = key;
  const seq = ++arenaFetchSeq;
  try {
    const runs = await ui.api.getArenaRuns();
    if (seq !== arenaFetchSeq) return;
    arenaCache = runs;
    arenaLoadError = false;
  } catch {
    if (seq !== arenaFetchSeq) return;
    arenaLoadError = true;
    // 允许下一次 maybeRefetchArena（非 force）重试
    arenaKey = '';
  }
  arenaRev++;
  arenaLoaded = true;
  renderArena();
}

export function scheduleArenaRefetch(): void {
  if (arenaRefetchTimer != null) window.clearTimeout(arenaRefetchTimer);
  arenaRefetchTimer = window.setTimeout(() => {
    arenaRefetchTimer = null;
    if (document.querySelector('#tab-arena.active')) void maybeRefetchArena(true);
    else arenaLoaded = false;
  }, 150);
}

/* ---------- 设置页 ---------- */
