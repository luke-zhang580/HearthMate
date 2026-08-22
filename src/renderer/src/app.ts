import { initSharedState } from './shared/context.js';
import { t, fmt, tOr, fmtOr, tEnumOr, displayDeckName } from './shared/i18n.js';
import { contentFp as contentFpWith, makeRenderScheduler } from './shared/schedule.js';
import {
  preserveScrollTop,
  restoreScrollTop,
  makeTileLazyLoader,
  type TileLazyLoader,
} from './shared/dom.js';
import {
  buildCardRow,
  buildUnknownRow,
  type CardRowOpts,
  type CardRowStyle,
} from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';

let state: AppState | null = null;
// 共享模块（i18n / 卡行 / 弹层）经此闭包读取本窗口最新 state
initSharedState(() => state);

/** 本窗口由 preload.ts 注入，暴露面为 MainApi（一次性收窄，见 types.d.ts Window.api） */
const api = window.api as MainApi;
let matchesCache: MatchRecord[] = [];
let matchesTotal = 0;
let matchesDisplayLimit = 200;
let matchesSummary: MatchSummary | null = null;
let matchesSummaryKey = '';
let matchesSummarySeq = 0;
let matchesSummaryRetryTimer: number | null = null;
let matchesSummaryRetryDelayMs = 1000;
let matchesKey = '';
let matchesLoaded = false;
let matchesLastResult = '';
let matchesLastRequestedStreamerMode: boolean | null = null;
let matchesCacheStreamerMode: boolean | null = null;
/** 战绩请求序号：主播模式切换或状态突发时丢弃乱序旧响应。 */
let matchesFetchSeq = 0;
let matchesRetryTimer: number | null = null;
let matchesRetryDelayMs = 1000;
/** 战绩表展开中的稳定记录键（sourceKey；旧记录回退 ts）。 */
const expandedMatchKeys = new Set<string>();
let deckLibCache: SavedDeck[] = [];
let deckLibLoaded = false;
let editingDeckId: string | null = null;
/** 卡组库中已展开分析面板的卡组 id */
const expandedAnalyzeIds = new Set<string>();
/** 卡组码 → 分析结果缓存（避免 render 重复 IPC） */
const deckAnalysisCache = new Map<string, DeckAnalysis | null>();
let arenaCache: ArenaRunVM[] = [];
let arenaKey = '';
let arenaLoaded = false;
let arenaRefetchTimer: number | null = null;
/** 竞技场列表折叠：默认只渲染前 50 条，点「显示更多」后展开 */
let arenaShowAll = false;
const ARENA_LIST_LIMIT = 50; // 与 arenaPickScore.ARENA_LIST_LIMIT 同口径
/** 高胜率参考区块折叠（内存即可；render 重建时保留） */
let arenaRefCollapsed = false;

/* ---------- OBS 浏览器源地址（拉取式） ---------- */
/** getHttpOverlayUrl 拉取结果缓存；服务未就绪/失败时为 null */
let httpOverlayUrl: string | null = null;
/** 上次拉取时的条件键（开关/就绪/端口）；变化才重新拉取 */
let httpOverlayUrlKey = '';
/** 拉取序号：丢弃乱序返回的旧结果 */
let httpOverlayUrlSeq = 0;

/** 与 httpOverlay.maskedHttpOverlayUrl 同口径（renderer 不能 import main） */
function maskedHttpOverlayUrl(url: string): string {
  try {
    const parsed = new URL(url);
    const token = parsed.searchParams.get('token') ?? '';
    if (token) parsed.searchParams.set('token', `••••••${token.slice(-6)}`);
    return parsed.toString();
  } catch {
    return '••••••';
  }
}

/** 开关/端口/就绪态变化时经 IPC 重新拉取浏览器源地址（失败显示空） */
function maybeRefetchHttpOverlayUrl(): void {
  if (!state) return;
  const ready = !!state.settings.httpOverlayEnabled && !!state.hs.httpOverlayReady;
  const key = `${ready ? 1 : 0}|${state.settings.httpOverlayPort ?? 0}`;
  if (key === httpOverlayUrlKey) return;
  httpOverlayUrlKey = key;
  const seq = ++httpOverlayUrlSeq;
  // 与 overlay 的 simulateBgBattle 同款防御：主进程/preload 版本尚未同步时不抛错
  if (!ready || !api.getHttpOverlayUrl) {
    httpOverlayUrl = null;
    return;
  }
  void api
    .getHttpOverlayUrl()
    .then((url) => {
      if (seq !== httpOverlayUrlSeq) return;
      httpOverlayUrl = url;
      scheduleRender();
    })
    .catch(() => {
      if (seq !== httpOverlayUrlSeq) return;
      httpOverlayUrl = null;
      scheduleRender();
    });
}

/* ---------- 增量渲染基础设施（对齐悬浮层 lastContentFp / scheduleRender 思路） ---------- */
/** 各模块上次 DOM 重建的内容指纹；相同则跳过重建。deckValue 为卡组页数值级指纹（P2-15b） */
const lastFp = {
  status: '',
  deck: '',
  deckValue: '',
  settings: '',
  matches: '',
  deckLib: '',
  arena: '',
};
/** 战绩缓存拉取版本号：整表 JSON 不进指纹，重新拉取处自增 */
let matchesRev = 0;
/** 竞技场缓存拉取版本号 */
let arenaRev = 0;
/** 卡组库编辑草稿：重建时回填未保存的 name/tags/notes，避免被旧值覆盖 */
let deckEditDraft: { id: string; name: string; tags: string; notes: string } | null = null;

/** 与 overlayCounters.contentFingerprint 同口径；失败用 Date.now 令该块重绘（宁可多渲染一次） */
function contentFp(slice: unknown): string {
  return contentFpWith(slice, () => `err:${Date.now()}`);
}

/** 焦点是否在战绩笔记 textarea 内（编辑中跳过整表重建） */
function matchNoteEditing(): boolean {
  const ae = document.activeElement;
  return ae instanceof HTMLTextAreaElement && ae.classList.contains('match-note');
}

/** 焦点是否在卡组库编辑表单的输入框内（按钮除外：保存/收起后需要重建） */
function deckLibEditFocused(): boolean {
  const ae = document.activeElement;
  return (
    (ae instanceof HTMLInputElement || ae instanceof HTMLTextAreaElement) &&
    !!ae.closest('.decklib-edit-form')
  );
}

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;

/** 带前缀的枚举翻译（class.MAGE / gt.GT_RANKED / scene.HUB），缺失时显示原文 */
/** 与 overlayCounters.i18nEnumValue 同口径（缺 raw 回退 misc.unknown，与 overlay 空串不同） */
function tEnum(prefix: string, raw?: string): string {
  return tEnumOr(prefix, raw, t('misc.unknown'));
}

/** 场景显示：locale 无 scene.X 键时回退「未知场景（{raw}）」而非裸英文枚举（与 overlayCounters.sceneI18nKey 同口径） */
function sceneLabel(raw?: string): string {
  if (!raw) return t('misc.unknown');
  return state?.i18n[`scene.${raw}`] ?? fmtOr('scene.unknown', 'Unknown scene ({raw})', { raw });
}

/** 短时间：月/日 时:分（选项与 overlayCounters.FMT_TIME_OPTS 同口径） */
function fmtTime(ts: number): string {
  return new Date(ts).toLocaleString(state?.lang ?? 'zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

/** mm:ss，满小时 hh:mm:ss；分钟也补零（与 overlayCounters.formatPaddedMmSs 同口径） */
function fmtDuration(sec: number): string {
  const n = Math.max(0, Math.floor(sec));
  const h = Math.floor(n / 3600);
  const m = Math.floor((n % 3600) / 60);
  const s = n % 60;
  if (h > 0) {
    return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  }
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

/** 竞技场/胜率色阶（与 arenaPickScore.arenaOfferWrTone 同口径）：≥56 绿 / ≥45 中性 / 其余红 */
function wrTone(wr: number): 'wr-high' | 'wr-mid' | 'wr-low' {
  if (wr >= 56) return 'wr-high';
  if (wr < 45) return 'wr-low';
  return 'wr-mid';
}

function applyI18n(): void {
  document.title = t('app.title');
  document.querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n!);
  });
  document
    .querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-i18n-placeholder]')
    .forEach((el) => {
      el.placeholder = t(el.dataset.i18nPlaceholder!);
    });
  refreshCounterModesLabels();
  fillBuilderHeroSelect();
}

/** 与 specialCounters.SPECIAL_COUNTER_IDS 同口径 */
const COUNTER_MODE_IDS = [
  'fatigue',
  'died',
  'drawn',
  'played',
  'atk',
  'schools',
  'corpses',
  'corpsesSpent',
  'excavate',
  'dragons',
  'maxResources',
  'overload',
  'spells',
  'elementals',
  'heroPower',
  'menagerie',
  'classPlayed',
  'cthun',
  'jade',
  'galakrond',
  'cthunShattered',
  'pogo',
  'watchPost',
  'libram',
  'relic',
  'abyssalCurse',
  'imbue',
  'starship',
  'secrets',
  'holy',
  'starshipPieces',
] as const;

/** 与 specialCounters.isSpecialCounterId 同口径（dataset 回读时收窄为已知计数器 id） */
function isCounterModeId(id: string): id is SpecialCounterId {
  return (COUNTER_MODE_IDS as readonly string[]).includes(id);
}

function visSelect(id: SpecialCounterId, side: 'mine' | 'opp', value: string): HTMLSelectElement {
  const sel = document.createElement('select');
  sel.dataset.counterId = id;
  sel.dataset.counterSide = side;
  for (const vis of ['auto', 'always', 'never'] as const) {
    const opt = document.createElement('option');
    opt.value = vis;
    opt.textContent = t(`settings.counter.${vis}`);
    sel.append(opt);
  }
  sel.value = value === 'always' || value === 'never' ? value : 'auto'; // counterVisSelectValue
  sel.addEventListener('change', () => {
    // 主进程 counterModes 为全键 Record：以当前值为底，重建全表后改写单格
    const cur: Partial<CounterModes> = state?.settings.counterModes ?? {};
    const next = {} as CounterModes;
    for (const cid of COUNTER_MODE_IDS) {
      next[cid] = { mine: cur[cid]?.mine ?? 'auto', opp: cur[cid]?.opp ?? 'auto' };
    }
    next[id][side] = sel.value as CounterVis;
    void api.setSetting({ counterModes: next });
  });
  return sel;
}

function ensureCounterModesUi(): void {
  const host = $('#counter-modes');
  if (!host || host.childElementCount > 0) return;
  const head = document.createElement('span');
  head.className = 'cm-head';
  host.append(head, document.createElement('span'), document.createElement('span'));
  for (const id of COUNTER_MODE_IDS) {
    const label = document.createElement('span');
    label.className = 'cm-label';
    label.dataset.counterLabel = id;
    const oppSel = visSelect(id, 'opp', 'auto');
    if (id === 'drawn') oppSel.disabled = true;
    host.append(label, visSelect(id, 'mine', 'auto'), oppSel);
  }
}

function refreshCounterModesLabels(): void {
  const host = $('#counter-modes');
  if (!host) return;
  const heads = host.querySelectorAll(
    ':scope > .cm-head, :scope > span:nth-child(2), :scope > span:nth-child(3)',
  );
  if (heads[0]) heads[0].textContent = '';
  if (heads[1]) heads[1].textContent = t('settings.counter.mine');
  if (heads[2]) heads[2].textContent = t('settings.counter.opp');
  host.querySelectorAll<HTMLElement>('[data-counter-label]').forEach((el) => {
    el.textContent = t(`counter.${el.dataset.counterLabel}`);
  });
  host.querySelectorAll('select option').forEach((opt) => {
    opt.textContent = t(`settings.counter.${(opt as HTMLOptionElement).value}`);
  });
}

function syncCounterModesUi(s: AppSettings): void {
  ensureCounterModesUi();
  refreshCounterModesLabels();
  const host = $('#counter-modes');
  if (!host) return;
  host.querySelectorAll<HTMLSelectElement>('select[data-counter-id]').forEach((sel) => {
    const id = sel.dataset.counterId ?? '';
    const side = sel.dataset.counterSide === 'opp' ? 'opp' : 'mine';
    const v = isCounterModeId(id) ? s.counterModes?.[id]?.[side] : undefined;
    sel.value = v === 'always' || v === 'never' ? v : 'auto';
  });
}

/** 与 matchRecord.matchWlOf 同口径 */
function wlOf(recs: MatchRecord[]): {
  w: number;
  l: number;
  tied: number;
  decided: number;
  total: number;
  rate: number;
} {
  const w = recs.filter((m) => m.result === 'WON').length;
  const l = recs.filter((m) => m.result === 'LOST').length;
  const tied = recs.filter((m) => m.result === 'TIED').length;
  const total = recs.length;
  const decided = w + l;
  return { w, l, tied, decided, total, rate: decided ? Math.round((w / decided) * 100) : 0 };
}

/** 与 matchRecord.matchUiRecordKey 同口径（不是 stats.matchRecordKey） */
function matchRecordKey(record: MatchRecord): string {
  return record.recordKey ?? (record.sourceKey ? `source:${record.sourceKey}` : `ts:${record.ts}`);
}

function matchOppNameQuery(): string {
  return ($('#match-filter-opp') as HTMLInputElement | null)?.value.trim() ?? '';
}

function matchOppNameHits(oppName: string | undefined, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  if (!oppName) return false;
  const full = oppName.toLowerCase();
  if (full.includes(q)) return true;
  const nick = full.split('#')[0] ?? '';
  return nick.includes(q);
}

function filteredMatches(): MatchRecord[] {
  const mode = ($('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const klass = ($('#match-filter-class') as HTMLSelectElement | null)?.value ?? '';
  const result = ($('#match-filter-result') as HTMLSelectElement | null)?.value ?? '';
  const format = ($('#match-filter-format') as HTMLSelectElement | null)?.value ?? '';
  const month = ($('#match-filter-month') as HTMLSelectElement | null)?.value ?? '';
  const oppClass = ($('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '';
  const noteQ = ($('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '';
  const coinPlay = ($('#match-filter-coinplay') as HTMLSelectElement | null)?.value ?? '';
  const duration = ($('#match-filter-duration') as HTMLSelectElement | null)?.value ?? '';
  const oppQ = matchOppNameQuery();
  const streamer = !!state?.settings.streamerMode;
  return matchesCache.filter((m) => {
    if (mode && m.gameType !== mode) return false;
    if (klass && m.myClass !== klass) return false;
    if (result && m.result !== result) return false;
    if (format && m.formatType !== format) return false;
    if (month && monthKey(m.ts) !== month) return false;
    if (oppClass && m.oppClass !== oppClass) return false;
    if (noteQ && !(m.note ?? '').toLowerCase().includes(noteQ.toLowerCase())) return false;
    if (coinPlay && m.coinPlay !== coinPlay) return false;
    if (duration) {
      const sec = m.durationSec ?? 0;
      const bucket = sec < 300 ? 'short' : sec <= 900 ? 'mid' : 'long';
      if (bucket !== duration) return false;
    }
    // 主播模式缓存已脱敏，对手名筛只信服务端 get-match-page
    if (!streamer && oppQ && !matchOppNameHits(m.oppName, oppQ)) return false;
    return true;
  });
}

function matchFilterQuery(): {
  gameType: string;
  myClass: string;
  result: string;
  oppName: string;
  formatType: string;
  month: string;
  oppClass: string;
  note: string;
  coinPlay: string;
  duration: string;
} {
  return {
    gameType: ($('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '',
    myClass: ($('#match-filter-class') as HTMLSelectElement | null)?.value ?? '',
    result: ($('#match-filter-result') as HTMLSelectElement | null)?.value ?? '',
    oppName: matchOppNameQuery(),
    formatType: ($('#match-filter-format') as HTMLSelectElement | null)?.value ?? '',
    month: ($('#match-filter-month') as HTMLSelectElement | null)?.value ?? '',
    oppClass: ($('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '',
    note: ($('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '',
    coinPlay: ($('#match-filter-coinplay') as HTMLSelectElement | null)?.value ?? '',
    duration: ($('#match-filter-duration') as HTMLSelectElement | null)?.value ?? '',
  };
}

/** 与 matchRecord.matchFilterKeyOf 同口径 */
function matchFilterKey(): string {
  const query = matchFilterQuery();
  return `${query.gameType}\0${query.myClass}\0${query.result}\0${query.oppName}\0${query.formatType}\0${query.month}\0${query.oppClass}\0${query.note}\0${query.coinPlay}\0${query.duration}`;
}

function cancelMatchSummaryRetry(): void {
  if (matchesSummaryRetryTimer != null) {
    window.clearTimeout(matchesSummaryRetryTimer);
    matchesSummaryRetryTimer = null;
  }
}

function scheduleMatchSummaryRetry(key: string): void {
  if (matchesSummaryRetryTimer != null) return;
  const delay = matchesSummaryRetryDelayMs;
  matchesSummaryRetryTimer = window.setTimeout(() => {
    matchesSummaryRetryTimer = null;
    if (key === matchFilterKey()) void refreshMatchSummary();
  }, delay);
  matchesSummaryRetryDelayMs = Math.min(30_000, delay * 2);
}

async function refreshMatchSummary(): Promise<void> {
  const key = matchFilterKey();
  const seq = ++matchesSummarySeq;
  try {
    const summary = await api.getMatchSummary(matchFilterQuery());
    if (seq !== matchesSummarySeq || key !== matchFilterKey()) return;
    matchesSummary = summary;
    matchesSummaryKey = key;
    cancelMatchSummaryRetry();
    matchesSummaryRetryDelayMs = 1000;
    matchesRev++;
    renderMatches();
    if (deckLibLoaded) renderDeckLib();
  } catch {
    if (seq === matchesSummarySeq && key === matchFilterKey()) {
      // 保留上一份同键有效摘要，瞬时 IPC 失败按筛选键退避重试。
      scheduleMatchSummaryRetry(key);
    }
  }
}

function fillSelect(
  sel: HTMLSelectElement,
  options: { value: string; label: string }[],
  keep: string,
): void {
  const prev = keep || sel.value;
  sel.innerHTML = '';
  for (const o of options) {
    const opt = document.createElement('option');
    opt.value = o.value;
    opt.textContent = o.label;
    sel.append(opt);
  }
  if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
}

function refreshMatchFilters(): void {
  const modeSel = $('#match-filter-mode') as HTMLSelectElement;
  const classSel = $('#match-filter-class') as HTMLSelectElement;
  const modes =
    matchesSummary?.facets.gameTypes ??
    [...new Set(matchesCache.map((m) => m.gameType).filter(Boolean) as string[])].sort();
  const classes =
    matchesSummary?.facets.myClasses ??
    [...new Set(matchesCache.map((m) => m.myClass).filter(Boolean) as string[])].sort();
  fillSelect(
    modeSel,
    [
      { value: '', label: t('matches.filter.all') },
      ...modes.map((v) => ({ value: v, label: tEnum('gt', v) })),
    ],
    modeSel.value,
  );
  fillSelect(
    classSel,
    [
      { value: '', label: t('matches.filter.all') },
      ...classes.map((v) => ({ value: v, label: tEnum('class', v) })),
    ],
    classSel.value,
  );
  // 结果下拉的「全部/胜/负」文案随语言刷新
  const resultSel = $('#match-filter-result') as HTMLSelectElement;
  const cur = resultSel.value;
  resultSel.innerHTML = '';
  for (const [value, key] of [
    ['', 'matches.filter.all'],
    ['WON', 'matches.filter.won'],
    ['LOST', 'matches.filter.lost'],
    ['TIED', 'matches.filter.tied'],
  ] as const) {
    const opt = document.createElement('option');
    opt.value = value;
    opt.textContent = t(key);
    resultSel.append(opt);
  }
  resultSel.value = cur;

  const formatSel = $('#match-filter-format') as HTMLSelectElement | null;
  if (formatSel) {
    const formats =
      matchesSummary?.facets.formatTypes ??
      [
        ...new Set(
          matchesCache
            .map((m) => m.formatType)
            .filter((v): v is string => !!v && v !== 'FT_UNKNOWN'),
        ),
      ].sort();
    fillSelect(
      formatSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...formats.map((v) => ({ value: v, label: tEnum('ft', v) })),
      ],
      formatSel.value,
    );
  }
  const monthSel = $('#match-filter-month') as HTMLSelectElement | null;
  if (monthSel) {
    const months =
      matchesSummary?.facets.months ?? [...new Set(matchesCache.map((m) => monthKey(m.ts)))].sort();
    fillSelect(
      monthSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...months.map((v) => ({ value: v, label: v })),
      ],
      monthSel.value,
    );
  }
  const oppClassSel = $('#match-filter-oppclass') as HTMLSelectElement | null;
  if (oppClassSel) {
    const oppClasses =
      matchesSummary?.facets.oppClasses ??
      [...new Set(matchesCache.map((m) => m.oppClass).filter((v): v is string => !!v))].sort();
    fillSelect(
      oppClassSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...oppClasses.map((v) => ({ value: v, label: tEnum('class', v) })),
      ],
      oppClassSel.value,
    );
  }
  const coinSel = $('#match-filter-coinplay') as HTMLSelectElement | null;
  if (coinSel) {
    const keep = coinSel.value;
    fillSelect(
      coinSel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'play', label: t('matches.filter.play') },
        { value: 'coin', label: t('matches.filter.coin') },
      ],
      keep,
    );
  }
  const durSel = $('#match-filter-duration') as HTMLSelectElement | null;
  if (durSel) {
    const keepDur = durSel.value;
    fillSelect(
      durSel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'short', label: t('matches.filter.durShort') },
        { value: 'mid', label: t('matches.filter.durMid') },
        { value: 'long', label: t('matches.filter.durLong') },
      ],
      keepDur,
    );
  }
}

function renderBarStats(
  container: HTMLElement,
  groups: Map<string, MatchRecord[]>,
  labelOf: (k: string) => string,
): void {
  container.innerHTML = '';
  const entries = [...groups.entries()].sort((a, b) => b[1].length - a[1].length);
  if (!entries.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    container.append(hint);
    return;
  }
  for (const [key, recs] of entries) {
    const { w, l, rate } = wlOf(recs);
    const row = document.createElement('div');
    row.className = 'bar-row';
    const lab = document.createElement('div');
    lab.className = 'bar-label';
    lab.textContent = labelOf(key);
    const track = document.createElement('div');
    track.className = 'bar-track';
    const fill = document.createElement('div');
    fill.className = 'bar-fill ' + wrTone(rate);
    fill.style.width = `${rate}%`;
    track.append(fill);
    const text = document.createElement('div');
    text.className = 'bar-text';
    text.textContent = fmt('matches.barLine', { w, l, rate });
    row.append(lab, track, text);
    container.append(row);
  }
}

function renderBarSummary(
  container: HTMLElement,
  groups: Record<string, MatchSummaryBucket>,
  labelOf: (key: string) => string,
): void {
  container.innerHTML = '';
  const entries = Object.entries(groups).sort((a, b) => b[1].total - a[1].total);
  if (!entries.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    container.append(hint);
    return;
  }
  for (const [key, bucket] of entries) {
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0;
    const row = document.createElement('div');
    row.className = 'bar-row';
    const lab = document.createElement('div');
    lab.className = 'bar-label';
    lab.textContent = labelOf(key);
    const track = document.createElement('div');
    track.className = 'bar-track';
    const fill = document.createElement('div');
    fill.className = `bar-fill ${wrTone(rate)}`;
    fill.style.width = `${rate}%`;
    track.append(fill);
    const text = document.createElement('div');
    text.className = 'bar-text';
    text.textContent = fmt('matches.barLine', { w: bucket.w, l: bucket.l, rate });
    row.append(lab, track, text);
    container.append(row);
  }
}

function renderMatchCharts(recs: MatchRecord[], summary?: MatchSummary): void {
  // 0 记录：整体隐藏趋势/职业图表空壳，避免只剩标题框
  const trendCard = document.querySelector('.matches-trend') as HTMLElement | null;
  const statsGrid = document.querySelector('.stats-grid') as HTMLElement | null;
  if (!(summary?.total ?? recs.length)) {
    if (trendCard) trendCard.style.display = 'none';
    if (statsGrid) statsGrid.style.display = 'none';
    renderBgStats(recs, summary);
    return;
  }
  if (trendCard) trendCard.style.display = '';
  if (statsGrid) statsGrid.style.display = '';

  const byClass = new Map<string, MatchRecord[]>();
  const vsClass = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const mine = m.myClass || '_';
    const opp = m.oppClass || '_';
    if (!byClass.has(mine)) byClass.set(mine, []);
    byClass.get(mine)!.push(m);
    if (!vsClass.has(opp)) vsClass.set(opp, []);
    vsClass.get(opp)!.push(m);
  }
  const labelClass = (key: string) => (key === '_' ? t('misc.unknown') : tEnum('class', key));
  const labelCoin = (key: string) =>
    key === 'play' ? t('matches.filter.play') : key === 'coin' ? t('matches.filter.coin') : key;
  const labelDuration = (key: string) =>
    key === 'short'
      ? t('matches.filter.durShort')
      : key === 'mid'
        ? t('matches.filter.durMid')
        : key === 'long'
          ? t('matches.filter.durLong')
          : key;
  if (summary) {
    renderBarSummary($('#stats-by-class'), summary.byClass, labelClass);
    renderBarSummary($('#stats-vs-class'), summary.vsClass, labelClass);
    renderBarSummary($('#stats-by-coin'), summary.byCoin ?? {}, labelCoin);
    renderBarSummary($('#stats-by-duration'), summary.byDuration ?? {}, labelDuration);
  } else {
    renderBarStats($('#stats-by-class'), byClass, labelClass);
    renderBarStats($('#stats-vs-class'), vsClass, labelClass);
    const byCoin = new Map<string, MatchRecord[]>();
    const byDuration = new Map<string, MatchRecord[]>();
    for (const m of recs) {
      if (m.coinPlay === 'coin' || m.coinPlay === 'play') {
        if (!byCoin.has(m.coinPlay)) byCoin.set(m.coinPlay, []);
        byCoin.get(m.coinPlay)!.push(m);
      }
      // 与 matchRecord.matchDurationBucket 同口径：0 秒进 short，不丢
      if (typeof m.durationSec === 'number' && Number.isFinite(m.durationSec)) {
        const bucket = m.durationSec < 300 ? 'short' : m.durationSec <= 900 ? 'mid' : 'long';
        if (!byDuration.has(bucket)) byDuration.set(bucket, []);
        byDuration.get(bucket)!.push(m);
      }
    }
    renderBarStats($('#stats-by-coin'), byCoin, labelCoin);
    renderBarStats($('#stats-by-duration'), byDuration, labelDuration);
  }
  renderMatchTrend(recs, summary);
  renderBgStats(recs, summary);
}

function bgPlacesFromRecords(recs: readonly MatchRecord[]): number[] {
  const wall = [0, 0, 0, 0, 0, 0, 0, 0];
  for (const m of recs) {
    if (m.bgPlace == null || m.bgPlace < 1) continue;
    wall[Math.min(8, Math.floor(m.bgPlace)) - 1]++;
  }
  return wall;
}

function isBattlegroundsMatch(m: MatchRecord): boolean {
  // 前缀判定覆盖 Duo 等全部战棋变体，与 tracker.isBattlegroundsType 同口径
  return !!m.gameType && m.gameType.startsWith('GT_BATTLEGROUNDS');
}

/** 战棋总览 + 按英雄表现；无战棋局或筛到非战棋模式时隐藏 */
function renderBgStats(filtered: MatchRecord[], summary?: MatchSummary): void {
  const wrap = $('#matches-bg-stats') as HTMLElement | null;
  if (!wrap) return;
  const mode = ($('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const bgRecs = filtered.filter(isBattlegroundsMatch);
  const bgSummary = summary?.bg;
  const bgGames = bgSummary?.games ?? bgRecs.length;
  const modeIsNonBg = !!mode && !mode.startsWith('GT_BATTLEGROUNDS'); // bgStatsShouldShow
  if (!bgGames || modeIsNonBg) {
    wrap.style.display = 'none';
    return;
  }
  wrap.style.display = '';

  const withPlace = bgRecs.filter((m) => m.bgPlace != null);
  const n = bgSummary?.placeN ?? withPlace.length;
  const placeSum = bgSummary?.placeSum ?? withPlace.reduce((s, m) => s + (m.bgPlace ?? 0), 0);
  const avgPlace = n ? placeSum / n : 0;
  const top4 = bgSummary?.top4 ?? (n ? withPlace.filter((m) => (m.bgPlace ?? 99) <= 4).length : 0);
  const top1 = bgSummary?.top1 ?? (n ? withPlace.filter((m) => m.bgPlace === 1).length : 0);
  const pct = (a: number, b: number) => (b ? Math.round((a / b) * 100) : 0); // pctOf

  const overview = $('#matches-bg-overview');
  overview.innerHTML = '';
  const stats: [string, string][] = [
    [t('matches.bgGames'), String(bgGames)],
    [t('matches.bgAvgPlace'), n ? avgPlace.toFixed(1) : '—'],
    [t('matches.bgTop4'), n ? `${pct(top4, n)}%` : '—'],
    [t('matches.bgTop1'), n ? `${pct(top1, n)}%` : '—'],
  ];
  for (const [label, value] of stats) {
    const cell = document.createElement('div');
    cell.className = 'bg-stat';
    const lab = document.createElement('div');
    lab.className = 'bg-stat-label';
    lab.textContent = label;
    const val = document.createElement('div');
    val.className = 'bg-stat-value';
    val.textContent = value;
    cell.append(lab, val);
    overview.append(cell);
  }

  const wallCounts = bgPlacesFromRecords(bgRecs);
  if (wallCounts.some((n) => n > 0)) {
    const wall = document.createElement('div');
    wall.className = 'bg-place-wall';
    wall.title = t('matches.bgPlaceWall');
    const max = Math.max(1, ...wallCounts);
    wallCounts.forEach((count, i) => {
      const col = document.createElement('span');
      col.className = 'col';
      const bar = document.createElement('i');
      bar.style.height = `${Math.round((count / max) * 100)}%`;
      const lab = document.createElement('span');
      lab.textContent = String(i + 1);
      col.append(bar, lab);
      wall.append(col);
    });
    overview.append(wall);
  }

  // 按英雄聚合
  const byHero = new Map<string, { name: string; recs: MatchRecord[] }>();
  for (const m of bgRecs) {
    const id = m.bgHeroCardId;
    if (!id) continue;
    if (!byHero.has(id)) byHero.set(id, { name: m.bgHeroName || id, recs: [] });
    byHero.get(id)!.recs.push(m);
  }
  const heroBody = $('#matches-bg-heroes-body');
  heroBody.innerHTML = '';
  const rows = bgSummary
    ? Object.entries(bgSummary.heroes)
        .map(([cardId, hero]) => ({
          cardId,
          name: hero.name,
          games: hero.games,
          placeN: hero.placeN,
          placeSum: hero.placeSum,
          top4: hero.top4,
          top1: hero.top1,
        }))
        .sort((a, b) => b.games - a.games)
    : [...byHero.entries()]
        .map(([cardId, hero]) => {
          const places = hero.recs.filter((m) => m.bgPlace != null);
          return {
            cardId,
            name: hero.name,
            games: hero.recs.length,
            placeN: places.length,
            placeSum: places.reduce((sum, match) => sum + (match.bgPlace ?? 0), 0),
            top4: places.filter((match) => (match.bgPlace ?? 99) <= 4).length,
            top1: places.filter((match) => match.bgPlace === 1).length,
          };
        })
        .sort((a, b) => b.games - a.games);
  if (!rows.length) {
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    td.colSpan = 5;
    td.className = 'empty-state empty-state-inline';
    td.textContent = t('matches.noStats');
    tr.append(td);
    heroBody.append(tr);
    return;
  }
  for (const {
    cardId,
    name,
    games,
    placeN: pn,
    placeSum: heroPlaceSum,
    top4: t4,
    top1: t1,
  } of rows) {
    const avg = pn ? heroPlaceSum / pn : 0;
    const tr = document.createElement('tr');
    tr.dataset.cardId = cardId;
    const mk = (text: string, num = false) => {
      const td = document.createElement('td');
      td.textContent = text;
      td.title = text;
      if (num) td.className = 'num';
      return td;
    };
    tr.append(
      mk(name),
      mk(String(games), true),
      mk(pn ? avg.toFixed(1) : '—', true),
      mk(pn ? `${pct(t4, pn)}%` : '—', true),
      mk(pn ? `${pct(t1, pn)}%` : '—', true),
    );
    heroBody.append(tr);
  }
}

/** ts → YYYY-MM（本地时区；与 matchRecord.matchMonthKey 同口径） */
function monthKey(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

/** 从最新记录往回数同结果（WON/LOST）次数（与 matchRecord.matchStreakFrom 同口径） */
function computeStreak(recs: MatchRecord[]): { kind: 'WON' | 'LOST'; n: number } | null {
  const sorted = [...recs].sort((a, b) => b.ts - a.ts);
  if (!sorted.length) return null;
  const first = sorted[0]!.result;
  if (first !== 'WON' && first !== 'LOST') return null;
  let n = 0;
  for (const m of sorted) {
    if (m.result !== first) break;
    n++;
  }
  return n > 0 ? { kind: first, n } : null;
}

/** 按月柱状趋势：柱高=场次，柱内绿/红比例=胜率 */
function renderMatchTrend(recs: MatchRecord[], summary?: MatchSummary): void {
  const chart = $('#matches-trend-chart');
  const streakEl = $('#matches-streak');
  if (!chart || !streakEl) return;
  chart.innerHTML = '';

  const streak = summary?.streak
    ? { kind: summary.streak.result, n: summary.streak.count }
    : computeStreak(recs);
  if (streak) {
    streakEl.textContent = fmt(streak.kind === 'WON' ? 'matches.streakWin' : 'matches.streakLoss', {
      n: streak.n,
    });
    streakEl.className = 'streak-badge ' + (streak.kind === 'WON' ? 'win' : 'loss');
    streakEl.style.display = '';
  } else {
    streakEl.textContent = '';
    streakEl.className = 'streak-badge';
    streakEl.style.display = 'none';
  }

  const byMonth = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const k = monthKey(m.ts);
    if (!byMonth.has(k)) byMonth.set(k, []);
    byMonth.get(k)!.push(m);
  }
  const months = summary ? Object.keys(summary.months).sort() : [...byMonth.keys()].sort();
  if (!months.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    chart.append(hint);
    return;
  }

  const maxN = Math.max(
    ...months.map((key) => summary?.months[key]?.total ?? byMonth.get(key)?.length ?? 0),
    1,
  );
  for (const ym of months) {
    const list = byMonth.get(ym) ?? [];
    const bucket = summary?.months[ym];
    const w = bucket?.w ?? wlOf(list).w;
    const l = bucket?.l ?? wlOf(list).l;
    const tied = bucket?.tied ?? wlOf(list).tied;
    const total = bucket?.total ?? list.length;
    const decided = w + l;
    const rate = decided ? Math.round((w / decided) * 100) : 0;
    const col = document.createElement('div');
    col.className = 'trend-col';
    col.title = fmt('matches.monthBar', { ym, n: total, rate });

    const bar = document.createElement('div');
    bar.className = 'trend-bar';
    bar.style.height = `${Math.max(6, Math.round((total / maxN) * 100))}%`;

    const lossFill = document.createElement('div');
    lossFill.className = 'trend-fill loss';
    lossFill.style.flex = String(l);
    const tieFill = document.createElement('div');
    tieFill.className = 'trend-fill tie';
    tieFill.style.flex = String(tied);
    const winFill = document.createElement('div');
    winFill.className = 'trend-fill win';
    winFill.style.flex = String(w);
    bar.append(lossFill, tieFill, winFill);

    const lab = document.createElement('div');
    lab.className = 'trend-label';
    lab.textContent = ym.slice(5); // MM

    col.append(bar, lab);
    chart.append(col);
  }
  renderRankSparkline(recs);
}

/** 与 matchRecord.matchRankScore 同口径 */
function matchRankScore(rank: MatchRecord['rank']): number | undefined {
  if (!rank) return undefined;
  if (rank.legend != null && rank.legend > 0) return 10_000 - rank.legend;
  if (rank.league == null || !Number.isFinite(rank.league)) return undefined;
  return rank.league * 10 - (rank.stars ?? 0);
}

function renderRankSparkline(recs: MatchRecord[]): void {
  const host = $('#matches-rank-chart');
  if (!host) return;
  host.innerHTML = '';
  const points = recs
    .filter((m) => m.rank)
    .sort((a, b) => a.ts - b.ts)
    .map((m) => ({ ts: m.ts, score: matchRankScore(m.rank) }))
    .filter((p): p is { ts: number; score: number } => p.score != null);
  if (points.length < 2) {
    host.style.display = 'none';
    return;
  }
  host.style.display = '';
  const title = document.createElement('div');
  title.className = 'hint';
  title.textContent = t('matches.rankTrend');
  const min = Math.min(...points.map((p) => p.score));
  const max = Math.max(...points.map((p) => p.score));
  const span = Math.max(1, max - min);
  const w = 320;
  const h = 48;
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', `0 0 ${w} ${h}`);
  svg.setAttribute('class', 'rank-spark');
  const coords = points.map((p, i) => {
    const x = (i / (points.length - 1)) * (w - 4) + 2;
    const y = h - 4 - ((p.score - min) / span) * (h - 8);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const poly = document.createElementNS('http://www.w3.org/2000/svg', 'polyline');
  poly.setAttribute('fill', 'none');
  poly.setAttribute('stroke', 'currentColor');
  poly.setAttribute('stroke-width', '1.5');
  poly.setAttribute('points', coords.join(' '));
  svg.append(poly);
  host.append(title, svg);
}

/** 离屏 canvas 绘制 900×500 战绩分享图（深色底 + 系统蓝描边） */
function buildShareImageDataUrl(recs: MatchRecord[], summary?: MatchSummary): string {
  const W = 900;
  const H = 500;
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d')!;
  const gold = '#0a84ff';
  const goldDim = '#409cff';
  const bg = '#1c1c1e';
  const panel = '#2c2c2e';
  const text = '#f5f5f7';
  const muted = 'rgba(255, 255, 255, 0.6)';

  // 背景
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, W, H);
  // 金色描边
  ctx.strokeStyle = gold;
  ctx.lineWidth = 3;
  ctx.strokeRect(12, 12, W - 24, H - 24);
  ctx.strokeStyle = goldDim;
  ctx.lineWidth = 1;
  ctx.strokeRect(20, 20, W - 40, H - 40);

  // 标题
  ctx.fillStyle = gold;
  ctx.font =
    'bold 36px -apple-system, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.fillText('HearthMate', 48, 68);

  const local = wlOf(recs);
  const w = summary?.w ?? local.w;
  const l = summary?.l ?? local.l;
  const tied = summary?.tied ?? local.tied;
  const total = summary?.total ?? local.total;
  const rate = w + l ? Math.round((w / (w + l)) * 100) : 0;
  let rangeText = t('share.noData');
  const firstTs = summary?.firstTs;
  const lastTs = summary?.lastTs;
  if ((firstTs != null && lastTs != null) || recs.length) {
    const times =
      firstTs != null && lastTs != null
        ? [firstTs, lastTs]
        : recs.map((m) => m.ts).sort((a, b) => a - b);
    const fmtD = (ts: number) =>
      new Date(ts).toLocaleDateString(state?.lang ?? 'zh-CN', {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      });
    rangeText = fmt('share.range', { from: fmtD(times[0]!), to: fmtD(times[times.length - 1]!) });
  }
  ctx.fillStyle = muted;
  ctx.font =
    '16px -apple-system, "SF Pro Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.fillText(rangeText, 48, 98);

  // 大数字：场次 / 胜率
  ctx.fillStyle = panel;
  roundRect(ctx, 48, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.games'), 68, 148);
  ctx.fillStyle = text;
  ctx.font = 'bold 48px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(String(total), 68, 204);

  ctx.fillStyle = panel;
  roundRect(ctx, 308, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.winrate'), 328, 148);
  ctx.fillStyle = gold;
  ctx.font = 'bold 48px "Segoe UI", "Microsoft YaHei", sans-serif';
  const rateText = `${rate}%`;
  const rateWidth = ctx.measureText(rateText).width;
  ctx.fillText(rateText, 328, 204);
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  const record = tied ? `${w}-${l}-${tied}T` : `${w}-${l}`;
  ctx.fillText(record, 328 + rateWidth + 16, 204);

  // 分职业胜率前 5
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.byClass'), 48, 270);

  const localByClass: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of recs) {
    const k = m.myClass || '_';
    const bucket = (localByClass[k] ??= { w: 0, l: 0, tied: 0, total: 0 });
    bucket.total++;
    if (m.result === 'WON') bucket.w++;
    else if (m.result === 'LOST') bucket.l++;
    else if (m.result === 'TIED') bucket.tied++;
  }
  const topClasses = Object.entries(summary?.byClass ?? localByClass)
    .sort((a, b) => b[1].total - a[1].total)
    .slice(0, 5);
  let y = 292;
  for (const [klass, bucket] of topClasses) {
    const decided = bucket.w + bucket.l;
    const st = {
      w: bucket.w,
      l: bucket.l,
      rate: decided ? Math.round((bucket.w / decided) * 100) : 0,
    };
    const label = klass === '_' ? t('misc.unknown') : tEnum('class', klass);
    ctx.fillStyle = text;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(label, 48, y + 12);
    // 条背景
    ctx.fillStyle = '#3a3a3c';
    roundRect(ctx, 160, y, 280, 14, 4);
    ctx.fill();
    // 胜率填充
    if (st.rate > 0) {
      ctx.fillStyle = st.rate >= 56 ? '#30d158' : st.rate < 45 ? '#ff453a' : '#0a84ff';
      roundRect(ctx, 160, y, Math.max(4, (280 * st.rate) / 100), 14, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.fillText(fmt('matches.barLine', { w: st.w, l: st.l, rate: st.rate }), 450, y + 12);
    y += 28;
  }
  if (!topClasses.length) {
    ctx.fillStyle = muted;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(t('share.noData'), 48, y + 12);
  }

  // 月度趋势迷你条
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.trend'), 580, 270);

  const localByMonth: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of recs) {
    const k = monthKey(m.ts);
    const bucket = (localByMonth[k] ??= { w: 0, l: 0, tied: 0, total: 0 });
    bucket.total++;
    if (m.result === 'WON') bucket.w++;
    else if (m.result === 'LOST') bucket.l++;
    else if (m.result === 'TIED') bucket.tied++;
  }
  const monthStats = summary?.months ?? localByMonth;
  const months = Object.keys(monthStats).sort().slice(-8);
  const maxN = Math.max(...months.map((k) => monthStats[k]!.total), 1);
  const barW = 28;
  const gap = 10;
  const baseX = 580;
  const baseY = 430;
  const maxH = 120;
  months.forEach((ym, i) => {
    const bucket = monthStats[ym]!;
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0;
    const h = Math.max(6, Math.round((bucket.total / maxN) * maxH));
    const x = baseX + i * (barW + gap);
    const barY = baseY - h;
    // 负部分（红）在下、胜部分（金）在上 —— 简化为整柱金色按胜率混合
    ctx.fillStyle = '#3a3a3c';
    roundRect(ctx, x, barY, barW, h, 4);
    ctx.fill();
    const winH = Math.round((h * rate) / 100);
    if (winH > 0) {
      ctx.fillStyle = '#30d158';
      roundRect(ctx, x, baseY - winH, barW, winH, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.font = '11px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(ym.slice(5), x + 4, baseY + 16);
  });
  if (!months.length) {
    ctx.fillStyle = muted;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(t('share.noData'), 580, 300);
  }

  return canvas.toDataURL('image/png');
}

function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const rr = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

/* ---------- 状态页 ---------- */
function renderStatus(): void {
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    hs: state.hs,
    cardsDb: state.cardsDb,
    obs: state.settings.obsEnabled,
    twitch: state.settings.twitchEnabled,
    http: state.settings.httpOverlayEnabled,
    // 拉取式浏览器源地址：缓存更新后本模块需要重建
    httpUrl: httpOverlayUrl,
    cloud: state.settings.cloudStatsEnabled,
    mem: state.settings.memoryReaderEnabled,
    preview: state.settings.overlayPreview,
    relatedErr: state.cardsDb.relatedError?.message,
    processErr: state.hs.processDetectionError ?? false,
    session: state.session,
    obsForeign: state.hs.obsForeignRecording ?? false,
    cloudDegraded: state.cloud?.degraded ?? false,
    memSuspect: state.hs.memReader?.offsetsSuspect ?? false,
  });
  if (fp === lastFp.status) return;
  lastFp.status = fp;
  const hs = state.hs;
  if (hs.appVersion) $('#version').textContent = `v${hs.appVersion.replace(/^v/i, '')}`; // appVersionLabel

  const setV = (id: string, text: string, cls?: string) => {
    const el = $(id);
    el.textContent = text;
    el.className = 'v' + (cls ? ` ${cls}` : '');
    el.title = text;
  };

  setV('#st-hspath', hs.hsPath ?? t('status.notFound'), hs.hsPath ? '' : 'err');
  setV('#st-logsdir', hs.logsDir ?? t('status.notFound'), hs.logsDir ? '' : 'warn');
  if (hs.processDetectionError && !hs.processRunning) {
    setV('#st-process', t('status.processError'), 'err');
  } else {
    setV(
      '#st-process',
      hs.processRunning ? t('status.running') : t('status.notRunning'),
      hs.processRunning ? 'ok' : '',
    );
  }
  setV('#st-scene', sceneLabel(hs.scene));
  if (hs.logConfigError) {
    setV('#st-logconfig', fmt('logConfig.error', { err: hs.logConfigError }), 'err');
  } else {
    setV(
      '#st-logconfig',
      hs.logConfigChanged ? t('logConfig.changed') : t('logConfig.ok'),
      hs.logConfigChanged ? 'warn' : 'ok',
    );
  }

  const db = state.cardsDb;
  if (db.status === 'ready')
    setV('#st-cards', fmt('cards.ready', { count: db.count, locale: db.locale }), 'ok');
  else if (db.status === 'downloading') setV('#st-cards', t('cards.downloading'), 'warn');
  else if (db.status === 'error')
    setV('#st-cards', fmt('cards.error', { err: db.error ?? '?' }), 'err');
  else setV('#st-cards', t('cards.idle'));

  const relatedRow = $('#st-related-row');
  const relErr = db.relatedError;
  if (relErr) {
    relatedRow.classList.remove('hidden');
    const extra =
      relErr.page != null
        ? fmt('cards.relatedErrorExtra', {
            page: relErr.page,
            attempts: relErr.attempts ?? 1,
          })
        : '';
    setV('#st-related', fmt('cards.relatedError', { err: `${relErr.message}${extra}` }), 'err');
  } else {
    relatedRow.classList.add('hidden');
  }

  const obsRow = $('#st-obs-row');
  if (state.settings.obsEnabled) {
    obsRow.classList.remove('hidden');
    setV(
      '#st-obs',
      hs.obsForeignRecording
        ? t('status.obsForeign')
        : hs.obsConnected
          ? t('status.obsConnected')
          : t('status.obsDisconnected'),
      hs.obsForeignRecording ? 'warn' : hs.obsConnected ? 'ok' : 'warn',
    );
  } else {
    obsRow.classList.remove('hidden');
    setV('#st-obs', t('status.obsDisabled'));
  }

  const sess = state.session;
  const sessEl = document.getElementById('st-session');
  if (sessEl) {
    if (!state.settings.showSession || !sess) {
      sessEl.textContent = '—';
    } else {
      sessEl.textContent = fmt('session.today', { w: sess.wins, l: sess.losses });
      if (sess.bgAvgPlace != null) {
        sessEl.textContent += ` · ${fmt('session.bgAvg', { n: sess.bgAvgPlace })}`;
      }
      if (sess.bgTop1 != null)
        sessEl.textContent += ` · ${fmt('session.bgTop1', { n: sess.bgTop1 })}`;
      if (sess.bgTop4 != null)
        sessEl.textContent += ` · ${fmt('session.bgTop4', { n: sess.bgTop4 })}`;
      if (sess.bgRatingDelta != null) {
        const delta = `${sess.bgRatingDelta > 0 ? '+' : ''}${sess.bgRatingDelta}`;
        sessEl.textContent += ` · ${fmt('session.bgRating', { n: delta })}`;
      }
    }
  }

  $('#btn-preview').textContent = state.settings.overlayPreview
    ? t('btn.overlayPreview.on')
    : t('btn.overlayPreview.off');

  const twitchRow = $('#st-twitch-row');
  if (state.settings.twitchEnabled) {
    twitchRow.classList.remove('hidden');
    setV(
      '#st-twitch',
      hs.twitchConnected ? t('status.twitch.connected') : t('status.twitch.disconnected'),
      hs.twitchConnected ? 'ok' : 'warn',
    );
  } else {
    twitchRow.classList.add('hidden');
  }

  const httpRow = $('#st-http-overlay-row');
  if (state.settings.httpOverlayEnabled) {
    httpRow.classList.remove('hidden');
    if (!hs.httpOverlayReady) {
      setV('#st-http-overlay', t('status.httpOverlay.failed'), 'err');
    } else if (httpOverlayUrl) {
      setV('#st-http-overlay', maskedHttpOverlayUrl(httpOverlayUrl), 'ok');
    } else {
      // 就绪但地址拉取中/失败：显示空占位
      setV('#st-http-overlay', '—', '');
    }
  } else {
    httpRow.classList.add('hidden');
  }

  const updateRow = $('#st-update-row');
  if (hs.updateAvailable) {
    updateRow.classList.remove('hidden');
    setV('#st-update', fmt('status.updateAvailable', { v: hs.updateAvailable }), 'ok');
  } else {
    updateRow.classList.add('hidden');
  }

  const cloudRow = $('#st-cloud-row');
  cloudRow.classList.remove('hidden');
  if (state.settings.cloudStatsEnabled) {
    if (state.cloud?.degraded) {
      setV('#st-cloud', t('status.cloudStats.degraded'), 'err');
    } else if (hs.cloudStatsUpdatedAt) {
      setV(
        '#st-cloud',
        fmt('status.cloudStats.on', {
          t: new Date(hs.cloudStatsUpdatedAt).toLocaleString(state.lang),
        }),
        'ok',
      );
    } else {
      setV('#st-cloud', t('status.cloudStats.pending'), 'warn');
    }
  } else {
    setV('#st-cloud', t('status.cloudStats.off'), '');
  }

  const memRow = $('#st-mem-row');
  if (state.settings.memoryReaderEnabled) {
    memRow.classList.remove('hidden');
    const mr = hs.memReader;
    if (!mr) {
      setV('#st-mem', t('status.memReader.pending'), 'warn');
    } else if (mr.error) {
      setV('#st-mem', mr.error, 'err');
    } else if (!mr.attached) {
      setV('#st-mem', t('status.memReader.detached'), 'warn');
    } else {
      const bits: string[] = [t('status.memReader.attached')];
      if (typeof mr.scene === 'number') bits.push(fmt('status.memReader.scene', { n: mr.scene }));
      if (mr.rank) bits.push(mr.rank);
      if (typeof mr.bgRating === 'number')
        bits.push(fmt('status.memReader.bgRating', { n: mr.bgRating }));
      if (mr.offsetsSuspect) bits.push(t('status.memReader.offsetsSuspect'));
      setV('#st-mem', bits.join(' · '), mr.offsetsSuspect ? 'warn' : 'ok');
    }
  } else {
    memRow.classList.add('hidden');
  }
}

/* ---------- 卡组页 ---------- */
const mainCardPop = $('#main-card-pop');

/** 主窗卡牌行样式：行根 class 与品质卡名 title 文案（与悬浮层 mkRow 的差异点） */
const DECK_ROW_STYLE: CardRowStyle = {
  rowClass: 'deck-row',
  premiumNameTitle: (name, q) => fmt('deck.nameWithQuality', { name, q }),
};

/* ---------- 卡行 tile 背景懒加载（P2-15c，战棋池方案共享化） ---------- */
/** 卡组页与竞技场页各一只加载器：容器重建前 reset() 断开旧观察目标 */
const deckTiles = makeTileLazyLoader();
const arenaTiles = makeTileLazyLoader();
/**
 * 当前列表构建期间生效的懒加载器（build 开始设、出口清）；
 * 为 null 时 mkDeckRow 保持同步写背景（弹层等小列表）。
 */
let activeTileLoader: TileLazyLoader | null = null;

function mkDeckRow(opts: CardRowOpts): HTMLElement {
  return buildCardRow(DECK_ROW_STYLE, opts, activeTileLoader);
}

/* ---------- 悬停卡牌大图（共享控制器；主窗差异经配置注入） ---------- */
const cardPopCtl = createCardPop({
  pop: mainCardPop,
  popSelector: '#main-card-pop',
  position: positionMainPop,
  // 模块重建后找回锚点：限当前 tab 内（其他 tab 的同名行不接管悬停）
  findAnchor: (cardId) => {
    const scope = document.querySelector('.tab.active') ?? document;
    if (typeof CSS !== 'undefined' && typeof CSS.escape === 'function') {
      return scope.querySelector(`[data-card-id="${CSS.escape(cardId)}"]`) as HTMLElement | null;
    }
    return (
      [...scope.querySelectorAll<HTMLElement>('[data-card-id]')].find(
        (el) => el.dataset.cardId === cardId,
      ) ?? null
    );
  },
  getCardDetails: (cardId, premium) => api.getCardDetails(cardId, premium),
  // 详情返回时锚点已脱离 DOM：退回旧锚定位（与悬浮层「收起」策略不同）
  hideWhenDetailAnchorLost: false,
});

function hideCardPop(): void {
  cardPopCtl.hide();
}

/**
 * 模块重建后维持悬停大图：同一张牌仍在当前 tab 内 → 重新锚定并跟随新行位置；
 * 已消失才隐藏（对齐悬浮层 reconcileCardPop，不再每次重建强制闪断）。
 */
function reconcileMainCardPop(): void {
  cardPopCtl.reconcile();
}

function positionMainPop(anchor: HTMLElement): void {
  const ar = anchor.getBoundingClientRect();
  const popW = mainCardPop.offsetWidth || 270;
  const popH = mainCardPop.offsetHeight || 360;
  // 与 overlayCounters.cardPopPosition(prefer: 'right') 同口径
  let x = ar.right + 10;
  if (x + popW > innerWidth - 8) x = ar.left - popW - 10;
  if (x < 8) x = Math.max(8, innerWidth - popW - 8);
  let y = ar.top;
  if (y + popH > innerHeight - 8) y = Math.max(8, innerHeight - popH - 8);
  if (y < 8) y = 8;
  mainCardPop.style.left = `${x}px`;
  mainCardPop.style.top = `${y}px`;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
function unknownDeckRow(count: number): HTMLElement {
  return buildUnknownRow('deck-row', count);
}

function renderDeck(): void {
  if (!state) return;
  const code = state.deck?.code;
  const deck = state.deck;
  /**
   * 两级指纹（P2-15b）：
   * - 结构指纹：行集合/顺序与静态展示位（名称/费用/稀有度/品质）、来源/分析状态——变化整页重建；
   * - 数值指纹：每行 remaining、totalRemaining、handSize——变化只做原位 patch。
   */
  const fp = contentFp({
    lang: state.lang,
    deck: deck
      ? {
          name: deck.name,
          source: deck.source,
          code: deck.code ?? null,
          unknownCount: deck.unknownCount,
          runes: deck.runes ?? null,
          drawOddsUnreliable: deck.drawOddsUnreliable ?? null,
          sideboards: deck.sideboards,
          createdCards: deck.createdCards,
          mulliganHand: deck.mulliganHand ?? null,
          cards: deck.cards.map((c) => [
            c.cardId,
            c.name,
            c.cost,
            c.rarity ?? '',
            c.premium ?? 0,
            c.initial,
          ]),
        }
      : null,
    game: {
      inGame: state.game.inGame,
      result: state.game.result ?? null,
      gameType: state.game.gameType ?? null,
    },
    analysis: code
      ? deckAnalysisCache.has(code)
        ? (deckAnalysisCache.get(code) ?? 'failed')
        : 'pending'
      : null,
    record: deck?.record ?? null,
  });
  const valueFp = contentFp(
    deck
      ? { r: deck.cards.map((c) => c.remaining), total: deck.totalRemaining, hand: deck.handSize }
      : null,
  );
  if (fp === lastFp.deck) {
    if (valueFp === lastFp.deckValue) return;
    // 结构未变、仅数值变：原位 patch（滚动与悬停锚点天然保持）；失败落回整建
    if (deck && patchDeckContentValues(deck)) {
      lastFp.deckValue = valueFp;
      return;
    }
  }
  lastFp.deck = fp;
  lastFp.deckValue = valueFp;
  // 重建会瞬时清空列表使 #content 滚动位置钳到 0：重建前后保持（P2-15a）
  preserveScrollTop($('#content'), renderDeckContent);
  reconcileMainCardPop();
}

/** 卡组元信息行文本（整建与原位 patch 共用）；分析结果只读缓存，不发 IPC */
function deckMetaRestText(deck: DeckVM): string {
  const sourceLabel = deck.source === 'manual' ? t('deck.source.manual') : t('deck.source.auto');
  const inMatch = !!state && (state.game.inGame || !!state.game.result); // deckMetaInMatch
  const metaParts = [sourceLabel];
  if (inMatch) {
    // 对局中：显示实时剩余与手牌
    metaParts.push(
      fmt('deck.remaining', { n: deck.totalRemaining }),
      fmt('deck.hand', { n: deck.handSize }),
    );
  } else {
    // 非对局：显示卡组总张数
    metaParts.push(fmt('deck.cards', { n: deck.cards.reduce((s, c) => s + c.initial, 0) })); // deckInitialTotal
  }
  // 有卡组码且分析已缓存时追加尘成本与 DK 符文
  const code = deck.code;
  if (code && deckAnalysisCache.has(code)) {
    const a = deckAnalysisCache.get(code);
    if (a) {
      metaParts.push(`💨 ${a.dust}`);
      if (a.runes.blood > 0 || a.runes.frost > 0 || a.runes.unholy > 0) {
        const runeBits: string[] = [];
        if (a.runes.blood > 0) runeBits.push(`${t('rune.blood')}${a.runes.blood}`);
        if (a.runes.frost > 0) runeBits.push(`${t('rune.frost')}${a.runes.frost}`);
        if (a.runes.unholy > 0) runeBits.push(`${t('rune.unholy')}${a.runes.unholy}`);
        metaParts.push(runeBits.join(' '));
      }
    }
  }
  if (deck.record) {
    metaParts.push(
      fmt('decklib.record', { w: deck.record.w, l: deck.record.l, rate: deck.record.rate }),
    );
  }
  return `　${metaParts.join(' · ')}`;
}

/**
 * 数值指纹变化时的原位 patch（P2-15b）：行集合与顺序由结构指纹保证不变，
 * 只回写每行 ×remaining / pct / depleted 与元信息行。对不上时返回 false 落回整建。
 */
function patchDeckContentValues(deck: DeckVM): boolean {
  const list = $('#deck-cards');
  const rows = list.querySelectorAll<HTMLElement>('.deck-row[data-deck-main]');
  if (rows.length !== deck.cards.length) return false;
  const total = deck.totalRemaining;
  for (let i = 0; i < deck.cards.length; i++) {
    const c = deck.cards[i]!;
    const row = rows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const cnt = row.querySelector<HTMLElement>('.cnt');
    const pctEl = row.querySelector<HTMLElement>('.pct');
    if (!cnt || !pctEl) return false;
    cnt.textContent = `×${c.remaining}`;
    pctEl.textContent =
      c.remaining > 0 && total > 0 && state?.game.inGame && !deck.drawOddsUnreliable
        ? `${Math.round((c.remaining / total) * 100)}%`
        : '';
    row.classList.toggle('depleted', c.remaining === 0);
  }
  const rest = $('#deck-meta').querySelector<HTMLElement>('.deck-meta-rest');
  if (rest) rest.textContent = deckMetaRestText(deck);
  return true;
}

function renderDeckContent(): void {
  if (!state) return;
  const meta = $('#deck-meta');
  const list = $('#deck-cards');
  list.innerHTML = '';
  // 本列表 build 期间 mkDeckRow 全部走懒加载（P2-15c）；各出口清空
  deckTiles.reset();
  activeTileLoader = deckTiles;
  const deck = state.deck;
  if (!deck) {
    meta.textContent = t('deck.none');
    meta.classList.add('is-empty');
    const muEmpty = document.getElementById('deck-matchup');
    if (muEmpty) muEmpty.innerHTML = '';
    activeTileLoader = null;
    return;
  }
  meta.classList.remove('is-empty');
  meta.innerHTML = '';
  const nameB = document.createElement('b');
  nameB.textContent = displayDeckName(deck.name, state.game.gameType, t('overlay.myDeck'));
  nameB.title = nameB.textContent;
  const rest = document.createElement('span');
  rest.className = 'deck-meta-rest';

  // 分析缓存未命中时发起一次 IPC（模块级缓存，避免每次 render 重复请求），返回后按指纹补渲染
  const code = deck.code;
  if (code && !deckAnalysisCache.has(code)) {
    void api.analyzeDeck(code).then(
      (a) => {
        deckAnalysisCache.set(code, a);
        if (state?.deck?.code === code) renderDeck();
      },
      () => {
        deckAnalysisCache.set(code, null);
        if (state?.deck?.code === code) renderDeck();
      },
    );
  }

  rest.textContent = deckMetaRestText(deck);
  meta.append(nameB, rest);
  renderDeckMatchup(deck);
  if (deck.drawOddsUnreliable) {
    const warn = document.createElement('p');
    warn.className = 'hint';
    warn.textContent = t('overlay.drawOddsUnreliable');
    meta.append(warn);
  }

  // 顶牌概率分母与悬浮层一致：deck.totalRemaining（含未知/获得牌），两处百分比一致
  const total = deck.totalRemaining;
  for (const c of deck.cards) {
    const pct =
      c.remaining > 0 && total > 0 && state.game.inGame && !deck.drawOddsUnreliable
        ? `${Math.round((c.remaining / total) * 100)}%`
        : '';
    const rowEl = mkDeckRow({
      cost: c.cost,
      name: c.name,
      right: `×${c.remaining}`,
      pct,
      cardId: c.cardId,
      rarity: c.rarity,
      depleted: c.remaining === 0,
      premium: c.premium,
    });
    // 主列表行标记：数值指纹变化时按此定位做原位 patch（区别于备牌/衍生行）
    rowEl.dataset.deckMain = '1';
    list.append(rowEl);
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'deck-sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    list.append(sep);
    for (const c of g.cards) {
      list.append(
        mkDeckRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.remaining}`,
          cardId: c.cardId,
          rarity: c.rarity,
        }),
      );
    }
  }
  if (deck.createdCards.length || deck.unknownCount > 0) {
    const sep = document.createElement('div');
    sep.className = 'deck-sep';
    sep.textContent = t('overlay.created');
    list.append(sep);
    for (const c of deck.createdCards) {
      list.append(
        mkDeckRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }),
      );
    }
    if (deck.unknownCount > 0) list.append(unknownDeckRow(deck.unknownCount));
  }
  activeTileLoader = null;
}

/* ---------- 卡组库 ---------- */
/** 卡组库战绩行：有汇总用 bucket，否则现场 wlOf（胜率与 matchRecord.matchRateFromWl 同口径） */
function renderDeckMatchup(deck: DeckVM): void {
  const host = document.getElementById('deck-matchup');
  if (!host) return;
  host.innerHTML = '';
  if (!deck.code) return;
  const fp = matchesSummary?.deckListKeys?.[deck.code];
  const recs = matchesCache.filter((m) => {
    if (!m.deckCode) return false;
    if (m.deckCode === deck.code) return true;
    return !!(fp && matchesSummary?.deckListKeys?.[m.deckCode] === fp);
  });
  if (!recs.length) return;
  const byOpp = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const k = m.oppClass || '_';
    if (!byOpp.has(k)) byOpp.set(k, []);
    byOpp.get(k)!.push(m);
  }
  renderBarStats(host, byOpp, (key) => (key === '_' ? t('misc.unknown') : tEnum('class', key)));
  const title = document.createElement('div');
  title.className = 'deck-analysis-label';
  title.textContent = t('deck.matchup');
  host.insertBefore(title, host.firstChild);
}

function deckRecordText(code: string): string {
  const listKey = matchesSummary?.deckListKeys?.[code];
  const bucket =
    (listKey ? matchesSummary?.byDeckList?.[listKey] : undefined) ?? matchesSummary?.byDeck[code];
  if (bucket) {
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0; // matchRateFromWl
    return fmt('decklib.record', { w: bucket.w, l: bucket.l, rate });
  }
  const recs = matchesCache.filter((m) => m.deckCode === code);
  if (!recs.length) return t('decklib.noRecord');
  const { w, l, rate } = wlOf(recs);
  return fmt('decklib.record', { w, l, rate });
}

function setDeckLibMsg(ok: boolean, text: string): void {
  const msg = $('#decklib-msg');
  msg.textContent = text;
  msg.className = 'form-msg ' + (ok ? 'ok' : 'err');
}

/** 迷你法力曲线柱图 */
function mkCurveChart(curve: number[], titleKey = 'analysis.curve'): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'deck-analysis-curve';
  const title = document.createElement('div');
  title.className = 'deck-analysis-label';
  title.textContent = t(titleKey);
  const bars = document.createElement('div');
  bars.className = 'deck-analysis-bars';
  const max = Math.max(1, ...curve);
  for (let i = 0; i < 8; i++) {
    const col = document.createElement('div');
    col.className = 'deck-analysis-bar-col';
    const track = document.createElement('div');
    track.className = 'deck-analysis-bar-track';
    const bar = document.createElement('div');
    bar.className = 'deck-analysis-bar';
    bar.style.height = `${Math.round((curve[i] / max) * 100)}%`; // curveBarHeightPct
    bar.title = `${i === 7 ? '7+' : i}: ${curve[i]}`; // curveBarLabel
    track.append(bar);
    const lab = document.createElement('span');
    lab.className = 'deck-analysis-bar-lab';
    lab.textContent = i === 7 ? '7+' : String(i);
    col.append(track, lab);
    bars.append(col);
  }
  wrap.append(title, bars);
  return wrap;
}

/** 类型分布徽章 */
function mkTypeBadges(types: DeckAnalysis['types']): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'deck-analysis-types';
  const title = document.createElement('div');
  title.className = 'deck-analysis-label';
  title.textContent = t('analysis.types');
  const row = document.createElement('div');
  row.className = 'deck-analysis-type-row';
  const entries: [string, number][] = [
    [t('analysis.minion'), types.minion],
    [t('analysis.spell'), types.spell],
    [t('analysis.weapon'), types.weapon],
    [t('analysis.location'), types.location],
  ];
  for (const [label, n] of entries) {
    if (!n) continue;
    const badge = document.createElement('span');
    badge.className = 'deck-analysis-type-badge';
    badge.textContent = `${label} ${n}`;
    row.append(badge);
  }
  wrap.append(title, row);
  return wrap;
}

/** DK 符文色块行（仅当有需求时） */
function mkRuneRow(runes: DeckAnalysis['runes']): HTMLElement | null {
  if (runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0) return null;
  const row = document.createElement('div');
  row.className = 'deck-analysis-runes';
  const items: [string, string, number][] = [
    ['blood', t('rune.blood'), runes.blood],
    ['frost', t('rune.frost'), runes.frost],
    ['unholy', t('rune.unholy'), runes.unholy],
  ];
  for (const [cls, label, n] of items) {
    if (n <= 0) continue;
    const chip = document.createElement('span');
    chip.className = `deck-analysis-rune rune-${cls}`;
    chip.textContent = `${label} ${n}`;
    row.append(chip);
  }
  return row;
}

/** 卡组分析展开区内容 */
function renderAnalysisPanel(a: DeckAnalysis | null | undefined): HTMLElement {
  const panel = document.createElement('div');
  panel.className = 'deck-analysis';
  if (!a) {
    const fail = document.createElement('div');
    fail.className = 'hint';
    fail.textContent = t('analysis.fail');
    panel.append(fail);
    return panel;
  }
  panel.append(mkCurveChart(a.curve), mkTypeBadges(a.types));
  if (a.rarity) {
    const rarity = document.createElement('div');
    rarity.className = 'deck-analysis-rarity';
    rarity.textContent = [
      `${t('analysis.rarity.common')} ${a.rarity.common}`,
      `${t('analysis.rarity.rare')} ${a.rarity.rare}`,
      `${t('analysis.rarity.epic')} ${a.rarity.epic}`,
      `${t('analysis.rarity.legendary')} ${a.rarity.legendary}`,
    ].join(' · ');
    panel.append(rarity);
  }
  const dust = document.createElement('div');
  dust.className = 'deck-analysis-dust';
  dust.textContent = `💨 ${a.dust}`;
  dust.title = t('analysis.dust');
  panel.append(dust);
  const runes = mkRuneRow(a.runes);
  if (runes) panel.append(runes);
  return panel;
}

function renderDeckLib(): void {
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    decks: deckLibCache,
    editingDeckId,
    draft: deckEditDraft,
    analyzeIds: [...expandedAnalyzeIds],
    analysis: [...expandedAnalyzeIds].map((id) => {
      const d = deckLibCache.find((x) => x.id === id);
      return d ? (deckAnalysisCache.get(d.code) ?? null) : null;
    }),
    matchesRev,
  });
  if (fp === lastFp.deckLib) return;
  // 编辑中（焦点在表单输入框）跳过重建保住焦点；fp 不落盘，编辑结束后的下一次渲染补上
  if (editingDeckId && deckLibEditFocused()) return;
  lastFp.deckLib = fp;
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const contentScroll = $('#content').scrollTop;
  const list = $('#decklib-list');
  const empty = $('#decklib-empty');
  list.innerHTML = '';
  empty.style.display = deckLibCache.length ? 'none' : '';

  for (const d of [...deckLibCache].reverse()) {
    const item = document.createElement('div');
    item.className = 'decklib-item';

    const bar = document.createElement('div');
    bar.className = 'decklib-klass-bar' + (d.klass ? ` k-${d.klass}` : '');

    const body = document.createElement('div');
    body.className = 'decklib-body';

    const head = document.createElement('div');
    head.className = 'decklib-head';
    const nameEl = document.createElement('div');
    nameEl.className = 'decklib-name';
    nameEl.textContent = d.name;
    nameEl.title = d.name;
    const klassEl = document.createElement('div');
    klassEl.className = 'decklib-klass';
    klassEl.textContent = tEnum('class', d.klass);
    const recEl = document.createElement('div');
    recEl.className = 'decklib-record';
    recEl.textContent = deckRecordText(d.code);
    head.append(nameEl, klassEl, recEl);

    body.append(head);

    if (d.tags.length) {
      const tags = document.createElement('div');
      tags.className = 'decklib-tags';
      for (const tag of d.tags) {
        const badge = document.createElement('span');
        badge.className = 'decklib-tag';
        badge.textContent = tag;
        tags.append(badge);
      }
      body.append(tags);
    }

    if (d.notes) {
      const notes = document.createElement('div');
      notes.className = 'decklib-notes';
      notes.textContent = d.notes;
      body.append(notes);
    }

    const actions = document.createElement('div');
    actions.className = 'decklib-actions';

    const btnUse = document.createElement('button');
    btnUse.type = 'button';
    btnUse.className = 'btn primary';
    btnUse.textContent = t('decklib.use');
    btnUse.addEventListener('click', async () => {
      const res = await api.importDeck(d.code);
      setDeckLibMsg(res.ok, res.ok ? t('decklib.used') : t('deck.import.err'));
    });

    const btnCopy = document.createElement('button');
    btnCopy.type = 'button';
    btnCopy.className = 'btn';
    btnCopy.textContent = t('decklib.copy');
    btnCopy.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(d.code);
        setDeckLibMsg(true, t('decklib.copied'));
      } catch {
        setDeckLibMsg(false, t('decklib.err'));
      }
    });

    const btnAnalyze = document.createElement('button');
    btnAnalyze.type = 'button';
    btnAnalyze.className = 'btn';
    btnAnalyze.textContent = t('decklib.analyze');
    btnAnalyze.addEventListener('click', async () => {
      if (expandedAnalyzeIds.has(d.id)) {
        expandedAnalyzeIds.delete(d.id);
        renderDeckLib();
        return;
      }
      expandedAnalyzeIds.add(d.id);
      if (!deckAnalysisCache.has(d.code)) {
        const a = await api.analyzeDeck(d.code);
        deckAnalysisCache.set(d.code, a);
      }
      renderDeckLib();
    });

    const btnEdit = document.createElement('button');
    btnEdit.type = 'button';
    btnEdit.className = 'btn';
    btnEdit.textContent = t('decklib.edit');
    btnEdit.addEventListener('click', () => {
      const collapsing = editingDeckId === d.id;
      editingDeckId = collapsing ? null : d.id;
      // 收起时保留草稿（重新展开同一卡组回填未保存内容）；
      // 草稿只在保存成功 / 删除该卡组 / 切到其他卡组编辑时清空
      if (!collapsing && deckEditDraft && deckEditDraft.id !== d.id) deckEditDraft = null;
      renderDeckLib();
    });

    const btnDel = document.createElement('button');
    btnDel.type = 'button';
    btnDel.className = 'btn danger';
    btnDel.textContent = t('decklib.delete');
    btnDel.addEventListener('click', async () => {
      if (!confirm(t('decklib.deleteConfirm'))) return;
      try {
        const res = await api.deckLibDelete(d.id);
        if (!res.ok) {
          setDeckLibMsg(false, t('decklib.err'));
          return;
        }
      } catch {
        setDeckLibMsg(false, t('decklib.err'));
        return;
      }
      if (editingDeckId === d.id) editingDeckId = null;
      // 收起态也可能留有该卡组的草稿，一并清理
      if (deckEditDraft?.id === d.id) deckEditDraft = null;
      expandedAnalyzeIds.delete(d.id);
      await reloadDeckLib();
    });

    actions.append(btnUse, btnCopy, btnAnalyze, btnEdit, btnDel);
    body.append(actions);

    if (expandedAnalyzeIds.has(d.id)) {
      body.append(renderAnalysisPanel(deckAnalysisCache.get(d.code)));
    }

    if (editingDeckId === d.id) {
      const form = document.createElement('div');
      form.className = 'decklib-edit-form';
      const draft = deckEditDraft && deckEditDraft.id === d.id ? deckEditDraft : null;

      const labName = document.createElement('label');
      labName.textContent = t('decklib.editName');
      const inpName = document.createElement('input');
      inpName.type = 'text';
      inpName.value = draft ? draft.name : d.name;

      const labTags = document.createElement('label');
      labTags.textContent = t('decklib.tags');
      const inpTags = document.createElement('input');
      inpTags.type = 'text';
      inpTags.value = draft ? draft.tags : d.tags.join(', ');

      const labNotes = document.createElement('label');
      labNotes.textContent = t('decklib.notes');
      const inpNotes = document.createElement('textarea');
      inpNotes.rows = 2;
      inpNotes.value = draft ? draft.notes : d.notes;

      // 输入即记草稿：中途重建（如战绩刷新联动）时回填，未保存内容不被旧值覆盖
      const saveDraft = () => {
        deckEditDraft = {
          id: d.id,
          name: inpName.value,
          tags: inpTags.value,
          notes: inpNotes.value,
        };
      };
      inpName.addEventListener('input', saveDraft);
      inpTags.addEventListener('input', saveDraft);
      inpNotes.addEventListener('input', saveDraft);

      // 焦点移出整个编辑表单（relatedTarget 不在表单内）时补渲染：
      // 编辑期间为保焦点被跳过的重建（matchesRev / deckLib 变化）在此兜底，不再一直显示旧值
      form.addEventListener('focusout', (e) => {
        const to = e.relatedTarget as Node | null;
        if (to && form.contains(to)) return;
        scheduleRender();
      });

      const saveBtn = document.createElement('button');
      saveBtn.type = 'button';
      saveBtn.className = 'btn primary';
      saveBtn.textContent = t('decklib.save');
      saveBtn.addEventListener('click', async () => {
        saveDraft();
        const tags = inpTags.value
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter(Boolean);
        saveBtn.disabled = true;
        try {
          const res = await api.deckLibUpdate({
            id: d.id,
            patch: { name: inpName.value.trim() || d.name, tags, notes: inpNotes.value },
          });
          if (!res.ok) {
            setDeckLibMsg(false, t('decklib.err'));
            return;
          }
          editingDeckId = null;
          deckEditDraft = null;
          setDeckLibMsg(true, t('decklib.saved'));
          await reloadDeckLib();
        } catch {
          // 保留 editingDeckId + deckEditDraft，用户可重试且不会丢稿。
          setDeckLibMsg(false, t('decklib.err'));
        } finally {
          saveBtn.disabled = false;
        }
      });

      form.append(labName, inpName, labTags, inpTags, labNotes, inpNotes, saveBtn);
      body.append(form);
    }

    item.append(bar, body);
    list.append(item);
  }
  restoreScrollTop($('#content'), contentScroll);
}

async function reloadDeckLib(): Promise<void> {
  deckLibCache = await api.deckLibList();
  deckLibLoaded = true;
  renderDeckLib();
}

/* ---------- 战绩页 ---------- */
const MATCH_COL_COUNT = 7; // 与 matchRecord.MATCH_COL_COUNT 同口径

/** 出牌列表；旧记录无数据时显示占位 */
function renderPlayedList(
  cards: { cardId: string; name: string; count: number }[] | undefined,
): HTMLElement {
  if (!cards || cards.length === 0) {
    const p = document.createElement('p');
    p.className = 'hint';
    p.textContent = t('matches.noDetail');
    return p;
  }
  const ul = document.createElement('ul');
  ul.className = 'match-played-list';
  for (const c of cards) {
    const li = document.createElement('li');
    li.textContent = `${c.name} ×${c.count}`; // playedCardLine
    li.title = c.name;
    ul.append(li);
  }
  return ul;
}

/** 展开行的逐步回放游标；缺省 = 显示全部 */
const matchReplayStep = new Map<string, number>();
let matchReplayPlayTimer: number | null = null;
let matchReplayPlayKey = '';
let matchReplayFocus = '';

function stopMatchReplayPlay(): void {
  if (matchReplayPlayTimer != null) {
    window.clearInterval(matchReplayPlayTimer);
    matchReplayPlayTimer = null;
  }
  matchReplayPlayKey = '';
}

/** 与 matchRecord.playsThroughStep 同口径 */
function playsThroughStep<T extends { side: string }>(
  events: readonly T[],
  step: number,
  side: string,
): T[] {
  const slice = step < 0 ? events : events.slice(0, Math.max(0, step + 1));
  return slice.filter((ev) => ev.side === side);
}

/** 与 matchRecord.countPlaysByCard 同口径 */
function countPlaysByCard(
  plays: readonly { cardId: string; name: string }[],
): { cardId: string; name: string; count: number }[] {
  const map = new Map<string, { cardId: string; name: string; count: number }>();
  for (const p of plays) {
    const cur = map.get(p.cardId);
    if (cur) cur.count++;
    else map.set(p.cardId, { cardId: p.cardId, name: p.name, count: 1 });
  }
  return [...map.values()];
}

function renderMatchTimeline(
  events: MatchTimelinePlay[] | undefined,
  recordKey?: string,
): HTMLElement | null {
  if (!events) return null;
  const wrap = document.createElement('div');
  wrap.className = 'match-timeline';
  const title = document.createElement('h3');
  title.textContent = t('matches.timeline');
  wrap.append(title);
  if (events.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'hint';
    empty.textContent = t('matches.timelineEmpty');
    wrap.append(empty);
    return wrap;
  }
  const stepping = recordKey != null && matchReplayStep.has(recordKey);
  const step = stepping
    ? Math.max(0, Math.min(events.length - 1, matchReplayStep.get(recordKey)!))
    : -1;
  if (recordKey) {
    const bar = document.createElement('div');
    bar.className = 'match-replay-bar';
    const toggle = document.createElement('button');
    toggle.type = 'button';
    toggle.className = 'btn';
    toggle.textContent = stepping ? t('matches.replayAll') : t('matches.replay');
    toggle.addEventListener('click', () => {
      if (stepping) {
        stopMatchReplayPlay();
        matchReplayStep.delete(recordKey);
        if (matchReplayFocus === recordKey) matchReplayFocus = '';
      } else {
        matchReplayStep.set(recordKey, 0);
        matchReplayFocus = recordKey;
      }
      lastFp.matches = '';
      renderMatches();
    });
    bar.append(toggle);
    if (stepping) {
      const prev = document.createElement('button');
      prev.type = 'button';
      prev.className = 'btn';
      prev.textContent = t('matches.replayPrev');
      prev.disabled = step <= 0;
      prev.addEventListener('click', () => {
        matchReplayFocus = recordKey;
        matchReplayStep.set(recordKey, Math.max(0, step - 1));
        lastFp.matches = '';
        renderMatches();
      });
      const next = document.createElement('button');
      next.type = 'button';
      next.className = 'btn';
      next.textContent = t('matches.replayNext');
      next.disabled = step >= events.length - 1;
      next.addEventListener('click', () => {
        matchReplayFocus = recordKey;
        matchReplayStep.set(recordKey, Math.min(events.length - 1, step + 1));
        lastFp.matches = '';
        renderMatches();
      });
      const pos = document.createElement('span');
      pos.className = 'hint';
      pos.textContent = fmt('matches.replayStep', { n: step + 1, total: events.length });
      bar.append(prev, next, pos);
      const turns = [...new Set(events.map((ev) => ev.turn))];
      if (turns.length > 1) {
        const jump = document.createElement('select');
        jump.setAttribute('aria-label', t('matches.replayTurn'));
        for (const turn of turns) {
          const opt = document.createElement('option');
          opt.value = String(turn);
          opt.textContent = fmt('matches.timelineTurn', { n: turn });
          jump.append(opt);
        }
        const currentTurn = events[step]?.turn;
        if (currentTurn != null) jump.value = String(currentTurn);
        jump.addEventListener('change', () => {
          const want = Number(jump.value);
          const idx = events.findIndex((ev) => ev.turn === want);
          if (idx >= 0) matchReplayStep.set(recordKey, idx);
          lastFp.matches = '';
          renderMatches();
        });
        bar.append(jump);
      }
      const playing = matchReplayPlayKey === recordKey && matchReplayPlayTimer != null;
      const play = document.createElement('button');
      play.type = 'button';
      play.className = 'btn';
      play.textContent = playing ? t('matches.replayPause') : t('matches.replayPlay');
      play.addEventListener('click', () => {
        if (playing) {
          stopMatchReplayPlay();
          lastFp.matches = '';
          renderMatches();
          return;
        }
        stopMatchReplayPlay();
        matchReplayPlayKey = recordKey;
        matchReplayPlayTimer = window.setInterval(() => {
          const cur = matchReplayStep.get(recordKey) ?? 0;
          if (cur >= events.length - 1) {
            stopMatchReplayPlay();
            lastFp.matches = '';
            renderMatches();
            return;
          }
          matchReplayStep.set(recordKey, cur + 1);
          lastFp.matches = '';
          renderMatches();
        }, 900);
        lastFp.matches = '';
        renderMatches();
      });
      bar.append(play);
    }
    wrap.append(bar);
  }
  const list = document.createElement('div');
  list.className = 'match-timeline-list';
  let lastTurn = Number.NaN;
  events.forEach((ev, i) => {
    if (ev.turn !== lastTurn) {
      lastTurn = ev.turn;
      const turn = document.createElement('div');
      turn.className = 'match-timeline-turn';
      turn.textContent = fmt('matches.timelineTurn', { n: ev.turn });
      if (recordKey) {
        turn.tabIndex = 0;
        turn.addEventListener('click', () => {
          matchReplayStep.set(recordKey, i);
          lastFp.matches = '';
          renderMatches();
        });
      }
      list.append(turn);
    }
    const row = document.createElement('div');
    row.className = 'match-timeline-play ' + (ev.side === 'me' ? 'me' : 'opp');
    if (stepping && i > step) row.classList.add('dim');
    if (stepping && i === step) row.classList.add('current');
    row.dataset.cardId = ev.cardId;
    const side = document.createElement('span');
    side.className = 'side';
    side.textContent = ev.side === 'me' ? t('matches.timelineMe') : t('matches.timelineOpp');
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = ev.name;
    row.append(side, name);
    list.append(row);
  });
  wrap.append(list);
  if (stepping) {
    const through = document.createElement('div');
    through.className = 'match-replay-through';
    const head = document.createElement('div');
    head.className = 'hint';
    head.textContent = t('matches.replayThrough');
    through.append(head);
    for (const side of ['me', 'opp'] as const) {
      const cards = countPlaysByCard(playsThroughStep(events, step, side));
      if (!cards.length) continue;
      const label = document.createElement('div');
      label.className = 'hint';
      label.textContent = side === 'me' ? t('matches.replayMine') : t('matches.replayOpp');
      through.append(label, renderPlayedList(cards));
    }
    wrap.append(through);
  }
  return wrap;
}

function renderMatchDetailRow(m: MatchRecord): HTMLTableRowElement {
  const tr = document.createElement('tr');
  tr.className = 'match-detail-row';
  const recordKey = matchRecordKey(m);
  tr.dataset.matchKey = recordKey;
  const td = document.createElement('td');
  td.colSpan = MATCH_COL_COUNT;
  td.className = 'match-detail';

  // 卡组名（竞技场空名 → 模式名）；无名字且非竞技场则不占行
  const deckLabel = displayDeckName(m.deckName, m.gameType);
  if (deckLabel) {
    const deckLine = document.createElement('div');
    deckLine.className = 'match-deck-name';
    deckLine.textContent = deckLabel;
    td.append(deckLine);
  }

  // 格式（标准/狂野/经典/扭曲）；旧记录缺 formatType 或未知格式时不占行
  if (m.formatType && m.formatType !== 'FT_UNKNOWN') {
    // matchFormatKnown
    const ftLine = document.createElement('div');
    ftLine.className = 'match-format-line';
    ftLine.textContent = `${tOr('matches.format', 'Format')}：${tEnum('ft', m.formatType)}`;
    td.append(ftLine);
  }
  if (m.coinPlay === 'play' || m.coinPlay === 'coin') {
    const coinLine = document.createElement('div');
    coinLine.className = 'match-format-line';
    coinLine.textContent = `${t('matches.coinPlay')}：${t(
      m.coinPlay === 'play' ? 'matches.filter.play' : 'matches.filter.coin',
    )}`;
    td.append(coinLine);
  }

  const timeline = renderMatchTimeline(m.timeline, recordKey);
  if (timeline) td.append(timeline);

  const actions = document.createElement('div');
  actions.className = 'btn-row';
  if (m.oppPlayed?.length) {
    const importOpp = document.createElement('button');
    importOpp.type = 'button';
    importOpp.className = 'btn';
    importOpp.textContent = t('matches.importOppDeck');
    importOpp.addEventListener('click', () => {
      const key = matchRecordKey(m);
      void api.importOppFromMatch(key).then((res) => {
        importOpp.textContent = res.ok ? t('matches.importOppOk') : t('matches.importOppFail');
      });
    });
    actions.append(importOpp);
  }
  const exportReplay = document.createElement('button');
  exportReplay.type = 'button';
  exportReplay.className = 'btn';
  exportReplay.textContent = t('matches.exportReplay');
  exportReplay.addEventListener('click', () => {
    void api.exportMatchReplay(matchRecordKey(m));
  });
  actions.append(exportReplay);
  if (m.bgLastCombat && (m.bgLastCombat.mine.length || m.bgLastCombat.opp.length)) {
    const copyBoard = document.createElement('button');
    copyBoard.type = 'button';
    copyBoard.className = 'btn';
    copyBoard.textContent = t('matches.copyBoard');
    copyBoard.addEventListener('click', () => {
      const json = JSON.stringify({ v: 1, ...m.bgLastCombat });
      void navigator.clipboard.writeText(json).then(
        () => {
          copyBoard.textContent = t('matches.copyBoardOk');
        },
        () => {
          copyBoard.textContent = t('matches.copyBoardFail');
        },
      );
    });
    actions.append(copyBoard);
  }
  td.append(actions);

  const grid = document.createElement('div');
  grid.className = 'match-detail-grid';

  const myCol = document.createElement('div');
  const myTitle = document.createElement('h3');
  myTitle.textContent = t('matches.myPlayed');
  myCol.append(myTitle, renderPlayedList(m.myPlayed));

  const oppCol = document.createElement('div');
  const oppTitle = document.createElement('h3');
  oppTitle.textContent = t('matches.oppPlayed');
  oppCol.append(oppTitle, renderPlayedList(m.oppPlayed));

  const noteCol = document.createElement('div');
  noteCol.className = 'match-note-wrap';
  const noteTitle = document.createElement('h3');
  noteTitle.textContent = t('matches.note');
  const ta = document.createElement('textarea');
  ta.className = 'match-note';
  ta.rows = 4;
  ta.placeholder = t('matches.notePlaceholder');
  ta.value = m.note ?? '';
  const hint = document.createElement('span');
  hint.className = 'match-note-hint';
  hint.setAttribute('role', 'status');
  hint.setAttribute('aria-live', 'polite');
  ta.addEventListener('blur', () => {
    const value = ta.value;
    // 乐观更新缓存：保存期间若触发重建，新建的行也能拿到最新草稿而非旧值
    const rec = matchesCache.find((record) => matchRecordKey(record) === recordKey);
    const prevNote = rec?.note;
    if (rec) rec.note = value;
    void (async () => {
      try {
        const ok = await api.setMatchNote(recordKey, value);
        if (!ok) throw new Error('save failed');
      } catch {
        if (rec) rec.note = prevNote;
        hint.setAttribute('role', 'alert');
        hint.textContent = t('matches.noteSaveFailed');
        return;
      }
      hint.setAttribute('role', 'status');
      hint.textContent = t('matches.noteSaved');
      window.setTimeout(() => {
        if (hint.textContent === t('matches.noteSaved')) hint.textContent = '';
      }, 1600);
      // 同步摘要行的笔记标记
      const summary = [...document.querySelectorAll<HTMLTableRowElement>('tr.match-row')].find(
        (row) => row.dataset.matchKey === recordKey,
      );
      const mark = summary?.querySelector('.match-note-mark');
      const has = !!value.trim();
      summary?.classList.toggle('has-note', has);
      if (mark) (mark as HTMLElement).style.display = has ? '' : 'none';
      // 编辑期间被跳过的重建在此兜底补上（fp 未变则直接跳过，不打断保存提示）
      renderMatches();
    })();
  });
  // 明细内点击不触发行折叠
  td.addEventListener('click', (e) => e.stopPropagation());
  noteCol.append(noteTitle, ta, hint);

  grid.append(myCol, oppCol, noteCol);
  td.append(grid);
  tr.append(td);
  return tr;
}

function renderMatches(): void {
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    rev: matchesRev,
    filters: [
      ($('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '',
      ($('#match-filter-class') as HTMLSelectElement | null)?.value ?? '',
      ($('#match-filter-result') as HTMLSelectElement | null)?.value ?? '',
      ($('#match-filter-format') as HTMLSelectElement | null)?.value ?? '',
      ($('#match-filter-month') as HTMLSelectElement | null)?.value ?? '',
      ($('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '',
      matchOppNameQuery(),
      ($('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '',
    ],
    expanded: [...expandedMatchKeys],
    replay: [...matchReplayStep.entries()],
  });
  if (fp === lastFp.matches) return;
  // 笔记编辑中：跳过整表重建，保住焦点/光标与未保存草稿；fp 不落盘，blur 保存后兜底补渲染
  if (matchNoteEditing()) return;
  lastFp.matches = fp;
  // 重建会瞬时清空整表使 #content 滚动位置钳到 0：重建前后保持（P2-15a）
  preserveScrollTop($('#content'), renderMatchesContent);
  reconcileMainCardPop();
}

function renderMatchesContent(): void {
  if (!state) return;
  refreshMatchFilters();
  const body = $('#matches-body');
  body.innerHTML = '';
  const empty = $('#matches-empty');
  const wr = $('#winrate');
  const table = $('#matches-table');
  const clickHint = $('#matches-click-hint');
  const cap = $('#matches-cap');
  const more = $('#btn-matches-more') as HTMLButtonElement;
  const filtered = filteredMatches();
  const recs = [...filtered].reverse();
  const summary = matchesSummaryKey === matchFilterKey() ? matchesSummary : null;
  const hasRows = recs.length > 0;
  empty.style.display = hasRows ? 'none' : '';
  empty.textContent = matchesCache.length ? t('matches.emptyFiltered') : t('matches.empty'); // matchesEmptyKey
  table.style.display = hasRows ? '' : 'none';
  clickHint.style.display = hasRows ? '' : 'none';
  more.classList.toggle(
    'hidden',
    recs.length <= matchesDisplayLimit && matchesCache.length >= matchesTotal, // matchesMoreHidden
  );

  const localWl = wlOf(filtered);
  const w = summary?.w ?? localWl.w;
  const l = summary?.l ?? localWl.l;
  const tied = summary?.tied ?? localWl.tied;
  const total = summary?.total ?? localWl.total;
  const decided = w + l;
  const rate = decided ? Math.round((w / decided) * 100) : 0;
  wr.textContent = total
    ? tied
      ? fmt('matches.winrateWithTies', { rate, won: w, lost: l, tied, decided, total })
      : fmt('matches.winrate', { rate, won: w, total: decided })
    : '';
  renderMatchCharts(filtered, summary ?? undefined);

  const shown = recs.slice(0, matchesDisplayLimit);
  if (recs.length > matchesDisplayLimit || matchesCache.length < matchesTotal) {
    cap.classList.remove('hidden');
    cap.textContent = fmt('matches.showingLatest', {
      n: shown.length,
      total: summary?.total ?? Math.max(recs.length, matchesTotal),
    });
  } else {
    cap.classList.add('hidden');
    cap.textContent = '';
  }

  for (const m of shown) {
    const recordKey = matchRecordKey(m);
    const tr = document.createElement('tr');
    tr.className = 'match-row';
    tr.dataset.matchKey = recordKey;
    const hasNote = !!(m.note && m.note.trim()); // matchRowHasNote
    if (hasNote) tr.classList.add('has-note');
    if (expandedMatchKeys.has(recordKey)) tr.classList.add('expanded');

    const isBg = isBattlegroundsMatch(m);
    const resultText =
      isBg && m.bgPlace != null
        ? fmt('matches.bgPlace', { n: m.bgPlace })
        : tEnum('result', m.result);
    const resultCls = m.result === 'WON' ? 'win' : m.result === 'LOST' ? 'loss' : '';
    const oppText = isBg
      ? t('matches.bgLobby')
      : `${tEnum('class', m.oppClass)}${m.oppName ? ` (${m.oppName.split('#')[0]})` : ''}`;

    const cells: [string, string?][] = [
      [fmtTime(m.ts)],
      [tEnum('gt', m.gameType)],
      [tEnum('class', m.myClass)],
      [oppText],
      [resultText, resultCls],
      [String(m.turns)],
      [m.durationSec ? fmtDuration(m.durationSec) : '—'],
    ];
    cells.forEach(([text, cls], i) => {
      const td = document.createElement('td');
      if (i === 0) {
        const span = document.createElement('span');
        span.textContent = text;
        td.append(span);
        const mark = document.createElement('span');
        mark.className = 'match-note-mark';
        mark.title = t('matches.hasNote');
        mark.textContent = '✎';
        mark.style.display = hasNote ? '' : 'none';
        td.append(mark);
      } else {
        td.textContent = text;
      }
      if (i === 3) td.title = text;
      if (cls) td.className = cls;
      tr.append(td);
    });

    tr.addEventListener('click', () => {
      if (expandedMatchKeys.has(recordKey)) expandedMatchKeys.delete(recordKey);
      else expandedMatchKeys.add(recordKey);
      renderMatches();
    });
    body.append(tr);

    if (expandedMatchKeys.has(recordKey)) {
      body.append(renderMatchDetailRow(m));
    }
  }
}

function scheduleMatchesRetry(): void {
  if (matchesRetryTimer != null) return;
  const delay = matchesRetryDelayMs;
  matchesRetryTimer = window.setTimeout(() => {
    matchesRetryTimer = null;
    void maybeRefetchMatches(true);
  }, delay);
  matchesRetryDelayMs = Math.min(30_000, delay * 2);
}

async function maybeRefetchMatches(force = false): Promise<void> {
  if (!state) return;
  const streamerMode = !!state.settings.streamerMode;
  const result = state.game.result ?? '';
  const enteredTerminal = !!result && result !== matchesLastResult;
  matchesLastResult = result;
  const modeChanged = matchesLastRequestedStreamerMode !== streamerMode;
  matchesLastRequestedStreamerMode = streamerMode;
  // 初始一次、主播模式切换一次、每局首次进入终局一次；清场/开局不再重复拉全量历史。
  if (!force && matchesLoaded && !modeChanged && !enteredTerminal) return;
  const reason = force
    ? `force:${state.matchesRevision}`
    : !matchesLoaded
      ? 'initial'
      : modeChanged
        ? 'privacy'
        : `result:${result}`;
  const filterKey = matchFilterKey();
  const key = `${reason}|${streamerMode ? 1 : 0}|${filterKey}`;
  if (key === matchesKey) return;
  matchesKey = key;
  const seq = ++matchesFetchSeq;
  // 隐私边界优先：切入主播模式后，在脱敏 IPC 返回前绝不保留旧的真实 BattleTag DOM/缓存。
  if (streamerMode && matchesCacheStreamerMode !== true) {
    matchesCache = [];
    matchesRev++;
    renderMatches();
  }
  try {
    const page = await api.getMatchPage({
      offset: 0,
      limit: 200,
      ...matchFilterQuery(),
    });
    if (
      seq !== matchesFetchSeq ||
      !!state?.settings.streamerMode !== streamerMode ||
      filterKey !== matchFilterKey()
    ) {
      return;
    }
    matchesCache = page.records;
    matchesTotal = page.total || page.records.length;
    matchesDisplayLimit = 200;
    matchesLoaded = true;
    matchesCacheStreamerMode = streamerMode;
    if (matchesRetryTimer != null) {
      window.clearTimeout(matchesRetryTimer);
      matchesRetryTimer = null;
    }
    matchesRetryDelayMs = 1000;
    matchesKey = '';
    matchesRev++;
    renderMatches();
    void refreshMatchSummary();
    if (deckLibLoaded) renderDeckLib();
    syncActionButtons();
  } catch {
    if (seq !== matchesFetchSeq) return;
    // 允许后续 state/render 重试；主播模式下继续保持空缓存，绝不回显未脱敏旧值。
    matchesKey = '';
    matchesLoaded = false;
    if (streamerMode) {
      matchesCache = [];
      matchesCacheStreamerMode = true;
      matchesRev++;
      renderMatches();
    }
    scheduleMatchesRetry();
  }
}

/* ---------- 竞技场页 ---------- */
/** 已选牌费用汇总为 0–7+ 八档（与 deckAnalysis.picksToCurve 同口径） */
function picksToCurve(picks: { cost: number }[]): number[] {
  const curve = [0, 0, 0, 0, 0, 0, 0, 0];
  for (const p of picks) {
    const c = Number(p.cost);
    const bucket = !Number.isFinite(c) || c < 0 ? 0 : Math.min(7, Math.floor(c));
    curve[bucket]++;
  }
  return curve;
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
  const modeLabel =
    run.statsMode === 'underground'
      ? tOr('arena.mode.underground', 'Underground')
      : run.statsMode === 'normal'
        ? tOr('arena.mode.normal', 'Arena')
        : '';
  picked.textContent = modeLabel
    ? `${fmt('arena.picked', { n: run.picks.length })} · ${modeLabel}`
    : fmt('arena.picked', { n: run.picks.length });
  const mode = document.createElement('select');
  mode.className = 'arena-mode-select';
  mode.title = t('arena.mode.choose');
  for (const [value, label] of [
    ['', t('arena.mode.choose')],
    ['normal', t('arena.mode.normal')],
    ['underground', t('arena.mode.underground')],
  ] as const) {
    const option = document.createElement('option');
    option.value = value;
    option.textContent = label;
    option.selected = (run.mode ?? '') === value;
    mode.append(option);
  }
  mode.addEventListener('change', async () => {
    const selected = mode.value;
    if (selected !== 'normal' && selected !== 'underground') return;
    const previous = run.mode ?? '';
    mode.disabled = true;
    try {
      const changed = await api.setArenaMode(run.id, selected);
      if (!changed) mode.value = previous;
      else scheduleArenaRefetch();
    } catch {
      mode.value = previous;
    } finally {
      mode.disabled = false;
    }
  });
  const chart = mkCurveChart(picksToCurve(run.picks), 'arena.curveTitle');
  chart.classList.add('arena-curve');
  wrap.append(picked, mode, chart);
  return wrap;
}

/** 与 arenaPickScore.arenaOfferPreferLive 同口径：直播三选一优先于 run 快照 */
function currentArenaOffer(run: ArenaRunVM): ArenaOfferVM | undefined {
  return state?.hs.arenaOffer ?? run.offer;
}

function mkArenaOfferPanel(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-offer';
  const title = document.createElement('div');
  title.className = 'arena-offer-title';
  const offerHead = currentArenaOffer(run);
  const ctxLabel =
    offerHead?.statsContext && offerHead.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: t(`class.${offerHead.statsContext.toUpperCase()}`) })
      : offerHead?.cards.length
        ? t('arena.statsGlobal')
        : '';
  title.textContent = ctxLabel ? `${t('arena.offerTitle')} · ${ctxLabel}` : t('arena.offerTitle');
  wrap.append(title);

  const offer = currentArenaOffer(run);
  if (!offer?.cards.length) {
    const empty = document.createElement('p');
    empty.className = 'empty-state empty-state-inline';
    if (!state?.settings.memoryReaderEnabled) empty.textContent = t('arena.offerNeedMemory');
    else if (!state.settings.cloudStatsEnabled) empty.textContent = t('arena.offerNeedCloud');
    else empty.textContent = t('arena.offerWaiting');
    wrap.append(empty);
    return wrap;
  }

  const list = document.createElement('div');
  list.className = 'deck-list arena-picks arena-offer-list';
  for (const p of offer.cards) {
    let pct = '';
    let pctClass = '';
    if (p.wr != null && Number.isFinite(p.wr)) {
      pct = fmt('cloud.wr', { n: Math.round(p.wr) });
      pctClass = wrTone(p.wr);
    }
    const row = mkDeckRow({
      cost: p.cost,
      name: p.name || p.cardId,
      right: p.recommended
        ? t('arena.offerRecommended')
        : p.rankScore != null
          ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) })
          : '',
      pct,
      pctClass,
      cardId: p.cardId,
    });
    if (p.recommended) row.classList.add('arena-offer-best');
    if (p.lowData) row.classList.add('arena-offer-low-data');
    if (p.isPackageCard) {
      row.classList.add('arena-offer-package');
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      row.append(mark);
    }
    const pctEl = row.querySelector('.pct') as HTMLElement | null;
    if (pctEl && p.wr != null) {
      const source = p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr');
      const bits = [
        source,
        p.n != null ? fmt('meta.sampleN', { n: p.n }) : '',
        p.playedWr != null
          ? `${t('arena.refPlayedWr')} ${Math.round(p.playedWr)}%${p.playedN != null ? ` (${p.playedN})` : ''}`
          : '',
        p.pickRate != null ? `${t('arena.refPickRate')} ${Math.round(p.pickRate)}%` : '',
        p.pickRateHighWins != null
          ? `${t('arena.refPickRateHigh')} ${Math.round(p.pickRateHighWins)}%`
          : '',
        p.pickRateImpact != null
          ? fmt('arena.offerPickRateImpact', { n: p.pickRateImpact.toFixed(1) })
          : '',
        p.deckImpact != null ? fmt('arena.offerDeckImpact', { n: p.deckImpact.toFixed(1) }) : '',
        p.projectedDeckScore != null
          ? fmt('arena.offerProjected', { n: p.projectedDeckScore.toFixed(1) })
          : '',
        p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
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
      ].filter(Boolean);
      pctEl.title = bits.join(' · ');
    }
    if (p.pickRate != null && Number.isFinite(p.pickRate)) {
      const pr = document.createElement('span');
      pr.className = 'arena-ref-pr';
      pr.textContent = `${Math.round(p.pickRate)}%`;
      pr.title = t('arena.refPickRate');
      row.append(pr);
    }
    list.append(row);
  }
  wrap.append(list);
  if (!offer.cards.some((c) => c.wr != null) && !state?.settings.cloudStatsEnabled) {
    const hint = document.createElement('p');
    hint.className = 'empty-state empty-state-inline';
    hint.textContent = t('arena.offerNeedCloud');
    wrap.append(hint);
  }
  return wrap;
}

/** 进行中 run：可折叠高胜率选牌参考 */
function mkArenaRefPanel(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-ref' + (arenaRefCollapsed ? ' collapsed' : '');

  const head = document.createElement('button');
  head.type = 'button';
  head.className = 'arena-ref-head';
  const title = document.createElement('span');
  title.className = 'arena-ref-title';
  title.textContent = `${arenaRefCollapsed ? '▸' : '▾'} ${t('arena.refTitle')}`;
  const sub = document.createElement('span');
  sub.className = 'arena-ref-sub';
  const statsMode =
    run.statsMode === 'underground'
      ? tOr('arena.mode.underground', 'Underground')
      : tOr('arena.mode.normal', 'Arena');
  sub.textContent = run.refCards?.length
    ? `${fmt('arena.refSub', { klass: arenaRefKlassLabel(run) })} · ${statsMode}`
    : t('arena.refUnavailable');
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
    const empty = document.createElement('p');
    empty.className = 'empty-state empty-state-inline';
    empty.textContent = t('arena.refEmpty');
    body.append(empty);
  } else {
    const list = document.createElement('div');
    list.className = 'deck-list arena-picks arena-ref-list';
    for (const p of cards) {
      const row = mkDeckRow({
        cost: p.cost,
        name: p.name || p.cardId,
        right: '',
        pct: fmt('cloud.wr', { n: Math.round(p.wr) }),
        pctClass: wrTone(p.wr),
        cardId: p.cardId,
      });
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        const source = p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr');
        const samples = [
          p.n > 0 && Number.isFinite(p.n) ? fmt('meta.sampleN', { n: p.n }) : '',
          p.offeredN > 0 && Number.isFinite(p.offeredN)
            ? fmt('arena.offeredN', { n: p.offeredN })
            : '',
        ].filter(Boolean);
        pct.title = [source, ...samples].join(' · ');
      }
      if (p.pickRate != null && Number.isFinite(p.pickRate)) {
        const pr = document.createElement('span');
        pr.className = 'arena-ref-pr';
        pr.textContent = `${Math.round(p.pickRate)}%`;
        pr.title = t('arena.refPickRate');
        row.append(pr);
      }
      list.append(row);
    }
    body.append(list);
  }
  wrap.append(body);
  return wrap;
}

/** 与 main arenaSeasonStartTs 同口径：有补丁日用补丁日，否则近 30 天。 */
function arenaSeasonFromRuns(
  runs: ArenaRunVM[],
  startTs?: number,
): NonNullable<AppState['hs']['arenaSeason']> | undefined {
  const now = Date.now();
  const start =
    startTs != null && Number.isFinite(startTs) && startTs > 0 && startTs <= now
      ? startTs
      : now - 30 * 24 * 60 * 60 * 1000;
  let games = 0;
  let wins = 0;
  let losses = 0;
  let winSum = 0;
  let done = 0;
  let scoreSum = 0;
  let scoreN = 0;
  let highWins = 0;
  for (const run of runs) {
    if (run.startTs < start) continue;
    games++;
    wins += Math.max(0, run.wins);
    losses += Math.max(0, run.losses);
    if (run.done) {
      done++;
      winSum += Math.max(0, run.wins);
    }
    if (run.score != null && Number.isFinite(run.score)) {
      scoreSum += run.score;
      scoreN++;
    }
    if (run.wins >= 10) highWins++;
  }
  if (games === 0) return undefined;
  const out: NonNullable<AppState['hs']['arenaSeason']> = {
    games,
    wins,
    losses,
    highWins,
    startTs: start,
  };
  if (done > 0) out.avgWins = Math.round((winSum / done) * 10) / 10;
  if (scoreN > 0) out.avgScore = Math.round((scoreSum / scoreN) * 10) / 10;
  return out;
}

function renderArena(): void {
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    rev: arenaRev,
    showAll: arenaShowAll,
    refCollapsed: arenaRefCollapsed,
    offer: state.hs.arenaOffer ?? null,
    mem: !!state.settings.memoryReaderEnabled,
    cloud: !!state.settings.cloudStatsEnabled,
    classLadder: state.cloud?.arenaClasses ?? null,
    seasonStart: state.hs.arenaSeason?.startTs ?? 0,
  });
  if (fp === lastFp.arena) return;
  lastFp.arena = fp;
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const contentScroll = $('#content').scrollTop;
  const list = $('#arena-list');
  const empty = $('#arena-empty');
  const legend = $('#arena-legend');
  list.innerHTML = '';
  // 竞技场列表可达数千行卡牌：tile 背景懒加载（P2-15c）
  arenaTiles.reset();
  activeTileLoader = arenaTiles;
  empty.style.display = arenaCache.length ? 'none' : '';
  legend.classList.toggle('hidden', !arenaCache.length);

  const season =
    arenaSeasonFromRuns(arenaCache, state.hs.arenaSeason?.startTs) ?? state.hs.arenaSeason;
  const oldSeason = list.querySelector('.arena-season');
  if (oldSeason) oldSeason.remove();
  if (season && season.games > 0) {
    const bar = document.createElement('div');
    bar.className = 'arena-season';
    bar.textContent = [
      fmt('arena.seasonGames', { n: season.games }),
      fmt('arena.record', { w: season.wins, l: season.losses }),
      season.avgWins != null ? fmt('arena.seasonAvgWins', { n: season.avgWins }) : '',
      season.avgScore != null ? fmt('arena.seasonAvgScore', { n: season.avgScore }) : '',
      season.highWins ? fmt('arena.seasonHighWins', { n: season.highWins }) : '',
    ]
      .filter(Boolean)
      .join(' · ');
    list.append(bar);
  }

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
      for (const row of rows.slice(0, 12)) {
        const line = document.createElement('div');
        line.className = 'row';
        const klass = tEnum('class', row.playerClass.toUpperCase());
        line.textContent = fmt('arena.classLadderLine', {
          klass,
          wr: row.wr.toFixed(1),
          n: row.games,
        });
        box.append(line);
      }
      list.append(box);
    };
    mkLadder('arena.classLadderUg', ladders.underground);
    mkLadder('arena.classLadderNormal', ladders.normal);
  }

  const high = arenaCache
    .filter((r) => r.wins >= 10)
    .sort((a, b) => b.wins - a.wins || (b.score ?? 0) - (a.score ?? 0));
  if (high.length) {
    const wrap = document.createElement('div');
    wrap.className = 'arena-high-wins';
    const hi = document.createElement('div');
    hi.className = 'arena-season';
    hi.textContent = fmt('arena.highWinList', { n: high.length });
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
        arenaShowAll = true;
        const target = list.querySelector(`[data-run-id="${CSS.escape(run.id)}"]`);
        if (target) {
          target.scrollIntoView({ block: 'nearest' });
          return;
        }
        lastFp.arena = '';
        renderArena();
        list.querySelector(`[data-run-id="${CSS.escape(run.id)}"]`)?.scrollIntoView({
          block: 'nearest',
        });
      });
      wrap.append(row);
    }
    list.append(wrap);
  }

  // 列表很长时默认只渲染前 N 条，减轻 DOM 压力
  const runs =
    arenaShowAll || arenaCache.length <= ARENA_LIST_LIMIT
      ? arenaCache
      : arenaCache.slice(0, ARENA_LIST_LIMIT);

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
    hero.textContent = run.heroName || run.heroCardId || t('arena.hero'); // arenaHeroLabel
    hero.title = hero.textContent;
    const rec = document.createElement('div');
    rec.className = 'arena-run-record';
    rec.textContent = fmt('arena.record', { w: run.wins, l: run.losses });
    if (run.score != null) {
      rec.textContent += ` · ${fmt('arena.runScore', { n: run.score.toFixed(1) })}`;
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
      card.append(mkArenaDraftMeta(run), mkArenaOfferPanel(run), mkArenaRefPanel(run));
    }

    const picksTitle = document.createElement('div');
    picksTitle.className = 'arena-picks-title';
    picksTitle.textContent = fmt('arena.picks', { n: run.picks.length });
    card.append(picksTitle);

    if (!run.picks.length) {
      const none = document.createElement('p');
      none.className = 'empty-state empty-state-inline';
      none.textContent = t('arena.noPicks');
      card.append(none);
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
        pctClass = wrTone(p.wr);
      }
      const row = mkDeckRow({
        cost: p.cost,
        name: p.name || p.cardId,
        right: p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
        pct,
        pctClass,
        cardId: p.cardId,
      });
      const pctEl = row.querySelector('.pct') as HTMLElement | null;
      if (pctEl && p.wr != null) {
        const source = p.wrKind === 'deck' ? t('arena.refDeckWr') : t('arena.refDrawnWr');
        const bits = [
          p.wrN
            ? fmtOr('arena.wrSample', '{source} · sample {n}', {
                source,
                n: Math.round(p.wrN),
              })
            : source,
          p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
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
        ].filter(Boolean);
        pctEl.title = bits.join(' · ');
      }
      picks.append(row);
    }
    card.append(picks);
    list.append(card);
  }

  if (!arenaShowAll && arenaCache.length > ARENA_LIST_LIMIT) {
    const more = document.createElement('button');
    more.type = 'button';
    more.className = 'btn arena-show-more';
    more.textContent = t('arena.showMore');
    more.addEventListener('click', () => {
      arenaShowAll = true;
      renderArena();
    });
    list.append(more);
  }
  activeTileLoader = null;
  restoreScrollTop($('#content'), contentScroll);
  reconcileMainCardPop();
}

async function maybeRefetchArena(force = false): Promise<void> {
  if (!state) return;
  const key = `${state.game.inGame}|${state.game.result ?? ''}|${matchesCache.length}`;
  if (!force && key === arenaKey && arenaLoaded) return;
  arenaKey = key;
  arenaCache = await api.getArenaRuns();
  arenaRev++;
  arenaLoaded = true;
  renderArena();
}

function scheduleArenaRefetch(): void {
  if (arenaRefetchTimer != null) window.clearTimeout(arenaRefetchTimer);
  arenaRefetchTimer = window.setTimeout(() => {
    arenaRefetchTimer = null;
    if (document.querySelector('#tab-arena.active')) void maybeRefetchArena(true);
    else arenaLoaded = false;
  }, 150);
}

/* ---------- 设置页 ---------- */
function renderSettings(): void {
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    settings: state.settings,
    httpReady: state.hs.httpOverlayReady ?? null,
    httpUrl: httpOverlayUrl,
    updateSrc: state.hs.updateSourceConfigured ?? null,
  });
  if (fp === lastFp.settings) return;
  lastFp.settings = fp;
  const s = state.settings;
  const setIfIdle = (el: HTMLInputElement | HTMLSelectElement, value: string) => {
    if (document.activeElement !== el) el.value = value;
  };
  /** 滑条 + 百分比标签成对回写：拖动中（滑条持焦）两者一起跳过，
      避免 bindRange input 里写入的本地预览标签被旧 settings 覆盖回旧值 */
  const setRangeIfIdle = (inputSel: string, labelSel: string, value: string, label: string) => {
    const el = $(inputSel) as HTMLInputElement;
    if (document.activeElement === el) return;
    el.value = value;
    $(labelSel).textContent = label;
  };
  setIfIdle($('#set-lang') as HTMLSelectElement, s.lang);
  ($('#set-overlay') as HTMLInputElement).checked = s.overlayEnabled;
  ($('#set-extra-windows') as HTMLInputElement).checked = s.extraWindows;
  ($('#set-showopp') as HTMLInputElement).checked = s.showOpponentPanel;
  ($('#set-autodetect') as HTMLInputElement).checked = s.autoDetectDeck;
  ($('#set-clickthrough') as HTMLInputElement).checked = s.clickThroughLocked;
  ($('#set-show-secrets') as HTMLInputElement).checked = s.showSecrets;
  ($('#set-show-opphand') as HTMLInputElement).checked = s.showOppHand;
  ($('#set-show-handmarks') as HTMLInputElement).checked = s.showOppHandMarks;
  ($('#set-show-counters') as HTMLInputElement).checked = s.showCounters;
  syncCounterModesUi(s);
  ($('#set-show-grave') as HTMLInputElement).checked = s.showGrave;
  ($('#set-show-timer') as HTMLInputElement).checked = s.showTimer;
  ($('#set-show-oppdeckguess') as HTMLInputElement).checked = s.showOppDeckGuess;
  ($('#set-show-effects') as HTMLInputElement).checked = s.showEffects;
  ($('#set-show-playorder') as HTMLInputElement).checked = s.showPlayOrder;
  ($('#set-show-bg') as HTMLInputElement).checked = s.showBgPanel;
  ($('#set-show-bgsim') as HTMLInputElement).checked = s.showBgSim !== false;
  ($('#set-notify-turn') as HTMLInputElement).checked = s.notifyTurnFlash;
  ($('#set-turn-sound') as HTMLInputElement).checked = s.turnSound;
  setRangeIfIdle(
    '#set-turn-volume',
    '#set-turn-volume-v',
    String(s.turnSoundVolume ?? 0.5),
    `${Math.round((s.turnSoundVolume ?? 0.5) * 100)}%`,
  );
  ($('#set-tray') as HTMLInputElement).checked = s.minimizeToTray;
  ($('#set-autolaunch') as HTMLInputElement).checked = s.autoLaunch;
  ($('#set-clipboard') as HTMLInputElement).checked = s.clipboardWatch;
  // 更新源未配置时禁用更新检查开关并给出提示
  const updEl = $('#set-updates') as HTMLInputElement;
  updEl.checked = s.checkUpdates;
  const updateSrcOk = !!state.hs.updateSourceConfigured;
  updEl.disabled = !updateSrcOk;
  const updHint = $('#set-updates-nosource');
  updHint.classList.toggle('hidden', updateSrcOk);
  if (!updateSrcOk) {
    updHint.textContent = tOr(
      'settings.checkUpdates.noSource',
      'Update source not configured; this feature is unavailable',
    );
  }
  // 好友对战计入战绩（默认 true）
  ($('#set-record-friendly') as HTMLInputElement).checked = s.recordFriendlyMatches !== false;
  $('#set-record-friendly-label').textContent = tOr(
    'settings.recordFriendly',
    'Count friendly matches in stats',
  );
  $('#set-record-friendly-hint').textContent = tOr(
    'settings.recordFriendlyHint',
    'When off, matches against friends are no longer recorded in stats',
  );
  ($('#set-streamer-mode') as HTMLInputElement).checked = !!s.streamerMode;
  ($('#set-streamer-mask-always') as HTMLInputElement).checked = !!s.streamerMaskAlways;
  ($('#set-obs-enabled') as HTMLInputElement).checked = s.obsEnabled;
  ($('#set-twitch') as HTMLInputElement).checked = !!s.twitchEnabled;
  ($('#set-http-overlay') as HTMLInputElement).checked = !!s.httpOverlayEnabled;
  ($('#set-cloud-stats') as HTMLInputElement).checked = !!s.cloudStatsEnabled;
  setIfIdle($('#set-constructed-rank') as HTMLSelectElement, s.constructedRank ?? 'legend-diamond');
  setIfIdle($('#set-constructed-time') as HTMLSelectElement, s.constructedTime ?? 'last-patch');
  setIfIdle($('#set-bg-time') as HTMLSelectElement, s.bgTimeSlice ?? 'last-patch');
  ($('#set-memory-reader') as HTMLInputElement).checked = !!s.memoryReaderEnabled;
  setIfIdle($('#set-hotkey') as HTMLInputElement, s.hotkeyToggleOverlay);
  setRangeIfIdle(
    '#set-scale',
    '#set-scale-v',
    String(s.overlayScale),
    `${Math.round(s.overlayScale * 100)}%`,
  );
  setRangeIfIdle(
    '#set-opacity',
    '#set-opacity-v',
    String(s.overlayOpacity),
    `${Math.round(s.overlayOpacity * 100)}%`,
  );
  setRangeIfIdle(
    '#set-font-scale',
    '#set-font-scale-v',
    String(s.overlayFontScale),
    `${Math.round(s.overlayFontScale * 100)}%`,
  );
  setIfIdle($('#set-hspath') as HTMLInputElement, s.hsPath);
  setIfIdle($('#set-obs-url') as HTMLInputElement, s.obsUrl);
  setIfIdle($('#set-obs-password') as HTMLInputElement, s.obsPassword);
  setIfIdle($('#set-twitch-channel') as HTMLInputElement, s.twitchChannel ?? '');
  setIfIdle($('#set-twitch-nick') as HTMLInputElement, s.twitchNick ?? '');
  setIfIdle($('#set-twitch-oauth') as HTMLInputElement, s.twitchOauth ?? '');
  setIfIdle($('#set-http-overlay-port') as HTMLInputElement, String(s.httpOverlayPort ?? 9666));
  const urlEl = $('#set-http-overlay-url');
  if (s.httpOverlayEnabled && !state.hs.httpOverlayReady) {
    urlEl.textContent = t('status.httpOverlay.failed');
    urlEl.className = 'v err';
  } else if (s.httpOverlayEnabled && httpOverlayUrl) {
    urlEl.textContent = maskedHttpOverlayUrl(httpOverlayUrl);
    urlEl.className = 'v ok';
  } else {
    // 未启用，或就绪但地址拉取中/失败：显示空占位
    urlEl.textContent = '—';
    urlEl.className = 'v';
  }
  ($('#btn-http-overlay-copy') as HTMLButtonElement).disabled = !httpOverlayUrl;
  ($('#btn-http-overlay-rotate') as HTMLButtonElement).disabled = !httpOverlayUrl;
}

/** 空输入/无数据时禁用对应按钮，避免无反馈点击 */
function syncActionButtons(): void {
  const importTa = $('#deck-import') as HTMLTextAreaElement;
  const oppTa = $('#opp-deck-import') as HTMLTextAreaElement;
  const libCode = $('#decklib-code') as HTMLTextAreaElement;
  ($('#btn-import') as HTMLButtonElement).disabled = !importTa.value.trim();
  ($('#btn-import-opp') as HTMLButtonElement).disabled = !oppTa.value.trim();
  ($('#btn-clear-manual') as HTMLButtonElement).disabled = !state?.deck;
  ($('#btn-decklib-save-current') as HTMLButtonElement).disabled = !state?.deck?.code;
  ($('#btn-decklib-add') as HTMLButtonElement).disabled = !libCode.value.trim();
  ($('#btn-export-csv') as HTMLButtonElement).disabled = matchesCache.length === 0;
  ($('#btn-share-image') as HTMLButtonElement).disabled = filteredMatches().length === 0;
}

/** 当前激活 tab（nav 按钮 data-tab） */
function activeTab(): string {
  return (document.querySelector('.nav-btn.active') as HTMLElement | null)?.dataset.tab ?? 'status';
}

/** 语言变化时才重刷静态 data-i18n 文案 */
let lastI18nLang = '';
function applyI18nIfChanged(): void {
  if (!state || state.lang === lastI18nLang) return;
  lastI18nLang = state.lang;
  applyI18n();
}

/** 只渲染当前激活 tab 的模块；模块内部再按内容指纹决定是否重建 DOM */
function renderActivePanels(): void {
  switch (activeTab()) {
    case 'status':
      renderStatus();
      break;
    case 'deck':
      renderDeck();
      break;
    case 'decklib':
      if (deckLibLoaded) renderDeckLib();
      break;
    case 'collection':
      void renderCollection();
      break;
    case 'matches':
      renderMatches();
      break;
    case 'arena':
      if (arenaLoaded) renderArena();
      break;
    case 'settings':
      renderSettings();
      break;
  }
}

function renderMainWindow(): void {
  if (!state) return;
  maybeRefetchHttpOverlayUrl();
  applyI18nIfChanged();
  renderActivePanels();
  syncActionButtons();
  void maybeRefetchMatches();
}

/** IPC 连续 state 合并到下一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建） */
const { render, scheduleRender } = makeRenderScheduler(renderMainWindow);

/**
 * 事件绑定按域拆分（P2-17）：导航 / 状态页 / 卡组&卡组库 / 战绩 / 设置 / 隐私。
 * 竞技场页无静态控件（run 内交互随 render 动态绑定），故无独立绑定域。
 */
function bindEvents(): void {
  bindNavEvents();
  bindStatusEvents();
  bindDeckEvents();
  bindBuilderEvents();
  bindMatchesEvents();
  bindSettingsEvents();
  bindPrivacyEvents();
  // 悬停大图：事件委托绑在稳定的 #content 上（滚动时收起）
  cardPopCtl.bindHoverContainer($('#content'));
}

/** 导航切页 */
function bindNavEvents(): void {
  document.querySelectorAll<HTMLButtonElement>('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      // 切 tab 先收起悬停大图：原 tab 隐藏后不会触发 mouseout，大图会残留在新 tab 上
      hideCardPop();
      document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
      document.querySelectorAll('.tab').forEach((s) => s.classList.remove('active'));
      btn.classList.add('active');
      $(`#tab-${btn.dataset.tab}`).classList.add('active');
      $('#content').scrollTop = 0;
      if (btn.dataset.tab === 'decklib' && !deckLibLoaded) void reloadDeckLib();
      if (btn.dataset.tab === 'collection') void renderCollection(true);
      if (btn.dataset.tab === 'arena') void maybeRefetchArena(true);
      // 隐藏期间跳过的更新，切回该 tab 时按指纹补渲染
      renderActivePanels();
    });
  });
}

/** 状态页操作按钮 */
function bindStatusEvents(): void {
  $('#btn-preview').addEventListener('click', () => {
    void api.setSetting({ overlayPreview: !state?.settings.overlayPreview });
  });
  $('#btn-refresh-cards').addEventListener('click', () => void api.refreshCards());
  $('#btn-open-logs').addEventListener('click', () => void api.openLogsDir());
}

/** 卡组页与卡组库：导入/清除/入库 + 输入联动按钮可用态 */
function bindDeckEvents(): void {
  $('#btn-import').addEventListener('click', async () => {
    const ta = $('#deck-import') as HTMLTextAreaElement;
    const btn = $('#btn-import') as HTMLButtonElement;
    if (!ta.value.trim()) return;
    btn.disabled = true;
    try {
      const res = await api.importDeck(ta.value);
      const msg = $('#import-msg');
      msg.textContent = res.ok ? t('deck.import.ok') : t('deck.import.err');
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) ta.value = '';
    } finally {
      syncActionButtons();
    }
  });
  $('#btn-clear-manual').addEventListener('click', () => void api.clearDeck());

  $('#btn-import-opp').addEventListener('click', async () => {
    const ta = $('#opp-deck-import') as HTMLTextAreaElement;
    const btn = $('#btn-import-opp') as HTMLButtonElement;
    if (!ta.value.trim()) return;
    btn.disabled = true;
    try {
      const res = await api.importOppDeck(ta.value);
      const msg = $('#opp-import-msg');
      msg.textContent = res.ok ? t('oppdeck.ok') : t('oppdeck.err');
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) ta.value = '';
    } finally {
      syncActionButtons();
    }
  });
  $('#btn-clear-opp').addEventListener('click', () => void api.clearOppDeck());

  $('#btn-decklib-add').addEventListener('click', async () => {
    const name = ($('#decklib-name') as HTMLInputElement).value.trim();
    const code = ($('#decklib-code') as HTMLTextAreaElement).value;
    const btn = $('#btn-decklib-add') as HTMLButtonElement;
    if (!code.trim()) return;
    btn.disabled = true;
    try {
      const res = await api.deckLibSave({ name, code });
      if (res.ok) {
        ($('#decklib-name') as HTMLInputElement).value = '';
        ($('#decklib-code') as HTMLTextAreaElement).value = '';
        setDeckLibMsg(true, t('decklib.saved'));
        await reloadDeckLib();
      } else {
        const errKey = res.error === 'badcode' ? 'decklib.err.badcode' : 'decklib.err';
        setDeckLibMsg(false, t(errKey));
      }
    } finally {
      syncActionButtons();
    }
  });

  $('#btn-decklib-save-current').addEventListener('click', async () => {
    const btn = $('#btn-decklib-save-current') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await api.deckLibSaveCurrent();
      if (res.ok) {
        setDeckLibMsg(true, t('decklib.saved'));
        await reloadDeckLib();
      } else {
        const errKey = res.error === 'nodeck' ? 'decklib.err.nodeck' : 'decklib.err';
        setDeckLibMsg(false, t(errKey));
      }
    } finally {
      syncActionButtons();
    }
  });

  // 输入内容联动按钮可用态
  for (const id of ['#deck-import', '#opp-deck-import', '#decklib-code']) {
    $(id).addEventListener('input', () => syncActionButtons());
  }
}

type BuilderCard = { cardId: string; name: string; cost: number; dbfId: number; count: number };
const builderCards: BuilderCard[] = [];
let collectionCache: Awaited<ReturnType<MainApi['getCollection']>> | null = null;
let collectionFp = '';

async function renderCollection(force = false): Promise<void> {
  const host = document.getElementById('collection-list');
  const meta = document.getElementById('collection-meta');
  if (!host || !meta) return;
  if (force || !collectionCache) {
    collectionCache = await api.getCollection();
  }
  const q = (document.getElementById('collection-search') as HTMLInputElement | null)?.value
    .trim()
    .toLowerCase();
  const klass =
    (document.getElementById('collection-class') as HTMLSelectElement | null)?.value ?? '';
  const rarity =
    (document.getElementById('collection-rarity') as HTMLSelectElement | null)?.value ?? '';
  const type =
    (document.getElementById('collection-type') as HTMLSelectElement | null)?.value ?? '';
  const fp = contentFp({
    lang: state?.lang,
    data: collectionCache,
    q: q ?? '',
    klass,
    rarity,
    type,
  });
  if (!force && fp === collectionFp) return;
  collectionFp = fp;
  const data = collectionCache;
  const classSel = document.getElementById('collection-class') as HTMLSelectElement | null;
  if (classSel) {
    const classes = [
      ...new Set(data.cards.map((c) => c.cardClass).filter((v): v is string => !!v)),
    ].sort();
    fillSelect(
      classSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...classes.map((v) => ({ value: v, label: tEnum('class', v) })),
      ],
      klass,
    );
  }
  const raritySel = document.getElementById('collection-rarity') as HTMLSelectElement | null;
  if (raritySel) {
    fillSelect(
      raritySel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'COMMON', label: t('analysis.rarity.common') },
        { value: 'RARE', label: t('analysis.rarity.rare') },
        { value: 'EPIC', label: t('analysis.rarity.epic') },
        { value: 'LEGENDARY', label: t('analysis.rarity.legendary') },
      ],
      rarity,
    );
  }
  const typeSel = document.getElementById('collection-type') as HTMLSelectElement | null;
  if (typeSel) {
    fillSelect(
      typeSel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'MINION', label: t('analysis.minion') },
        { value: 'SPELL', label: t('analysis.spell') },
        { value: 'WEAPON', label: t('analysis.weapon') },
        { value: 'LOCATION', label: t('analysis.location') },
      ],
      type,
    );
  }
  const rarityBucket = (raw?: string): string => {
    const u = (raw ?? '').toUpperCase();
    return u === 'FREE' ? 'COMMON' : u;
  };
  const cards = data.cards.filter((c) => {
    if (q && !c.name.toLowerCase().includes(q) && !c.cardId.toLowerCase().includes(q)) return false;
    if (klass && c.cardClass !== klass) return false;
    if (rarity && rarityBucket(c.rarity) !== rarity) return false;
    if (type && (c.type ?? '').toUpperCase() !== type) return false;
    return true;
  });
  meta.textContent = fmt('collection.meta', {
    decks: data.deckCount,
    matches: data.matchCount,
    n: cards.length,
  });
  host.innerHTML = '';
  for (const c of cards) {
    const row = document.createElement('div');
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    row.textContent = `${c.cost} ${c.name} · ${fmt('collection.counts', { decks: c.fromDecks, matches: c.fromMatches })}`;
    host.append(row);
  }
}

function builderTotal(): number {
  return builderCards.reduce((s, c) => s + c.count, 0);
}

function renderBuilderList(): void {
  const host = document.getElementById('builder-list');
  if (!host) return;
  host.innerHTML = '';
  for (const c of builderCards) {
    const row = document.createElement('div');
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    row.textContent = `${c.cost} ${c.name} ×${c.count}`;
    const minus = document.createElement('button');
    minus.type = 'button';
    minus.className = 'btn ghost';
    minus.textContent = '−';
    minus.addEventListener('click', () => {
      c.count -= 1;
      if (c.count <= 0) {
        const i = builderCards.indexOf(c);
        if (i >= 0) builderCards.splice(i, 1);
      }
      renderBuilderList();
    });
    row.append(minus);
    host.append(row);
  }
  const meta = document.getElementById('builder-meta');
  if (meta) {
    meta.innerHTML = '';
    const n = builderTotal();
    const count = document.createElement('div');
    count.className = 'hint';
    count.textContent = fmt('builder.count', { n, cap: 30 });
    meta.append(count);
    const curve = [0, 0, 0, 0, 0, 0, 0, 0];
    for (const c of builderCards) {
      const bucket = !Number.isFinite(c.cost) || c.cost < 0 ? 0 : Math.min(7, Math.floor(c.cost));
      curve[bucket] += c.count;
    }
    if (n > 0) meta.append(mkCurveChart(curve, 'analysis.curve'));
  }
}

const BUILDER_HERO_ID: Record<string, string> = {
  WARRIOR: 'HERO_01',
  SHAMAN: 'HERO_02',
  ROGUE: 'HERO_03',
  PALADIN: 'HERO_04',
  HUNTER: 'HERO_05',
  DRUID: 'HERO_06',
  WARLOCK: 'HERO_07',
  MAGE: 'HERO_08',
  PRIEST: 'HERO_09',
  DEMONHUNTER: 'HERO_10',
  DEATHKNIGHT: 'HERO_11',
};

function fillBuilderHeroSelect(): void {
  const sel = document.getElementById('builder-hero') as HTMLSelectElement | null;
  if (!sel) return;
  const keep = sel.value || state?.game.myClass || '';
  fillSelect(
    sel,
    Object.keys(BUILDER_HERO_ID).map((k) => ({ value: k, label: tEnum('class', k) })),
    keep,
  );
}

function builderMaxCopies(rarity: string | undefined): number {
  return (rarity ?? '').toUpperCase() === 'LEGENDARY' ? 1 : 2;
}

async function heroDbfForBuilder(): Promise<number | undefined> {
  const klass = (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value;
  if (klass && state?.game.myClass === klass && state.deck?.heroDbf) return state.deck.heroDbf;
  const id = klass ? BUILDER_HERO_ID[klass] : undefined;
  if (id) {
    const hits = await api.searchCards(id);
    const hit = hits.find((h) => h.cardId === id);
    if (hit?.dbfId) return hit.dbfId;
  }
  return state?.deck?.heroDbf;
}

async function runBuilderSearch(): Promise<void> {
  const results = document.getElementById('builder-results');
  if (!results) return;
  const query =
    (document.getElementById('builder-search') as HTMLInputElement | null)?.value.trim() ?? '';
  const cardClass =
    (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
  const rarity =
    (document.getElementById('builder-rarity') as HTMLSelectElement | null)?.value ?? '';
  const type = (document.getElementById('builder-type') as HTMLSelectElement | null)?.value ?? '';
  const cost = (document.getElementById('builder-cost') as HTMLSelectElement | null)?.value ?? '';
  results.innerHTML = '';
  if (query.length < 2 && !cardClass) return;
  const hits = await api.searchCards({ query, cardClass, rarity, type, cost });
  for (const c of hits) {
    if (!c.dbfId) continue;
    const row = document.createElement('button');
    row.type = 'button';
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    const klass = c.cardClass ? tEnum('class', c.cardClass) : '';
    row.textContent = [String(c.cost), c.name, klass].filter(Boolean).join(' ');
    row.addEventListener('click', () => {
      const cap = builderMaxCopies(c.rarity);
      const exist = builderCards.find((x) => x.dbfId === c.dbfId);
      if (exist) exist.count = Math.min(cap, exist.count + 1);
      else
        builderCards.push({
          cardId: c.cardId,
          name: c.name,
          cost: c.cost,
          dbfId: c.dbfId!,
          count: 1,
        });
      renderBuilderList();
    });
    results.append(row);
  }
}

function bindBuilderEvents(): void {
  fillBuilderHeroSelect();
  const search = document.getElementById('builder-search') as HTMLInputElement | null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      void runBuilderSearch();
    }, 200);
  };
  search?.addEventListener('input', schedule);
  for (const id of ['#builder-hero', '#builder-type', '#builder-rarity', '#builder-cost']) {
    document.querySelector(id)?.addEventListener('change', () => {
      void runBuilderSearch();
    });
  }
  const encode = async (): Promise<string | undefined> => {
    const msg = document.getElementById('builder-msg');
    const hero = await heroDbfForBuilder();
    if (!hero || !builderCards.length) {
      if (msg) msg.textContent = t('builder.needCards');
      return undefined;
    }
    const format =
      Number((document.getElementById('builder-format') as HTMLSelectElement | null)?.value) || 2;
    const res = await api.encodeDeck({
      format,
      heroes: [hero],
      cards: builderCards.map((c) => [c.dbfId, c.count]),
    });
    const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
    if (res.ok && res.code && ta) {
      ta.value = res.code;
      if (msg) msg.textContent = t('builder.encoded');
      return res.code;
    }
    if (msg) msg.textContent = t('builder.encodeFail');
    return undefined;
  };
  document.getElementById('btn-builder-encode')?.addEventListener('click', () => {
    void encode();
  });
  document.getElementById('btn-builder-save')?.addEventListener('click', async () => {
    const msg = document.getElementById('builder-msg');
    const code = await encode();
    if (!code) return;
    const klass =
      (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
    const name = tEnum('class', klass) || t('builder.title');
    const saved = await api.deckLibSave({ name, code, tags: [], notes: '' });
    if (msg) msg.textContent = saved.ok ? t('builder.saved') : t('builder.saveFail');
    if (saved.ok) renderDeckLib();
  });
  document.getElementById('btn-builder-copy')?.addEventListener('click', async () => {
    const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
    if (!ta?.value) return;
    try {
      await navigator.clipboard.writeText(ta.value);
    } catch {
      /* ignore */
    }
  });
  document.getElementById('collection-search')?.addEventListener('input', () => {
    collectionFp = '';
    void renderCollection();
  });
  document.getElementById('collection-class')?.addEventListener('change', () => {
    collectionFp = '';
    void renderCollection();
  });
  document.getElementById('collection-rarity')?.addEventListener('change', () => {
    collectionFp = '';
    void renderCollection();
  });
  document.getElementById('collection-type')?.addEventListener('change', () => {
    collectionFp = '';
    void renderCollection();
  });
}

function heroDbfFromCurrentDeck(): number | undefined {
  return state?.deck?.heroDbf;
}

/** 战绩页：筛选 / 导出 / 备份 / 分享图 / 加载更早 */
function bindMatchesEvents(): void {
  const bumpMatchFilters = () => {
    stopMatchReplayPlay();
    cancelMatchSummaryRetry();
    matchesSummaryRetryDelayMs = 1000;
    matchesSummarySeq++;
    matchesFetchSeq++;
    matchesKey = '';
    matchesLoaded = false;
    matchesCache = [];
    matchesTotal = 0;
    matchesSummaryKey = '';
    matchesDisplayLimit = 200;
    renderMatches();
    void maybeRefetchMatches(true);
    void refreshMatchSummary();
    syncActionButtons();
  };
  for (const id of [
    '#match-filter-mode',
    '#match-filter-class',
    '#match-filter-result',
    '#match-filter-format',
    '#match-filter-month',
    '#match-filter-oppclass',
    '#match-filter-coinplay',
    '#match-filter-duration',
  ]) {
    const el = document.querySelector(id);
    el?.addEventListener('change', bumpMatchFilters);
  }
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    const target = e.target;
    if (
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement
    ) {
      return;
    }
    const recordKey = matchReplayFocus || [...matchReplayStep.keys()].at(-1);
    if (!recordKey || !matchReplayStep.has(recordKey)) return;
    const cur = matchReplayStep.get(recordKey) ?? 0;
    matchReplayStep.set(recordKey, e.key === 'ArrowLeft' ? Math.max(0, cur - 1) : cur + 1);
    e.preventDefault();
    lastFp.matches = '';
    renderMatches();
  });
  const oppInput = $('#match-filter-opp') as HTMLInputElement | null;
  if (oppInput) {
    let timer: number | null = null;
    const fire = () => {
      timer = null;
      bumpMatchFilters();
    };
    oppInput.addEventListener('input', () => {
      if (timer != null) window.clearTimeout(timer);
      timer = window.setTimeout(fire, 280);
    });
    oppInput.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      if (timer != null) window.clearTimeout(timer);
      fire();
    });
  }
  const noteInput = $('#match-filter-note') as HTMLInputElement | null;
  if (noteInput) {
    let timer: number | null = null;
    const fire = () => {
      timer = null;
      bumpMatchFilters();
    };
    noteInput.addEventListener('input', () => {
      if (timer != null) window.clearTimeout(timer);
      timer = window.setTimeout(fire, 280);
    });
    noteInput.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      if (timer != null) window.clearTimeout(timer);
      fire();
    });
  }

  const setIoMsg = (ok: boolean, text: string) => {
    const msg = $('#matches-io-msg');
    msg.textContent = text;
    msg.className = ok ? 'hint ok' : 'hint';
  };

  $('#btn-export-csv').addEventListener('click', async () => {
    const btn = $('#btn-export-csv') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await api.exportMatchesCsv();
      if (res.ok && res.path) setIoMsg(true, fmt('matches.export.ok', { path: res.path }));
      else
        setIoMsg(false, t(res.error === 'cancel' ? 'matches.export.cancel' : 'matches.export.err'));
    } catch {
      setIoMsg(false, t('matches.export.err'));
    } finally {
      syncActionButtons();
    }
  });

  $('#btn-backup').addEventListener('click', async () => {
    const btn = $('#btn-backup') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await api.backupData();
      if (res.ok && res.copied.length)
        setIoMsg(true, fmt('matches.backup.ok', { files: res.copied.join(', ') }));
      else if (res.ok) setIoMsg(false, t('matches.backup.empty'));
      else
        setIoMsg(false, t(res.error === 'cancel' ? 'matches.backup.cancel' : 'matches.backup.err'));
    } catch {
      setIoMsg(false, t('matches.backup.err'));
    } finally {
      syncActionButtons();
    }
  });

  $('#btn-share-image').addEventListener('click', async () => {
    const btn = $('#btn-share-image') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const summary =
        matchesSummaryKey === matchFilterKey() ? (matchesSummary ?? undefined) : undefined;
      const dataURL = buildShareImageDataUrl(filteredMatches(), summary);
      const res = await api.saveShareImage(dataURL);
      if (res.ok && res.path) setIoMsg(true, fmt('matches.share.ok', { path: res.path }));
      else if (res.error === 'cancel') setIoMsg(false, t('matches.share.cancel'));
      else setIoMsg(false, t('matches.share.err'));
    } catch {
      setIoMsg(false, t('matches.share.err'));
    } finally {
      syncActionButtons();
    }
  });

  $('#btn-matches-more').addEventListener('click', async () => {
    const button = $('#btn-matches-more') as HTMLButtonElement;
    if (button.disabled) return;
    if (filteredMatches().length > matchesDisplayLimit) {
      matchesDisplayLimit += 200;
      matchesRev++;
      renderMatches();
      return;
    }
    if (matchesCache.length >= matchesTotal) return;
    const streamerMode = !!state?.settings.streamerMode;
    const seq = matchesFetchSeq;
    const filterKey = matchFilterKey();
    button.disabled = true;
    try {
      const page = await api.getMatchPage({
        offset: matchesCache.length,
        limit: 200,
        ...matchFilterQuery(),
      });
      if (
        seq !== matchesFetchSeq ||
        !!state?.settings.streamerMode !== streamerMode ||
        filterKey !== matchFilterKey()
      ) {
        return;
      }
      const seen = new Set(matchesCache.map(matchRecordKey));
      const older = page.records.filter((record) => !seen.has(matchRecordKey(record)));
      matchesCache = [...older, ...matchesCache];
      matchesTotal = page.total;
      matchesDisplayLimit += 200;
      matchesRev++;
      renderMatches();
    } finally {
      button.disabled = false;
    }
  });
}

/** 设置页：语言、data-setting 驱动的声明式绑定、HTTP 浏览器源与复位按钮 */
function bindSettingsEvents(): void {
  // 启动期断言：每个 data-setting 必须命中设置 schema 已知键（拼错即抛，防静默失效）
  if (state) assertDataSettingsKnown(state.settings);

  // 语言不是 AppSettings 补丁键，走专用 setLang IPC，不进 data-setting 循环
  ($('#set-lang') as HTMLSelectElement).addEventListener('change', (e) => {
    void api.setLang((e.target as HTMLSelectElement).value);
  });
  bindDataSettings();

  $('#btn-http-overlay-copy').addEventListener('click', async () => {
    if (!httpOverlayUrl) return;
    try {
      await navigator.clipboard.writeText(httpOverlayUrl);
    } catch {
      /* 剪贴板失败时不暴露 token 到 DOM */
    }
  });
  $('#btn-http-overlay-rotate').addEventListener('click', async () => {
    if (!httpOverlayUrl || !confirm(t('settings.httpOverlay.rotateConfirm'))) return;
    const button = $('#btn-http-overlay-rotate') as HTMLButtonElement;
    button.disabled = true;
    try {
      const result = await api.rotateHttpOverlayToken();
      if (result.ok) {
        httpOverlayUrl = result.url ?? null;
        httpOverlayUrlKey = '';
        scheduleRender();
      }
    } finally {
      button.disabled = !httpOverlayUrl;
    }
  });

  $('#btn-reset-overlay').addEventListener('click', () => {
    void api.setSetting({
      overlayPosDeck: { x: -1, y: -1 },
      overlayPosOpp: { x: -1, y: -1 },
      overlayPosBg: { x: -1, y: -1 },
      overlayPosArena: { x: -1, y: -1 },
      overlayPosHandMarks: { x: -1, y: -1 },
      overlayPosStreamerMask: { x: -1, y: -1 },
      overlayPosStreamerMaskBg: { x: -1, y: -1 },
      overlaySizeDeck: { w: 280, h: -1 },
      overlaySizeOpp: { w: 280, h: -1 },
    });
  });
}

/** data-setting 写回：键已过启动断言，值类型由主进程 settingsSchema 校验兜底 */
function writeSetting(key: string, value: unknown): void {
  void api.setSetting({ [key]: value } as Partial<AppSettings>);
}

/** 启动期断言：拼错的 data-setting 直接抛错，绝不静默失效（P2-17） */
function assertDataSettingsKnown(settings: AppSettings): void {
  const known = new Set(Object.keys(settings));
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (!known.has(key)) {
      throw new Error(
        `[settings] data-setting 键「${key}」不在设置 schema 中（元素 #${el.id || '?'}）`,
      );
    }
  });
}

/**
 * data-setting 驱动的设置绑定（P2-17）：控件类型决定绑定方式——
 * checkbox 直写布尔、range 本地预览+去抖提交、select 直写、
 * password 走密钥保存流程、number 解析失败回退 data-setting-default、
 * 其余文本 trim 后写入。streamerMode 例外：隐私 fail-close 路径见 bindPrivacyEvents。
 */
function bindDataSettings(): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (key === 'streamerMode') return;
    if (el instanceof HTMLSelectElement) {
      el.addEventListener('change', () => writeSetting(key, el.value));
      return;
    }
    if (!(el instanceof HTMLInputElement)) return;
    switch (el.type) {
      case 'checkbox':
        el.addEventListener('change', () => writeSetting(key, el.checked));
        return;
      case 'range':
        bindRangeInput(el, key);
        return;
      case 'password':
        bindSecretInput(el, key);
        return;
      case 'number':
        el.addEventListener('change', () => {
          const n = parseInt(el.value, 10);
          writeSetting(
            key,
            Number.isFinite(n) ? n : parseInt(el.dataset.settingDefault ?? '0', 10),
          );
        });
        return;
      default:
        el.addEventListener('change', () => writeSetting(key, el.value.trim()));
    }
  });
}

/** 滑条：input 只做本地预览（相邻 <em> 百分比标签），change/去抖后才持久化，不再每帧打 IPC */
function bindRangeInput(el: HTMLInputElement, key: string): void {
  const label = el.nextElementSibling as HTMLElement | null;
  let timer: number | null = null;
  const commit = () => {
    timer = null;
    writeSetting(key, parseFloat(el.value));
  };
  el.addEventListener('input', () => {
    if (label) label.textContent = `${Math.round(parseFloat(el.value) * 100)}%`;
    if (timer != null) window.clearTimeout(timer);
    timer = window.setTimeout(commit, 200);
  });
  el.addEventListener('change', () => {
    if (timer != null) window.clearTimeout(timer);
    commit();
  });
}

/** 密钥输入（OBS 密码 / Twitch OAuth）：成功后回显掩码，失败保留原值并提示 */
function bindSecretInput(input: HTMLInputElement, key: string): void {
  input.addEventListener('change', async () => {
    input.setCustomValidity('');
    try {
      const res = await api.setSetting({ [key]: input.value } as Partial<AppSettings>);
      if (!res.ok) throw new Error(res.error ?? 'write');
      input.value = '••••••';
    } catch {
      input.setCustomValidity(
        tOr(
          'settings.secretSaveFailed',
          'Failed to save the secret; previous value unchanged, please retry',
        ),
      );
      input.reportValidity();
    }
  });
}

/** 隐私域：主播模式开关。开启必须本地 fail-close——先清 DOM/缓存，再等主进程持久化与脱敏快照 */
function bindPrivacyEvents(): void {
  const input = $('#set-streamer-mode') as HTMLInputElement;
  input.addEventListener('change', () => {
    const checked = input.checked;
    if (!checked || !state) {
      writeSetting('streamerMode', checked);
      return;
    }
    const before = state;
    const opponent = t('mask.opponent');
    let bgIndex = 0;
    state = {
      ...state,
      settings: { ...state.settings, streamerMode: true },
      opp: state.opp.name ? { ...state.opp, name: opponent } : state.opp,
      bg: state.bg
        ? {
            ...state.bg,
            heroes: state.bg.heroes.map((hero) => {
              if (!/#\d+/.test(hero.name)) return hero;
              bgIndex++;
              return {
                ...hero,
                name: t('mask.opponentN').split('{n}').join(String(bgIndex)),
              };
            }),
          }
        : null,
    };
    matchesFetchSeq++;
    matchesKey = '';
    matchesCache = [];
    matchesCacheStreamerMode = true;
    matchesRev++;
    renderMatches();
    scheduleRender();
    const rollback = () => {
      input.checked = false;
      if (!state) return;
      state = {
        ...state,
        settings: { ...state.settings, streamerMode: false },
        opp: before.opp.name ? { ...state.opp, name: before.opp.name } : state.opp,
        bg: state.bg
          ? {
              ...state.bg,
              heroes: state.bg.heroes.map((hero) => {
                const original = before.bg?.heroes.find(
                  (candidate) =>
                    candidate.heroCardId === hero.heroCardId && candidate.isMine === hero.isMine,
                );
                return { ...hero, name: original?.name ?? hero.name };
              }),
            }
          : null,
      };
      matchesCacheStreamerMode = null;
      matchesKey = '';
      scheduleRender();
      void maybeRefetchMatches(true);
    };
    void api
      .setSetting({ streamerMode: true })
      .then((result) => {
        if (!result.ok) rollback();
      })
      .catch(rollback);
  });
}

let pendingClipboardCode = '';

function hideClipboardBanner(): void {
  pendingClipboardCode = '';
  $('#clipboard-banner').classList.add('hidden');
}

function showClipboardBanner(code: string): void {
  pendingClipboardCode = code;
  const preview = code.length > 12 ? `${code.slice(0, 12)}…` : code;
  $('#clipboard-banner-text').textContent = fmt('clipboard.banner', { code: preview });
  $('#clipboard-banner').classList.remove('hidden');
}

async function main(): Promise<void> {
  state = await api.getState();
  bindEvents();
  render();
  syncActionButtons();
  api.onState((s) => {
    if (state && s.seq <= state.seq) return;
    const arenaChanged = !!state && s.arenaRevision !== state.arenaRevision;
    const matchesChanged = !!state && s.matchesRevision !== state.matchesRevision;
    state = s;
    if (arenaChanged) scheduleArenaRefetch();
    if (matchesChanged) void maybeRefetchMatches(true);
    scheduleRender();
  });
  api.onClipboardDeck((code) => {
    showClipboardBanner(code);
  });
  $('#clipboard-import').addEventListener('click', async () => {
    if (!pendingClipboardCode) return;
    const code = pendingClipboardCode;
    const btn = $('#clipboard-import') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await api.importDeck(code);
      const msg = $('#import-msg');
      msg.textContent = res.ok ? t('deck.import.ok') : t('deck.import.err');
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) {
        hideClipboardBanner();
      } else {
        // 导入失败：保留 banner 并就地给出失败提示，避免无反馈
        $('#clipboard-banner-text').textContent = t('deck.import.err');
      }
    } finally {
      btn.disabled = false;
    }
  });
  $('#clipboard-dismiss').addEventListener('click', () => hideClipboardBanner());
  api.rendererReady();
}

void main();
