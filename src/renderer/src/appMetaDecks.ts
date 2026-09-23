/**
 * 卡组库「环境卡组」区（WP-4E / PR-09）：Firestone 公开统计里的构筑卡组榜，一键导入卡组库。
 *
 * D-11 自用口径：
 * - 只在「云统计」开关打开时向主进程要数据；关着只显示说明，**不发 IPC**（主进程那边同样不出网）；
 * - 区块说明与导入后的卡组备注都写明来源（Firestone / Zero-to-Heroes）与「未获授权、仅供个人使用」；
 * - 不自动加载：打开页面不出网，点「加载」才请求（段位 / 时间窗沿用云统计设置）。
 *
 * 导入走既有 `deck-lib-save`：卡组码解码、职业反查与卡组库上限都在主进程那一套里。
 */
import { currentState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { tEnum, fmtTime } from './shared/format.js';
import { toast, setButtonLoading } from './ui/toast.js';
import { svgIcon } from './shared/dom.js';

interface MetaDecksHost {
  api: MainApi;
  /** 导入成功后刷新卡组库列表 */
  onImported(): void;
}

type MetaDecksState =
  | { phase: 'idle' }
  | { phase: 'loading' }
  | { phase: 'ready'; data: MetaDecksVM }
  | { phase: 'error'; error: string };

let host: MetaDecksHost | null = null;
let state: MetaDecksState = { phase: 'idle' };
let format: 'standard' | 'wild' = 'standard';
let klassFilter = '';
/** 状态修订号：进渲染指纹，数据变了才重建 DOM */
let rev = 0;
let lastFp = '';

export function initMetaDecks(h: MetaDecksHost): void {
  host = h;
}

function cloudEnabled(): boolean {
  return currentState()?.settings?.cloudStatsEnabled === true;
}

/** 按职业筛（空串 = 全部） */
export function filterMetaDecks(decks: readonly MetaDeckVM[], klass: string): MetaDeckVM[] {
  return klass ? decks.filter((d) => d.klass === klass) : [...decks];
}

/** 卡组名：上游原型名（英文短名）；缺省时用职业名 */
export function metaDeckName(deck: MetaDeckVM): string {
  return deck.archetypeName || tEnum('class', deck.klass);
}

/** 段位 / 时间窗切片的展示名（与设置页同一组文案键） */
function sliceLabel(value: string): string {
  switch (value) {
    case 'legend-diamond':
      return t('slice.legend-diamond');
    case 'legend':
      return t('slice.legend');
    case 'last-patch':
      return t('slice.last-patch');
    case 'past-seven':
      return t('slice.past-seven');
    case 'past-three':
      return t('slice.past-three');
    default:
      return value;
  }
}

/** 导入卡组库时写进备注的来源说明（D-11：如实标注来源与授权状态） */
export function metaDeckImportNote(deck: MetaDeckVM, data: MetaDecksVM): string {
  return fmt('metaDecks.note', {
    rank: sliceLabel(data.rank),
    window: sliceLabel(data.time),
    games: deck.games,
    wr: deck.winrate.toFixed(1),
  });
}

function bump(next: MetaDecksState): void {
  state = next;
  rev += 1;
  renderMetaDecks();
}

async function loadMetaDecks(): Promise<void> {
  // 双保险：开关关着连 IPC 都不发（主进程那边也会回 disabled）
  if (!host || !cloudEnabled()) return;
  bump({ phase: 'loading' });
  let next: MetaDecksState;
  try {
    const res = await host.api.getMetaDecks(format);
    next = res.ok ? { phase: 'ready', data: res.data } : { phase: 'error', error: res.error };
  } catch {
    next = { phase: 'error', error: 'unavailable' };
  }
  bump(next);
}

async function importMetaDeck(
  deck: MetaDeckVM,
  data: MetaDecksVM,
  btn: HTMLButtonElement,
): Promise<void> {
  if (!host) return;
  setButtonLoading(btn, true);
  try {
    const res = await host.api.deckLibSave({
      name: metaDeckName(deck),
      code: deck.deckCode,
      tags: [t('metaDecks.tag')],
      notes: metaDeckImportNote(deck, data),
    });
    if (res.ok) {
      toast('ok', t('metaDecks.imported'));
      host.onImported();
    } else {
      toast('err', t('metaDecks.importFailed'));
    }
  } catch {
    toast('err', t('metaDecks.importFailed'));
  } finally {
    setButtonLoading(btn, false);
  }
}

function hint(text: string, cls = 'hint'): HTMLElement {
  const p = document.createElement('p');
  p.className = cls;
  p.textContent = text;
  return p;
}

function toolbar(data: MetaDecksVM | null): HTMLElement {
  const bar = document.createElement('div');
  bar.className = 'matches-filters meta-decks-toolbar';
  const fmtLabel = document.createElement('label');
  const fmtText = document.createElement('span');
  fmtText.textContent = t('builder.format');
  const fmtSel = document.createElement('select');
  fmtSel.dataset.metaDecks = 'format';
  for (const [value, key] of [
    ['standard', 'ft.FT_STANDARD'],
    ['wild', 'ft.FT_WILD'],
  ] as const) {
    const opt = document.createElement('option');
    opt.value = value;
    opt.textContent = t(key);
    fmtSel.append(opt);
  }
  fmtSel.value = format;
  fmtSel.addEventListener('change', () => {
    format = fmtSel.value === 'wild' ? 'wild' : 'standard';
    // 换格式要重新拉；已加载过的直接按新格式拉，没加载过的只记住选择
    if (state.phase === 'idle') {
      rev += 1;
      renderMetaDecks();
      return;
    }
    void loadMetaDecks();
  });
  fmtLabel.append(fmtText, fmtSel);

  const clsLabel = document.createElement('label');
  const clsText = document.createElement('span');
  clsText.textContent = t('metaDecks.class');
  const clsSel = document.createElement('select');
  clsSel.dataset.metaDecks = 'class';
  const all = document.createElement('option');
  all.value = '';
  all.textContent = t('matches.filter.all');
  clsSel.append(all);
  const classes = [...new Set((data?.decks ?? []).map((d) => d.klass))].sort();
  for (const k of classes) {
    const opt = document.createElement('option');
    opt.value = k;
    opt.textContent = tEnum('class', k);
    clsSel.append(opt);
  }
  clsSel.value = classes.includes(klassFilter) ? klassFilter : '';
  clsSel.addEventListener('change', () => {
    klassFilter = clsSel.value;
    rev += 1;
    renderMetaDecks();
  });
  clsLabel.append(clsText, clsSel);

  const load = document.createElement('button');
  load.type = 'button';
  load.className = 'btn secondary';
  load.dataset.metaDecks = 'load';
  const loadText = document.createElement('span');
  loadText.textContent = t('metaDecks.load');
  load.append(svgIcon('i-refresh'), loadText);
  load.disabled = state.phase === 'loading';
  load.addEventListener('click', () => {
    void loadMetaDecks();
  });
  bar.append(fmtLabel, clsLabel, load);
  return bar;
}

function deckRow(deck: MetaDeckVM, data: MetaDecksVM): HTMLElement {
  const row = document.createElement('div');
  row.className = 'meta-deck-row';
  const name = document.createElement('span');
  name.className = 'meta-deck-name';
  name.textContent = `${tEnum('class', deck.klass)} · ${metaDeckName(deck)}`;
  const stats = document.createElement('span');
  stats.className = 'meta-deck-stats hint';
  stats.textContent = fmt('metaDecks.stats', { games: deck.games, wr: deck.winrate.toFixed(1) });
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn secondary';
  btn.dataset.metaDecks = 'import';
  const label = document.createElement('span');
  label.textContent = t('metaDecks.import');
  btn.append(svgIcon('i-download'), label);
  btn.addEventListener('click', () => {
    void importMetaDeck(deck, data, btn);
  });
  row.append(name, stats, btn);
  return row;
}

/** 渲染环境卡组区（卡组库页激活时由 app 调；按指纹跳过无变化的重建） */
export function renderMetaDecks(): void {
  const body = document.getElementById('meta-decks-body');
  if (!body) return;
  const enabled = cloudEnabled();
  const fp = [currentState()?.lang ?? '', enabled, rev, format, klassFilter].join('|');
  if (fp === lastFp) return;
  lastFp = fp;
  body.replaceChildren();
  if (!enabled) {
    body.append(hint(t('metaDecks.disabled')));
    return;
  }
  const data = state.phase === 'ready' ? state.data : null;
  body.append(toolbar(data));
  if (state.phase === 'idle') {
    body.append(hint(t('metaDecks.idle')));
    return;
  }
  if (state.phase === 'loading') {
    const p = hint(t('metaDecks.loading'));
    p.setAttribute('role', 'status');
    body.append(p);
    return;
  }
  if (state.phase === 'error') {
    const p = hint(t('metaDecks.failed'), 'hint err');
    p.setAttribute('role', 'alert');
    body.append(p);
    return;
  }
  const loaded = state.data;
  const meta = [
    fmt('metaDecks.updated', {
      time: fmtTime(loaded.updatedAt ?? loaded.fetchedAt),
      rank: sliceLabel(loaded.rank),
      window: sliceLabel(loaded.time),
    }),
  ];
  if (loaded.stale) meta.push(t('metaDecks.stale'));
  body.append(hint(meta.join(' · ')));
  const decks = filterMetaDecks(loaded.decks, klassFilter);
  if (!decks.length) {
    body.append(hint(t('metaDecks.empty')));
    return;
  }
  const list = document.createElement('div');
  list.className = 'meta-deck-list';
  for (const deck of decks) list.append(deckRow(deck, loaded));
  body.append(list);
}
