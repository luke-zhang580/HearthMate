/**
 * 主窗卡组库。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import { restoreScrollTop } from './shared/dom.js';
import { tEnum } from './shared/format.js';
import { setBounded } from '../../shared/cache.js';
import { curveBarHeightPct, curveBarLabel } from '../../shared/overlay.js';
import {
  getMatchesCache,
  getMatchesSummary,
  getMatchesRev,
  wlOf,
  renderBarStats,
} from './appMatches.js';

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

export function isDeckLibLoaded(): boolean {
  return deckLibLoaded;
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
let deckLibLoaded = false;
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
  const summary = getMatchesSummary();
  const fp = summary?.deckListKeys?.[deck.code];
  const recs = getMatchesCache().filter((m) => {
    if (!m.deckCode) return false;
    if (m.deckCode === deck.code) return true;
    return !!(fp && summary?.deckListKeys?.[m.deckCode] === fp);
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

export function deckRecordText(code: string): string {
  const summary = getMatchesSummary();
  const listKey = summary?.deckListKeys?.[code];
  const bucket = (listKey ? summary?.byDeckList?.[listKey] : undefined) ?? summary?.byDeck[code];
  if (bucket) {
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0; // matchRateFromWl
    return fmt('decklib.record', { w: bucket.w, l: bucket.l, rate });
  }
  const recs = getMatchesCache().filter((m) => m.deckCode === code);
  if (!recs.length) return t('decklib.noRecord');
  const { w, l, rate } = wlOf(recs);
  return fmt('decklib.record', { w, l, rate });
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
    matchesRev: getMatchesRev(),
  });
  if (fp === lastDeckLibFp) return;
  // 编辑中（焦点在表单输入框）跳过重建保住焦点；fp 不落盘，编辑结束后的下一次渲染补上
  if (editingDeckId && deckLibEditFocused()) return;
  lastDeckLibFp = fp;
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const contentScroll = ui.$('#content').scrollTop;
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
    btnUse.addEventListener('click', async () => {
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
    btnDel.addEventListener('click', async () => {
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
        ui.scheduleRender();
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
  restoreScrollTop(ui.$('#content'), contentScroll);
}

export async function reloadDeckLib(): Promise<void> {
  try {
    deckLibCache = await ui.api.deckLibList();
  } catch {
    // 列表拉取失败：保留上次缓存并提示；deckLibLoaded 置真让页面照常渲染而非空白（R-07）
    setDeckLibMsg(false, t('decklib.loadFailed'));
  }
  deckLibLoaded = true;
  renderDeckLib();
}
