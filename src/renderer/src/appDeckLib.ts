/**
 * 主窗卡组库。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import { restoreScrollTop, onAsync } from './shared/dom.js';
import { tEnum } from './shared/format.js';
import { setBounded } from '../../shared/cache.js';
import { curveBarHeightPct, curveBarLabel } from '../../shared/overlay.js';
import {
  newDeckLibReloadCtl,
  runDeckLibReload,
  type DeckLibReloadOpts,
} from '../../shared/deckLibReload.js';
import { renderBarStats } from './appMatches.js';

export interface AppDeckLibHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
  syncActionButtons(): void;
}

let ui: AppDeckLibHost;
let lastDeckLibFp = '';

export function initAppDeckLib(h: AppDeckLibHost): void {
  ui = h;
}

export type DeckLibLoadState = 'idle' | 'loading' | 'ready' | 'error';

export function isDeckLibLoaded(): boolean {
  return deckLibState === 'ready' || (deckLibState === 'error' && deckLibCache.length > 0);
}

export function deckLibLoadState(): DeckLibLoadState {
  return deckLibState;
}

export function hasDeckAnalysis(code: string): boolean {
  return deckAnalysisCache.has(code);
}

export function peekDeckAnalysis(code: string): DeckAnalysis | null | undefined {
  return deckAnalysisCache.get(code);
}

export function rememberDeckAnalysis(code: string, value: DeckAnalysis | null): void {
  setBounded(deckAnalysisCache, code, value, DECK_ANALYSIS_CACHE_MAX);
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
};
const deckStatsByCode = new Map<string, DeckStatsVM>();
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

function rememberDeckStatsFailure(code: string, rev: number): void {
  deckStatsFailed.set(code, rev);
  touchDeckStats();
}

function ensureDeckStats(code: string): DeckStatsVM | undefined {
  if (!code) return undefined;
  const rev = deckStoreRev();
  if (deckStatsStoreRev !== rev) {
    deckStatsByCode.clear();
    deckStatsFailed.clear();
    deckStatsStoreRev = rev;
    touchDeckStats();
  }
  const hit = deckStatsByCode.get(code);
  if (hit) return hit;
  if (deckStatsFailed.has(code)) return undefined;
  if (!deckStatsInflight.has(code)) {
    const req = ui.api
      .getDeckStats(code)
      .then((res) => {
        if (res.ok && 'stats' in res && res.stats) {
          deckStatsByCode.set(code, res.stats);
          deckStatsFailed.delete(code);
          touchDeckStats();
        } else rememberDeckStatsFailure(code, rev);
      })
      .catch(() => rememberDeckStatsFailure(code, rev))
      .finally(() => {
        deckStatsInflight.delete(code);
        lastDeckLibFp = '';
        ui.scheduleRender();
      });
    deckStatsInflight.set(code, req);
  }
  return undefined;
}
let editingDeckId: string | null = null;
/** 卡组库中已展开分析面板的卡组 id */
const expandedAnalyzeIds = new Set<string>();
/** 卡组码 → 分析结果缓存（避免 render 重复 IPC）；有界，按插入顺序淘汰（R-10） */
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
  if (!host) return;
  host.innerHTML = '';
  if (!deck.code) return;
  const stats = ensureDeckStats(deck.code);
  if (!stats || deckStatsFailed.has(deck.code) || !Object.keys(stats.byOpp).length) return;
  const byOpp = new Map<string, { result: string }[]>();
  for (const [klass, bucket] of Object.entries(stats.byOpp)) {
    const recs: { result: string }[] = [
      ...Array.from({ length: bucket.w }, () => ({ result: 'WON' })),
      ...Array.from({ length: bucket.l }, () => ({ result: 'LOST' })),
      ...Array.from({ length: bucket.tied }, () => ({ result: 'TIED' })),
    ];
    byOpp.set(klass, recs);
  }
  renderBarStats(host, byOpp, (key) => (key === '_' ? t('misc.unknown') : tEnum('class', key)));
  const title = document.createElement('div');
  title.className = 'deck-analysis-label';
  title.textContent = t('deck.matchup');
  host.insertBefore(title, host.firstChild);
  const scope = document.createElement('div');
  scope.className = 'hint';
  scope.textContent = fmt('stats.activeScope', { n: stats.activeLimit });
  host.append(scope);
}

export function deckRecordText(code: string): string {
  const stats = ensureDeckStats(code);
  if (deckStatsFailed.has(code)) return t('decklib.recordFailed');
  if (!stats) return t('decklib.recordLoading');
  if (!stats.total) return t('decklib.noRecord');
  return fmt('decklib.record', { w: stats.w, l: stats.l, rate: stats.rate });
}

export function setDeckLibMsg(ok: boolean, text: string): void {
  const msg = ui.$('#decklib-msg');
  msg.textContent = text;
  msg.className = 'form-msg ' + (ok ? 'ok' : 'err');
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
    const col = document.createElement('div');
    col.className = 'deck-analysis-bar-col';
    const track = document.createElement('div');
    track.className = 'deck-analysis-bar-track';
    const bar = document.createElement('div');
    bar.className = 'deck-analysis-bar';
    bar.style.height = `${curveBarHeightPct(curve[i]!, max)}%`;
    bar.title = `${curveBarLabel(i)}: ${curve[i]}`;
    track.append(bar);
    const lab = document.createElement('span');
    lab.className = 'deck-analysis-bar-lab';
    lab.textContent = curveBarLabel(i);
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

export function renderDeckLib(): void {
  if (!liveState()) return;
  const fp = contentFp({
    lang: liveState()!.lang,
    decks: deckLibCache,
    editingDeckId,
    draft: deckEditDraft,
    analyzeIds: [...expandedAnalyzeIds],
    analysis: [...expandedAnalyzeIds].map((id) => {
      const d = deckLibCache.find((x) => x.id === id);
      return d ? (deckAnalysisCache.get(d.code) ?? null) : null;
    }),
    storeRev: deckStoreRev(),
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
  const list = ui.$('#decklib-list');
  const empty = ui.$('#decklib-empty');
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
    onAsync(btnUse, 'click', async () => {
      try {
        const res = await ui.api.importDeck(d.code);
        setDeckLibMsg(res.ok, res.ok ? t('decklib.used') : t('deck.import.err'));
      } catch {
        setDeckLibMsg(false, t('deck.import.err'));
      }
    });

    const btnCopy = document.createElement('button');
    btnCopy.type = 'button';
    btnCopy.className = 'btn';
    btnCopy.textContent = t('decklib.copy');
    onAsync(btnCopy, 'click', async () => {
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
    onAsync(btnAnalyze, 'click', async () => {
      if (expandedAnalyzeIds.has(d.id)) {
        expandedAnalyzeIds.delete(d.id);
        renderDeckLib();
        return;
      }
      expandedAnalyzeIds.add(d.id);
      if (!deckAnalysisCache.has(d.code)) {
        try {
          rememberDeckAnalysis(d.code, await ui.api.analyzeDeck(d.code));
        } catch {
          // 分析 IPC 拒绝：不缓存（下次可重试），面板显示失败文案（R-07）
          setDeckLibMsg(false, t('decklib.analyzeFailed'));
        }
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
    onAsync(btnDel, 'click', async () => {
      if (!confirm(t('decklib.deleteConfirm'))) return;
      try {
        const res = await ui.api.deckLibDelete(d.id);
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
      await reloadDeckLib({ force: true });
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
        ui.scheduleRender();
      });

      const saveBtn = document.createElement('button');
      saveBtn.type = 'button';
      saveBtn.className = 'btn primary';
      saveBtn.textContent = t('decklib.save');
      onAsync(saveBtn, 'click', async () => {
        saveDraft();
        const tags = inpTags.value
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter(Boolean);
        saveBtn.disabled = true;
        try {
          const res = await ui.api.deckLibUpdate({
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
          await reloadDeckLib({ force: true });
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
  restoreScrollTop(ui.$('#content'), contentScroll);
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
      },
      onSettle: () => {
        lastDeckLibFp = '';
        renderDeckLib();
      },
    },
    opts,
  );
}
