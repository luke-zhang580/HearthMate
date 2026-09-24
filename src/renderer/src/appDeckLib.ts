/**
 * 主窗卡组库。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt, fmtPlural } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import {
  pageStickyOffsetPx,
  preserveFocus,
  restoreScrollTop,
  onAsync,
  svgIcon,
} from './shared/dom.js';
import { tEnum, wrTone } from './shared/format.js';
import { setTip, setTipKv } from './ui/tip.js';
import { toast, setButtonLoading } from './ui/toast.js';
import { confirmModal } from './ui/modal.js';
import { setBounded } from '../../shared/cache.js';
import { curveBarHeightPct, curveBarLabel } from '../../shared/overlay.js';
import {
  newDeckLibReloadCtl,
  runDeckLibReload,
  type DeckLibReloadOpts,
} from '../../shared/deckLibReload.js';
import { renderBarSummary } from './appMatches.js';
import { initMetaDecks } from './appMetaDecks.js';

interface AppDeckLibHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
  syncActionButtons(): void;
}

let ui: AppDeckLibHost;
let lastDeckLibFp = '';

export function initAppDeckLib(h: AppDeckLibHost): void {
  ui = h;
  bindDeckLibNav();
  // 环境卡组（WP-4E / PR-09）：导入成功后强制重载列表（变更后必须 force，X-06）
  initMetaDecks({
    api: h.api,
    onImported: () => {
      void reloadDeckLib({ force: true });
    },
  });
}

function markDeckLibNav(anchor: string): void {
  document.querySelectorAll<HTMLElement>('#decklib-nav [data-anchor]').forEach((item) => {
    const active = item.dataset.anchor === anchor;
    item.classList.toggle('active', active);
    if (active) item.setAttribute('aria-current', 'true');
    else item.removeAttribute('aria-current');
  });
}

/** 卡组库页内锚点：点击滚动，滚动时同步当前区。 */
function bindDeckLibNav(): void {
  const nav = document.getElementById('decklib-nav');
  if (!nav || nav.dataset.bound) return;
  nav.dataset.bound = '1';
  const items = [...nav.querySelectorAll<HTMLButtonElement>('[data-anchor]')];
  for (const item of items) {
    item.addEventListener('click', () => {
      const anchor = item.dataset.anchor ?? '';
      const target = anchor ? document.getElementById(anchor) : null;
      if (!target) return;
      // IR-E2-10：与设置页共用同一份口径，不再硬编码 72——≤640 宽度页头不再 sticky 时
      // 应让位 16px 而不是 72px（否则目标停在视口下方 72px，露出上一段的尾巴）
      target.style.scrollMarginTop = `${pageStickyOffsetPx('tab-decklib')}px`;
      target.scrollIntoView({ behavior: 'smooth', block: 'start' });
      markDeckLibNav(anchor);
    });
  }
  const targets = items
    .map((item) => document.getElementById(item.dataset.anchor ?? ''))
    .filter((el): el is HTMLElement => !!el);
  if (!targets.length) return;
  markDeckLibNav(targets[0]!.id);
  if (typeof IntersectionObserver !== 'function') return;
  const io = new IntersectionObserver(
    (entries) => {
      const current = entries
        .filter((entry) => entry.isIntersecting)
        .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top)[0];
      const id = (current?.target as HTMLElement | undefined)?.id;
      if (id) markDeckLibNav(id);
    },
    // IR-E2-10：观察线口径与上面的锚点滚动同源，别再各自硬编码 72
    { rootMargin: `-${pageStickyOffsetPx('tab-decklib')}px 0px -55% 0px`, threshold: 0 },
  );
  targets.forEach((target) => io.observe(target));
}

/* ---------- 卡组 / 组卡 / 竞技场四个模块共用的小构件（§3 / §8） ----------
 * 这一小组只服务 appDeck / appDeckLib / appBuilder / appArena；
 * 跨页共享的 toast / modal / tip 在 src/renderer/src/ui/，此处不重复造。
 * 所有构件都只 createElement，不读 DOM，缺节点的降级由调用方负责（铁律 5）。 */

/** 图标节点；单源：shared/dom.svgIcon */
export const mkIcon: (name: string, cls?: string) => SVGSVGElement = svgIcon;

/** `.chip` 20px 小片（§8）；extra 传六态类（ok / warn / err / info / sample / unknown）或 `active` */
export function mkChip(text: string, extra = ''): HTMLElement {
  const el = document.createElement('span');
  el.className = extra ? `chip ${extra}` : 'chip';
  el.textContent = text;
  return el;
}

/** `.badge` 18px 胶囊（§8）；tone 走六态类 */
export function mkBadge(text: string, tone = ''): HTMLElement {
  const el = document.createElement('span');
  el.className = tone ? `badge ${tone}` : 'badge';
  el.textContent = text;
  return el;
}

/**
 * 职业 tile（§3.1 出现位置③）：底 `--klass-soft` + 1px `--klass-line`，
 * 职业色靠 `[data-klass]` 取；**没有职业图标资源时就是纯色块，不放首字**（美学评审）。
 */
export function mkKlassTile(klass: string | undefined, size: '' | 'md' | 'sm' = ''): HTMLElement {
  const el = document.createElement('span');
  el.className = size ? `klass-tile ${size}` : 'klass-tile';
  el.dataset.klass = (klass || 'NEUTRAL').toUpperCase();
  return el;
}

/** 胜率形状（§3.6 / §3.8）：与 wrTone 同阈值，形状是主通道、颜色是副通道 */
export function wrShapeClass(rate: number): 'good' | 'neutral' | 'bad' {
  const tone = wrTone(rate);
  return tone === 'wr-high' ? 'good' : tone === 'wr-low' ? 'bad' : 'neutral';
}

/** `.metric.mini`（§8）：标签 11 上、值 20/600 tabular、可选副行 */
export function mkMetric(label: string, value: string | HTMLElement, sub?: string): HTMLElement {
  const box = document.createElement('div');
  box.className = 'metric mini';
  const lab = document.createElement('div');
  lab.className = 'label';
  lab.textContent = label;
  const val = document.createElement('div');
  val.className = 'value';
  if (typeof value === 'string') {
    if (value) val.textContent = value;
    else {
      val.classList.add('empty');
      val.textContent = '—';
    }
  } else val.append(value);
  box.append(lab, val);
  if (sub) {
    const s = document.createElement('div');
    s.className = 'sub';
    s.textContent = sub;
    box.append(s);
  }
  return box;
}

/**
 * 导入卡组码失败的文案按宿主原因码分（IR-E-15）：引擎还没装上时宿主回 `unavailable`，
 * 此前也显示「无法识别卡组码」，让用户去检查一个本来正确的卡组码。
 */
export function deckImportErrText(error?: string | null): string {
  return error === 'unavailable' ? t('deck.import.unavailable') : t('deck.import.err');
}

/** `.note` 单行提示（§4.1 六态）：16px 状态图标 + 12px 文字，可挂一个动作按钮 */
export function mkNote(
  tone: 'ok' | 'warn' | 'err' | 'info' | 'sample' | 'unknown',
  text: string,
  act?: { label: string; onClick: () => void },
): HTMLElement {
  const p = document.createElement('p');
  p.className = `note ${tone}`;
  const ICONS = {
    ok: 'i-ok-f',
    warn: 'i-warn-f',
    err: 'i-err-f',
    info: 'i-info-f',
    sample: 'i-sample-f',
    unknown: 'i-unknown',
  } as const;
  p.append(mkIcon(ICONS[tone]));
  const span = document.createElement('span');
  span.textContent = text;
  p.append(span);
  if (act) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn ghost';
    const lab = document.createElement('span');
    lab.textContent = act.label;
    btn.append(lab);
    btn.addEventListener('click', act.onClick);
    p.append(btn);
  }
  return p;
}

/** 图标按钮（28px ghost）：文案只进 `data-tip` / `aria-label`，不占行宽 */
function mkIconButton(iconName: string, tip: string, extra = ''): HTMLButtonElement {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = `btn ghost icon${extra ? ` ${extra}` : ''}`;
  btn.append(mkIcon(iconName));
  btn.setAttribute('aria-label', tip);
  setTip(btn, tip);
  return btn;
}

type DeckLibLoadState = 'idle' | 'loading' | 'ready' | 'error';

export function isDeckLibLoaded(): boolean {
  return deckLibState === 'ready' || (deckLibState === 'error' && deckLibCache.length > 0);
}

export function deckLibLoadState(): DeckLibLoadState {
  return deckLibState;
}

/**
 * 分析缓存键 = 卡库代次 + 卡组码（D1-16）。分析在宿主侧按当前卡库算：卡库还在下载 / 冷缓存时
 * 算出的是「空库分析」（尘 0、类型 / 稀有度全 0、无符文），此前按卡组码永久命中、卡库就绪后
 * 也不失效，直到重启。代次含状态 / 语言 / 张数 / build：卡库任何一次换代都会让旧结果自然落空。
 */
function analysisKey(code: string): string {
  const db = liveState()?.cardsDb;
  const gen = db ? `${db.status}:${db.locale}:${db.count}:${db.build ?? ''}` : '-';
  return `${gen}|${code}`;
}

export function hasDeckAnalysis(code: string): boolean {
  return deckAnalysisCache.has(analysisKey(code));
}

export function peekDeckAnalysis(code: string): DeckAnalysis | null | undefined {
  return deckAnalysisCache.get(analysisKey(code));
}

export function rememberDeckAnalysis(code: string, value: DeckAnalysis | null): void {
  setBounded(deckAnalysisCache, analysisKey(code), value, DECK_ANALYSIS_CACHE_MAX);
}

let deckLibCache: SavedDeck[] = [];
let deckLibState: DeckLibLoadState = 'idle';
/** 重载请求的序号 / 在途位（判定逻辑在 shared/deckLibReload，X-06） */
const deckLibReloadCtl = newDeckLibReloadCtl();
type DeckStatsVM = {
  scope: 'active';
  activeLimit: number;
  listKey: string;
  w: number;
  l: number;
  tied: number;
  total: number;
  rate: number;
  byOpp: Record<string, { w: number; l: number; tied: number; total: number }>;
  /** 有多少局是靠卡组名聚进来的（牌表指纹对不上）；0 表示纯精确匹配 */
  byNameCount: number;
};
/**
 * 统计缓存的键：`卡组码\u0000卡组名`。
 * 统计口径是「同名 ∪ 同牌表」，名字不同即另一套统计，光用卡组码当键会串味（U8）。
 */
function deckStatsKey(code: string, name: string): string {
  return `${code}\u0000${name}`;
}
const deckStatsByCode = new Map<string, DeckStatsVM>();
/**
 * 每条统计取到时的 matchesRevision（IR2-H-02）：版本号变了不再清空缓存——旧值接着显示、后台按需重取，
 * 卡组库不再每局都整表退回骨架条；回包数字真变了才触发重建。
 */
const deckStatsRevOf = new Map<string, number>();
let deckStatsStoreRev = -1;
const deckStatsInflight = new Map<string, Promise<void>>();
/** 卡组码 → 失败时的 matchesRevision；同一修订内不再自动重发 */
const deckStatsFailed = new Map<string, number>();
/**
 * 卡组统计缓存版本（X-03）：deckStatsByCode / deckStatsFailed 每次写入或清空都自增，
 * 进 appDeck.renderDeck 的结构指纹——统计回包到达后卡组页必然重建对阵分布，
 * 不再依赖恰好有别的异步回包晚于它触发重绘。
 */
let deckStatsRev = 0;

export function getDeckStatsRev(): number {
  return deckStatsRev;
}

function touchDeckStats(): void {
  deckStatsRev++;
}

function deckStoreRev(): number {
  return liveState()?.matchesRevision ?? 0;
}

function rememberDeckStatsFailure(key: string, rev: number): void {
  deckStatsFailed.set(key, rev);
  touchDeckStats();
}

/**
 * 取一套卡组的战绩统计（缺失或过期时按需发一次 IPC）。
 * @param name 卡组库里那套牌的名字：主进程据此按「同名 ∪ 同牌表」聚合，
 *   换一张牌统计不再归零（U8）。名字为空时退回纯牌表匹配。
 *
 * IR2-H-02：matchesRevision 变了只作废失败记忆，已有的数字留作旧值照常返回（在途期间不回骨架态）；
 * 回包与旧值相同就不触发重建——一局落库后每套卡组各回一包，旧实现每个回包都清指纹、整表重建。
 */
function ensureDeckStats(code: string, name = ''): DeckStatsVM | undefined {
  if (!code) return undefined;
  const rev = deckStoreRev();
  if (deckStatsStoreRev !== rev) {
    deckStatsFailed.clear();
    deckStatsStoreRev = rev;
    touchDeckStats();
  }
  const key = deckStatsKey(code, name);
  const hit = deckStatsByCode.get(key);
  if (hit && deckStatsRevOf.get(key) === rev) return hit;
  if (deckStatsFailed.has(key)) return hit;
  if (!deckStatsInflight.has(key)) {
    let changed = false;
    const req = ui.api
      .getDeckStats(code, name)
      .then((res) => {
        if (res.ok && 'stats' in res && res.stats) {
          const prev = deckStatsByCode.get(key);
          deckStatsByCode.set(key, res.stats);
          deckStatsRevOf.set(key, rev);
          deckStatsFailed.delete(key);
          if (!prev || JSON.stringify(prev) !== JSON.stringify(res.stats)) {
            touchDeckStats();
            changed = true;
          }
        } else {
          rememberDeckStatsFailure(key, rev);
          changed = true;
        }
      })
      .catch(() => {
        rememberDeckStatsFailure(key, rev);
        changed = true;
      })
      .finally(() => {
        deckStatsInflight.delete(key);
        if (!changed) return;
        lastDeckLibFp = '';
        ui.scheduleRender();
      });
    deckStatsInflight.set(key, req);
  }
  return hit;
}

/**
 * 卡组库每套卡组的统计按需补取（IR2-H-02）：版本号变了由这里发起重取，而不是靠整表重建时逐行
 * 顺带触发——列表只在回包数字真变了时重建一次。
 */
function refreshDeckLibStats(): void {
  for (const d of deckLibCache) ensureDeckStats(d.code, d.name);
}
let editingDeckId: string | null = null;
/** 卡组库中已展开分析面板的卡组 id */
const expandedAnalyzeIds = new Set<string>();
/** 卡库代次 + 卡组码 → 分析结果缓存（避免 render 重复 IPC）；有界，按插入顺序淘汰（R-10）。键见 analysisKey */
const deckAnalysisCache = new Map<string, DeckAnalysis | null>();
const DECK_ANALYSIS_CACHE_MAX = 128;

/** 卡组库编辑草稿：重建时回填未保存的 name/tags/notes，避免被旧值覆盖 */
let deckEditDraft: { id: string; name: string; tags: string; notes: string } | null = null;

function deckLibEditFocused(): boolean {
  const ae = document.activeElement;
  return (
    (ae instanceof HTMLInputElement || ae instanceof HTMLTextAreaElement) &&
    !!ae.closest('.decklib-edit-form')
  );
}

/* ---------- 卡组库 ---------- */
/** 卡组库战绩行：有汇总用 bucket，否则现场 wlOf（胜率与 matchRecord.matchRateFromWl 同口径） */
export function renderDeckMatchup(deck: DeckVM): void {
  const host = document.getElementById('deck-matchup');
  // 卡片标题右侧的样本数槽（新壳有；旧 HTML / 独立面板窗没有就整块跳过，铁律 5）
  const sampleSlot = document.getElementById('deck-matchup-sample');
  if (sampleSlot) sampleSlot.textContent = '';
  if (!host) return;
  host.innerHTML = '';
  // 空态（规范 §8 / D2-20）：没有卡组、或本套还没有对局时写一句 .note，而不是只剩一个卡片标题
  const empty = (): void => {
    host.append(mkNote('info', t('deck.matchupEmpty')));
  };
  if (!deck.code) {
    empty();
    return;
  }
  // 带上卡组名：统计口径是「同名 ∪ 同牌表」，换一张牌不至于把历史清零（U8）
  const stats = ensureDeckStats(deck.code, deck.name);
  // 在途（stats 未到）不抢先说「没有数据」；统计失败的出口在卡组库行上，这里留空
  if (!stats || deckStatsFailed.has(deckStatsKey(deck.code, deck.name))) return;
  if (!Object.keys(stats.byOpp).length) {
    empty();
    return;
  }
  /** 条目标签 → 职业枚举，回填 `.bar-label` 的 data-klass */
  const klassOfLabel = new Map<string, string>();
  for (const klass of Object.keys(stats.byOpp)) {
    klassOfLabel.set(klass === '_' ? t('misc.unknown') : tEnum('class', klass), klass);
  }
  // 主进程给的就是 { w, l, tied, total } 桶：直接画，不再摊成 total 条假记录让 wlOf 数回来
  renderBarSummary(host, stats.byOpp, (key) =>
    key === '_' ? t('misc.unknown') : tEnum('class', key),
  );
  // `.bar-label` 前置 16px 职业 tile（§5.3 / §3.1）：按标签文本回查职业，查不到按中立
  for (const lab of host.querySelectorAll<HTMLElement>('.bar-row .bar-label')) {
    const text = lab.textContent ?? '';
    const klass = klassOfLabel.get(text);
    if (!klass || klass === '_') continue;
    lab.dataset.klass = klass.toUpperCase();
    lab.prepend(mkKlassTile(klass, 'sm'));
  }
  if (sampleSlot) {
    // 跨牌表聚合时把口径说清楚，否则样本数比「这一版牌表」多出来的部分没有出处
    sampleSlot.textContent = stats.byNameCount
      ? fmtPlural('deck.matchupSampleByName', stats.total, { k: stats.byNameCount })
      : fmtPlural('deck.matchupSample', stats.total);
  } else {
    // 旧壳没有 h2 槽位：保留原来的行内标题，别让这块失去标题
    const title = document.createElement('div');
    title.className = 'deck-analysis-label';
    title.textContent = t('deck.matchup');
    host.insertBefore(title, host.firstChild);
  }
  host.append(mkNote('info', fmt('stats.activeScope', { n: stats.activeLimit })));
}

/** 战绩统计重试：清掉该统计键的失败记忆，下一次渲染重新发 IPC（§5.4 战绩三态之一） */
function retryDeckStats(key: string): void {
  deckStatsFailed.delete(key);
  touchDeckStats();
  lastDeckLibFp = '';
  renderDeckLib();
}

/**
 * 卡组库战绩三态（§5.4）：加载中 `.skel` / 失败 `i-warn-f` +「统计失败」+ 重试 / 有数 W-L 胶囊 + 胜率。
 * 文案口径仍单源 deckRecordText（同一套 decklib.* 键），这里只负责形态。
 */
function fillDeckRecord(host: HTMLElement, code: string, name: string): void {
  host.replaceChildren();
  const key = deckStatsKey(code, name);
  const text = deckRecordText(code, name);
  setTip(host, text);
  if (deckStatsFailed.has(key)) {
    host.append(mkIcon('i-warn-f', 'ic sm'));
    const span = document.createElement('span');
    span.textContent = t('state.statsFailed');
    host.append(span);
    const retry = mkIconButton('i-refresh', t('act.retry'), 'sm');
    retry.addEventListener('click', (e) => {
      e.stopPropagation();
      retryDeckStats(key);
    });
    host.append(retry);
    return;
  }
  const stats = ensureDeckStats(code, name);
  if (!stats) {
    const skel = document.createElement('span');
    skel.className = 'skel';
    host.append(skel);
    return;
  }
  if (!stats.total) {
    const span = document.createElement('span');
    span.textContent = t('decklib.noRecord');
    host.append(span);
    return;
  }
  setTipKv(
    host,
    [
      [t('matches.filter.won'), String(stats.w)],
      [t('matches.filter.lost'), String(stats.l)],
      [t('matches.metric.winrate'), `${stats.rate}%`],
    ],
    text,
  );
  const pill = document.createElement('span');
  pill.className = 'pill';
  pill.textContent = fmt('arena.record', { w: stats.w, l: stats.l });
  const rate = document.createElement('span');
  rate.className = `shape ${wrShapeClass(stats.rate)} ${wrTone(stats.rate)}`;
  rate.textContent = fmt('cloud.wr', { n: stats.rate });
  host.append(pill, rate);
  // 样本不足（§3.6 <200）：○ +「样本 n」，数值不变灰
  if (stats.total < 200) {
    const mark = document.createElement('span');
    mark.className = 'shape pre sample';
    mark.textContent = fmt('state.sampleN', { n: stats.total });
    host.append(mark);
  }
}

function deckRecordText(code: string, name = ''): string {
  const stats = ensureDeckStats(code, name);
  if (deckStatsFailed.has(deckStatsKey(code, name))) return t('decklib.recordFailed');
  if (!stats) return t('decklib.recordLoading');
  if (!stats.total) return t('decklib.noRecord');
  return fmt('decklib.record', { w: stats.w, l: stats.l, rate: stats.rate });
}

export function setDeckLibMsg(ok: boolean, text: string): void {
  const msg = document.getElementById('decklib-msg');
  if (!msg) return;
  // §4.1：成功与失败永远不能长得一样——图标 + 色 + 文案三件套
  msg.className = 'form-msg ' + (ok ? 'ok' : 'err');
  msg.replaceChildren(mkIcon(ok ? 'i-ok-f' : 'i-err-f'));
  const span = document.createElement('span');
  span.textContent = text;
  msg.append(span);
}

/** 迷你法力曲线柱图 */
export function mkCurveChart(curve: number[], titleKey = 'analysis.curve'): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'deck-analysis-curve';
  const title = document.createElement('div');
  title.className = 'deck-analysis-label';
  title.textContent = t(titleKey);
  const bars = document.createElement('div');
  bars.className = 'deck-analysis-bars';
  const max = Math.max(1, ...curve);
  for (let i = 0; i < 8; i++) {
    const n = curve[i]!;
    const col = document.createElement('div');
    col.className = 'deck-analysis-bar-col';
    // 柱顶数字（§5.4）：0 不写，避免 8 列全是 0 的噪声
    const num = document.createElement('span');
    num.className = 'deck-analysis-bar-lab';
    num.textContent = n > 0 ? String(n) : '';
    const track = document.createElement('div');
    track.className = 'deck-analysis-bar-track';
    const bar = document.createElement('div');
    bar.className = 'deck-analysis-bar';
    bar.style.height = `${curveBarHeightPct(n, max)}%`;
    track.append(bar);
    const lab = document.createElement('span');
    lab.className = 'deck-analysis-bar-lab';
    lab.textContent = curveBarLabel(i);
    col.append(num, track, lab);
    setTip(col, `${curveBarLabel(i)}: ${n}`);
    bars.append(col);
  }
  wrap.append(title, bars);
  return wrap;
}

/** DK 符文 chip 组（§3.7）：14px `.rune-chip`，符文色不随 accent 变；没有符文需求返回 null */
export function mkRuneChips(runes: DeckAnalysis['runes']): HTMLElement | null {
  if (runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0) return null;
  const row = document.createElement('span');
  row.className = 'deck-analysis-runes';
  const items: [string, string, number][] = [
    ['blood', t('rune.blood'), runes.blood],
    ['frost', t('rune.frost'), runes.frost],
    ['unholy', t('rune.unholy'), runes.unholy],
  ];
  for (const [cls, label, n] of items) {
    // 三系各占一枚 chip，重数写在 chip 里（合法卡组三系总和 ≤3）
    for (let i = 0; i < n; i++) {
      const chip = document.createElement('span');
      chip.className = `rune-chip ${cls}`;
      chip.textContent = label;
      row.append(chip);
    }
  }
  setTip(
    row,
    items
      .filter(([, , n]) => n > 0)
      .map(([, label, n]) => `${label} ${n}`)
      .join(' · '),
  );
  return row;
}

/** 类型分布一行文字（进指标卡副行） */
function typeBreakdown(types: DeckAnalysis['types']): string {
  return (
    [
      [t('analysis.minion'), types.minion],
      [t('analysis.spell'), types.spell],
      [t('analysis.weapon'), types.weapon],
      [t('analysis.location'), types.location],
    ] as [string, number][]
  )
    .filter(([, n]) => n > 0)
    .map(([label, n]) => `${label} ${n}`)
    .join(' · ');
}

/** 卡组分析展开区内容（§5.4：四块 `.metric.mini` + 法力曲线） */
function renderAnalysisPanel(a: DeckAnalysis | null | undefined): HTMLElement {
  const panel = document.createElement('div');
  panel.className = 'deck-analysis';
  if (!a) {
    panel.append(mkNote('err', t('analysis.fail')));
    return panel;
  }
  const metrics = document.createElement('div');
  metrics.className = 'metric-row';
  metrics.append(mkMetric(t('analysis.dust'), String(a.dust)));
  metrics.append(
    mkMetric(t('analysis.types'), `${a.types.minion}/${a.types.spell}`, typeBreakdown(a.types)),
  );
  if (a.rarity) {
    metrics.append(
      mkMetric(
        t('analysis.rarity.legendary'),
        String(a.rarity.legendary),
        [
          `${t('analysis.rarity.common')} ${a.rarity.common}`,
          `${t('analysis.rarity.rare')} ${a.rarity.rare}`,
          `${t('analysis.rarity.epic')} ${a.rarity.epic}`,
        ].join(' · '),
      ),
    );
  }
  const runes = mkRuneChips(a.runes);
  metrics.append(mkMetric(t('deck.runes'), runes ?? ''));
  panel.append(metrics, mkCurveChart(a.curve));
  // 卡库查不到的牌不进曲线 / 类型 / 尘（补丁日卡库落后时常见）：数字偏少要说清楚（IR-G1c-11）
  if (a.unknownCards)
    panel.append(mkNote('warn', fmtPlural('analysis.unknownCards', a.unknownCards)));
  return panel;
}

export function renderDeckLib(): void {
  if (!liveState()) return;
  refreshDeckLibStats();
  const fp = contentFp({
    lang: liveState()!.lang,
    decks: deckLibCache,
    editingDeckId,
    draft: deckEditDraft,
    analyzeIds: [...expandedAnalyzeIds],
    analysis: [...expandedAnalyzeIds].map((id) => {
      const d = deckLibCache.find((x) => x.id === id);
      return d ? (peekDeckAnalysis(d.code) ?? null) : null;
    }),
    // 不含 matchesRevision（IR2-H-02）：版本号变化本身不重建，统计回包数字变了才变指纹
    loadState: deckLibState,
    stats: [...deckStatsByCode.entries()],
  });
  if (fp === lastDeckLibFp) return;
  // 编辑中（焦点在表单输入框）跳过重建保住焦点；fp 不落盘，编辑结束后的下一次渲染补上
  if (editingDeckId && deckLibEditFocused()) return;
  lastDeckLibFp = fp;
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const contentScroll = ui.$('#content').scrollTop;
  const retry = document.getElementById('btn-decklib-retry');
  if (retry) retry.classList.toggle('hidden', deckLibState !== 'error');
  const list = document.getElementById('decklib-list');
  const empty = document.getElementById('decklib-empty');
  if (!list) {
    restoreScrollTop(ui.$('#content'), contentScroll);
    return;
  }
  // 整表重建会把焦点从刚点过的按钮上抹掉（UI-10）：按 data-focus-key 找回；那一项被删了
  // 就落到列表里第一张卡组的「使用」，列表空了落到卡组库标题
  preserveFocus(
    list,
    () => rebuildDeckLibList(list, empty),
    () =>
      list.querySelector<HTMLElement>('[data-focus-key^="decklib:use:"]') ??
      headingOf(document.getElementById('tab-decklib')),
  );
  restoreScrollTop(ui.$('#content'), contentScroll);
}

/** 卡组库标题（找不到返回 null），补 tabindex 让它可程序化聚焦 */
function headingOf(scope: HTMLElement | null): HTMLElement | null {
  const h = scope?.querySelector<HTMLElement>('h1');
  if (h && !h.hasAttribute('tabindex')) h.tabIndex = -1;
  return h ?? null;
}

function rebuildDeckLibList(list: HTMLElement, empty: HTMLElement | null): void {
  list.innerHTML = '';
  // 首次加载（缓存还空）：3 条 `.skel-row` 占位，别闪一下空态再闪出列表（§5.4）
  const skeleton = deckLibState === 'loading' && deckLibCache.length === 0;
  if (empty) empty.classList.toggle('hidden', skeleton || deckLibCache.length > 0);
  if (skeleton) {
    for (let i = 0; i < 3; i++) {
      const row = document.createElement('div');
      row.className = 'skel-row';
      list.append(row);
    }
    return;
  }

  for (const d of [...deckLibCache].reverse()) {
    const item = document.createElement('div');
    item.className = 'decklib-item';

    // 左缘色条早已作废：28px 职业 tile（§3.1 出现位置③ / §5.4）
    const bar = document.createElement('div');
    // 职业色一律走 [data-klass]（§3.1 一张表在 tokens.css）；旧的 k-<klass> 类没有任何规则，不再拼
    bar.className = 'decklib-klass-bar klass-tile';
    bar.dataset.klass = (d.klass || 'NEUTRAL').toUpperCase();

    const body = document.createElement('div');
    body.className = 'decklib-body';

    const head = document.createElement('div');
    head.className = 'decklib-head';
    const nameEl = document.createElement('div');
    nameEl.className = 'decklib-name';
    nameEl.textContent = d.name;
    // D2-30 #2：条目改单行 56px（规范），标签 / 备注这类次要信息不再单独占行，
    // 折进名称的 tip 里（悬停 / 长按可读，行高不再随内容长短抖动）。
    const secondary: string[] = [];
    if (d.tags.length) secondary.push(d.tags.join(' · '));
    if (d.notes) secondary.push(d.notes);
    setTip(nameEl, secondary.length ? [d.name, ...secondary].join('\n') : d.name);
    const klassEl = document.createElement('div');
    klassEl.className = 'decklib-klass';
    klassEl.textContent = tEnum('class', d.klass);
    const recEl = document.createElement('div');
    recEl.className = 'decklib-record';
    fillDeckRecord(recEl, d.code, d.name);
    head.append(nameEl, klassEl, recEl);

    body.append(head);

    const actions = document.createElement('div');
    actions.className = 'decklib-actions';

    const btnUse = document.createElement('button');
    btnUse.type = 'button';
    btnUse.className = 'btn primary';
    btnUse.dataset.focusKey = `decklib:use:${d.id}`;
    btnUse.append(mkIcon('i-play'));
    const useLabel = document.createElement('span');
    useLabel.textContent = t('decklib.use');
    btnUse.append(useLabel);
    onAsync(btnUse, 'click', async () => {
      try {
        const res = await ui.api.importDeck(d.code);
        setDeckLibMsg(res.ok, res.ok ? t('decklib.used') : deckImportErrText(res.error));
        if (res.ok) toast('ok', t('decklib.used'));
        else toast('err', deckImportErrText(res.error));
      } catch {
        setDeckLibMsg(false, t('deck.import.err'));
        toast('err', t('deck.import.err'));
      }
    });

    const btnCopy = mkIconButton('i-copy', t('decklib.copy'));
    onAsync(btnCopy, 'click', async () => {
      try {
        await navigator.clipboard.writeText(d.code);
        setDeckLibMsg(true, t('decklib.copied'));
        toast('ok', t('toast.copied'));
      } catch {
        // IR-E-15：复制失败是剪贴板的事，此前报「保存失败」
        setDeckLibMsg(false, t('decklib.err.copy'));
        toast('err', t('decklib.err.copy'));
      }
    });

    const btnAnalyze = mkIconButton('i-layers', t('decklib.analyze'));
    btnAnalyze.setAttribute('aria-expanded', String(expandedAnalyzeIds.has(d.id)));
    onAsync(btnAnalyze, 'click', async () => {
      if (expandedAnalyzeIds.has(d.id)) {
        expandedAnalyzeIds.delete(d.id);
        renderDeckLib();
        return;
      }
      expandedAnalyzeIds.add(d.id);
      if (!hasDeckAnalysis(d.code)) {
        try {
          rememberDeckAnalysis(d.code, await ui.api.analyzeDeck(d.code));
        } catch {
          // 分析 IPC 拒绝：不缓存（下次可重试），面板显示失败文案（R-07）
          setDeckLibMsg(false, t('decklib.analyzeFailed'));
          toast('err', t('decklib.analyzeFailed'));
        }
      }
      renderDeckLib();
    });

    const btnEdit = mkIconButton('i-edit', t('decklib.edit'));
    btnEdit.setAttribute('aria-expanded', String(editingDeckId === d.id));
    btnEdit.addEventListener('click', () => {
      const collapsing = editingDeckId === d.id;
      editingDeckId = collapsing ? null : d.id;
      // 收起时保留草稿（重新展开同一卡组回填未保存内容）；
      // 草稿只在保存成功 / 删除该卡组 / 切到其他卡组编辑时清空
      if (!collapsing && deckEditDraft && deckEditDraft.id !== d.id) deckEditDraft = null;
      renderDeckLib();
    });

    // 破坏性动作：danger + 二次确认（§4.3）。没有 modal.deleteDeck.* 键，直接传翻译好的文案
    const btnDel = mkIconButton('i-trash', t('decklib.delete'), 'danger');
    onAsync(btnDel, 'click', async () => {
      const ok = await confirmModal({
        title: t('decklib.delete'),
        body: t('decklib.deleteConfirm'),
        danger: true,
      });
      if (!ok) return;
      try {
        const res = await ui.api.deckLibDelete(d.id);
        if (!res.ok) {
          setDeckLibMsg(false, t('decklib.err.delete'));
          toast('err', t('decklib.err.delete'));
          return;
        }
      } catch {
        // IR-E-15：删除失败此前报「保存失败」
        setDeckLibMsg(false, t('decklib.err.delete'));
        toast('err', t('decklib.err.delete'));
        return;
      }
      toast('ok', t('toast.cleared'));
      if (editingDeckId === d.id) editingDeckId = null;
      // 收起态也可能留有该卡组的草稿，一并清理
      if (deckEditDraft?.id === d.id) deckEditDraft = null;
      expandedAnalyzeIds.delete(d.id);
      await reloadDeckLib({ force: true });
    });

    const more = document.createElement('details');
    more.className = 'decklib-more';
    const moreToggle = document.createElement('summary');
    moreToggle.className = 'btn ghost icon';
    moreToggle.dataset.focusKey = `decklib:more:${d.id}`;
    moreToggle.append(mkIcon('i-more'));
    moreToggle.setAttribute('aria-label', t('tools.moreSettings'));
    moreToggle.setAttribute('aria-haspopup', 'menu');
    setTip(moreToggle, t('tools.moreSettings'));
    const menu = document.createElement('div');
    menu.className = 'menu';
    menu.setAttribute('role', 'menu');
    const asMenuItem = (btn: HTMLButtonElement, label: string, danger = false) => {
      btn.className = danger ? 'item danger' : 'item';
      btn.setAttribute('role', 'menuitem');
      // 菜单点完即收起，重建后焦点回到「更多」按钮而不是一个看不见的菜单项
      btn.dataset.focusReturn = `decklib:more:${d.id}`;
      const text = document.createElement('span');
      text.textContent = label;
      btn.append(text);
      btn.addEventListener('click', () => {
        more.open = false;
      });
      return btn;
    };
    menu.append(
      asMenuItem(btnCopy, t('decklib.copy')),
      asMenuItem(btnAnalyze, t('decklib.analyze')),
      asMenuItem(btnEdit, t('decklib.edit')),
      asMenuItem(btnDel, t('decklib.delete'), true),
    );
    more.append(moreToggle, menu);
    actions.append(btnUse, more);
    // D2-30 #2：右侧「使用」+「更多」并入头行本身（而不是另起一行），
    // 与 .decklib-record 的 margin-left:auto 一起被推到行尾，收起态就是规范要求的单行。
    head.append(actions);

    if (expandedAnalyzeIds.has(d.id)) {
      body.append(renderAnalysisPanel(peekDeckAnalysis(d.code)));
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
        ui.scheduleRender();
      });

      const saveBtn = document.createElement('button');
      saveBtn.type = 'button';
      saveBtn.className = 'btn primary';
      // 保存 / 取消后表单收起：焦点回到该卡组的「更多」
      saveBtn.dataset.focusReturn = `decklib:more:${d.id}`;
      const saveLab = document.createElement('span');
      saveLab.textContent = t('decklib.save');
      saveBtn.append(saveLab);
      onAsync(saveBtn, 'click', async () => {
        saveDraft();
        const tags = inpTags.value
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter(Boolean);
        // §4.3：按钮文字不再变，只进 loading 态
        setButtonLoading(saveBtn, true);
        try {
          const res = await ui.api.deckLibUpdate({
            id: d.id,
            patch: { name: inpName.value.trim() || d.name, tags, notes: inpNotes.value },
          });
          if (!res.ok) {
            setDeckLibMsg(false, t('decklib.err'));
            toast('err', t('decklib.err'));
            return;
          }
          editingDeckId = null;
          deckEditDraft = null;
          setDeckLibMsg(true, t('decklib.saved'));
          toast('ok', t('toast.saved'));
          await reloadDeckLib({ force: true });
        } catch {
          // 保留 editingDeckId + deckEditDraft，用户可重试且不会丢稿。
          setDeckLibMsg(false, t('decklib.err'));
          toast('err', t('decklib.err'));
        } finally {
          setButtonLoading(saveBtn, false);
        }
      });

      // 取消：就地收起编辑表单（草稿保留，重新展开还在）
      const cancelBtn = document.createElement('button');
      cancelBtn.type = 'button';
      cancelBtn.className = 'btn';
      cancelBtn.dataset.focusReturn = `decklib:more:${d.id}`;
      const cancelLab = document.createElement('span');
      cancelLab.textContent = t('modal.cancel');
      cancelBtn.append(cancelLab);
      cancelBtn.addEventListener('click', () => {
        editingDeckId = null;
        renderDeckLib();
      });
      const formActions = document.createElement('div');
      formActions.className = 'btn-row';
      formActions.append(saveBtn, cancelBtn);

      form.append(labName, inpName, labTags, inpTags, labNotes, inpNotes, formActions);
      body.append(form);
    }

    // 展开态（分析面板 / 编辑表单）行要长高：CSS 靠这个类把 align-items 从 center 改成
    // flex-start，并补上下内边距。行本身的高度是 min-height，内容撑得开。
    item.classList.toggle('is-expanded', expandedAnalyzeIds.has(d.id) || editingDeckId === d.id);
    item.append(bar, body);
    list.append(item);
  }
}

/**
 * 重载卡组库。默认复用在途请求（tab 切换 / 重试 / 只读加载）；
 * 变更后重载必须传 `{ force: true }`，否则会拿到变更前发出的旧回包（X-06）。
 */
export function reloadDeckLib(opts?: DeckLibReloadOpts): Promise<void> {
  return runDeckLibReload(
    deckLibReloadCtl,
    {
      fetch: () => ui.api.deckLibList(),
      onStart: () => {
        deckStatsFailed.clear();
        touchDeckStats();
        deckLibState = 'loading';
      },
      onList: (list) => {
        deckLibCache = list;
        deckLibState = 'ready';
      },
      onError: () => {
        deckLibState = 'error';
        setDeckLibMsg(false, t('decklib.loadFailed'));
        toast('err', t('decklib.loadFailed'));
      },
      onSettle: () => {
        lastDeckLibFp = '';
        renderDeckLib();
      },
    },
    opts,
  );
}
