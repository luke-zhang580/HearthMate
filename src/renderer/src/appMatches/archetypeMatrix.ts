/**
 * 战绩页「原型对阵」区块（WP-4A / PR-02）与应用内刷新原型库（PR-01）。
 *
 * - 矩阵：行 = 对手原型（战绩里存的 `oppArchetype.id`，名字按当前原型库与界面语言解析），
 *   列 = 我的卡组（同牌表合并），格 = 胜负与胜率；数据来自 `get-archetype-matrix`，范围与筛选同战绩摘要。
 *   原型是本地原型库按对手打出的牌**推测**的：页面如实写明，「回填」「存疑」在提示里标出。
 * - 刷新：`refresh-archetypes` 先出草稿与差异报告（不改原型库），用户看过点「确认写入」才落盘；
 *   云统计关着时按钮置灰并说明原因（D-11：挂在云统计开关下，关掉即不请求）；可「恢复原型库」撤销。
 *
 * 自带一份小状态与指纹，不进 appMatches 的整表指纹：矩阵晚到不必重建战绩表。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, fmtPlural } from '../shared/i18n.js';
import { onAsync } from '../shared/dom.js';
import { tEnum, wrTone } from '../shared/format.js';
import { setTip } from '../ui/tip.js';
import { toastErr, toastOk, withButtonLoading } from '../ui/toast.js';
import { confirmModal } from '../ui/modal.js';
import { infoParagraph, showInfoDialog } from '../ui/infoDialog.js';
import { host } from './state.js';
import { includeArchivedSelected, matchFilterQuery } from './filters.js';
import { q, sampleMark } from './ui.js';

/** 一格少于这么多局只作参考（个人数据样本小，阈值远低于云端的 200） */
export const MATRIX_SAMPLE_MIN = 5;

const mx = {
  data: null as ArchetypeMatrixVM | null,
  /** 拉取序号：筛选连改时丢弃乱序到达的旧结果 */
  seq: 0,
  /** 数据版本：每到一份新矩阵 +1，进渲染指纹 */
  rev: 0,
  /** 有请求在途（IR2-E-28：首拉未返回时出骨架，不再只剩一段说明） */
  loading: false,
  /** 最近一次拉取失败（IPC 拒绝 / 回包形状不对）；手上还没有任何一份矩阵时出错误态 +「重试」 */
  failed: false,
  lastFp: '',
};

/** 拉一份矩阵（筛选 / 范围变化、战绩重拉后调用）；失败保留上一份，下次再拉 */
export async function refreshArchetypeMatrix(): Promise<void> {
  const api = host?.api;
  // 独立面板窗 / 测试替身里没有这条桥：直接跳过
  if (!api || typeof api.getArchetypeMatrix !== 'function') return;
  const mySeq = ++mx.seq;
  mx.loading = true;
  renderArchetypeMatrix();
  let ok = false;
  try {
    const data = await api.getArchetypeMatrix({
      ...matchFilterQuery(),
      includeArchived: includeArchivedSelected(),
    });
    if (mySeq !== mx.seq) return;
    // 形状不对（旧宿主 / 替身回了别的东西）就当没拿到：不让半截对象进渲染
    if (data && Array.isArray(data.rows) && Array.isArray(data.decks)) {
      mx.data = data;
      mx.rev++;
      ok = true;
    }
  } catch {
    // 瞬时 IPC 失败：保留上一份矩阵；一份都没有时由渲染出错误态
    if (mySeq !== mx.seq) return;
  }
  mx.loading = false;
  mx.failed = !ok;
  renderArchetypeMatrix();
}

/** 胜率（百分比整数）；没有分出胜负的局时为 null */
function rateOf(b: MatchSummaryBucket): number | null {
  const decided = b.w + b.l;
  return decided ? Math.round((b.w / decided) * 100) : null;
}

/** 一格：`W-L` + 胜率（按三档上色），样本少时叠 ○ */
function fillBucketCell(td: HTMLTableCellElement, b: MatchSummaryBucket, tip: string): void {
  td.className = 'num matrix-cell';
  if (!b.total) {
    td.textContent = '—';
    td.classList.add('matrix-empty-cell');
    return;
  }
  const rate = rateOf(b);
  const record = document.createElement('span');
  record.textContent = b.tied ? `${b.w}-${b.l}-${b.tied}` : `${b.w}-${b.l}`;
  td.append(record);
  if (rate !== null) {
    const pct = document.createElement('span');
    pct.className = `matrix-rate ${wrTone(rate)}`;
    pct.textContent = `${rate}%`;
    td.append(' ', pct);
  }
  const thin = b.total < MATRIX_SAMPLE_MIN;
  if (thin) {
    td.classList.add('matrix-thin');
    td.append(' ', sampleMark(b.total));
  }
  setTip(td, thin ? `${tip}\n${fmt('matrix.thinTip', { min: MATRIX_SAMPLE_MIN })}` : tip);
}

function deckLabel(d: ArchetypeMatrixDeckVM): string {
  if (d.other) return t('matrix.otherDecks');
  if (d.name) return d.name;
  if (d.klass) return tEnum('class', d.klass);
  return t('matrix.noDeck');
}

function rowLabel(r: ArchetypeMatrixRowVM): string {
  return r.id ? r.name || r.id : t('matrix.unknownRow');
}

/** 原型库来源行（D-11：写明来源与授权状态） */
function libraryText(lib: ArchetypeLibraryVM | undefined): string {
  if (!lib || !lib.count) return t('matrix.library.none');
  const vars = { patch: lib.patch ?? '—' };
  switch (lib.origin) {
    case 'none':
      return t('matrix.library.none');
    case 'bundled':
      return fmtPlural('matrix.library.bundled', lib.count, vars);
    case 'user':
      return fmtPlural('matrix.library.user', lib.count, vars);
    case 'refreshed':
      return fmtPlural('matrix.library.refreshed', lib.count, vars);
  }
}

function cellTip(deck: string, arch: string, b: MatchSummaryBucket): string {
  const rate = rateOf(b);
  return fmt('matrix.cellTip', {
    deck,
    arch,
    w: b.w,
    l: b.l,
    rate: rate === null ? '—' : rate,
  });
}

function buildHead(data: ArchetypeMatrixVM): HTMLTableRowElement {
  const tr = document.createElement('tr');
  const first = document.createElement('th');
  first.textContent = t('matrix.colArchetype');
  tr.append(first);
  for (const d of data.decks) {
    const th = document.createElement('th');
    th.className = 'num';
    th.textContent = deckLabel(d);
    setTip(th, `${deckLabel(d)} · ${fmt('matrix.deckGames', { n: d.games })}`);
    tr.append(th);
  }
  const total = document.createElement('th');
  total.className = 'num';
  total.textContent = t('matrix.colTotal');
  tr.append(total);
  return tr;
}

function buildRow(data: ArchetypeMatrixVM, r: ArchetypeMatrixRowVM): HTMLTableRowElement {
  const tr = document.createElement('tr');
  if (!r.id) tr.className = 'matrix-unknown';
  const label = rowLabel(r);
  const head = document.createElement('td');
  const name = document.createElement('span');
  name.textContent = label;
  head.append(name);
  if (r.klass) {
    const klass = document.createElement('span');
    klass.className = 'hint matrix-klass';
    klass.textContent = tEnum('class', r.klass);
    head.append(' ', klass);
  }
  const notes: string[] = [];
  if (r.backfilled > 0) notes.push(fmt('matrix.rowBackfilled', { n: r.backfilled }));
  if (r.ambiguous > 0) notes.push(fmt('matrix.rowAmbiguous', { n: r.ambiguous }));
  if (!r.id) notes.push(t('matrix.unknownTip'));
  if (notes.length) {
    const mark = document.createElement('span');
    mark.className = 'shape pre unknown matrix-note-mark';
    head.append(' ', mark);
  }
  setTip(head, [label, ...notes].join('\n'));
  tr.append(head);
  data.decks.forEach((d, i) => {
    const td = document.createElement('td');
    const b = r.cells[i] ?? { w: 0, l: 0, tied: 0, total: 0 };
    fillBucketCell(td, b, cellTip(deckLabel(d), label, b));
    tr.append(td);
  });
  const total = document.createElement('td');
  fillBucketCell(total, r.total, cellTip(t('matrix.colTotal'), label, r.total));
  total.classList.add('matrix-total');
  tr.append(total);
  return tr;
}

/** 刷新 / 恢复按钮的可用性：刷新挂在云统计开关下，恢复只在当前库是应用内刷新生成时出现 */
function syncMatrixButtons(): void {
  const cloudOn = liveState()?.settings.cloudStatsEnabled === true;
  const refresh = q<HTMLButtonElement>('#btn-archetypes-refresh');
  if (refresh && !refresh.classList.contains('is-loading')) {
    refresh.disabled = !cloudOn;
    setTip(refresh, cloudOn ? t('matrix.refreshTip') : t('matrix.refreshNeedsCloud'));
  }
  const revert = q<HTMLButtonElement>('#btn-archetypes-revert');
  revert?.classList.toggle('hidden', mx.data?.library?.origin !== 'refreshed');
}

/** 渲染矩阵区块（没有数据时只刷按钮与空态）；指纹未变不重建 */
export function renderArchetypeMatrix(): void {
  const card = q('#matches-archetype-matrix');
  if (!card) return;
  syncMatrixButtons();
  const fp = `${mx.rev}|${mx.loading}|${mx.failed}|${liveState()?.lang ?? ''}`;
  if (fp === mx.lastFp) return;
  mx.lastFp = fp;
  const data = mx.data;
  // IR2-E-28：手上还没有矩阵时三态之一——在途出骨架、失败出错误态 +「重试」（拉到了但范围里
  // 没有构筑对战才是下面的空态）；已有一份矩阵时重拉不闪骨架、失败也继续显示旧的那份
  q('#matrix-loading')?.classList.toggle('hidden', !(data === null && mx.loading));
  q('#matrix-error')?.classList.toggle('hidden', !(data === null && !mx.loading && mx.failed));
  const source = q('#matrix-source');
  if (source) source.textContent = data ? libraryText(data.library) : '';
  const head = q('#matrix-head');
  const body = q('#matrix-body');
  const empty = q('#matrix-empty');
  const table = q('#matrix-table');
  const summary = q('#matrix-summary');
  head?.replaceChildren();
  body?.replaceChildren();
  const has = data !== null && data.total > 0;
  // 还没拉到（null）时两样都不出；拉到了但范围里没有构筑对战才出空态
  empty?.classList.toggle('hidden', has || data === null);
  table?.classList.toggle('hidden', !has);
  if (summary) summary.textContent = '';
  if (data === null || data.total <= 0 || !head || !body) return;
  if (summary) {
    summary.textContent = fmt('matrix.summary', {
      total: data.total,
      identified: data.identified,
      backfilled: data.backfilled,
    });
  }
  head.append(buildHead(data));
  for (const r of data.rows) body.append(buildRow(data, r));
}

/* ───────────────────────── 刷新原型库（PR-01） ───────────────────────── */

/** 失败码 → 文案（逐条字面键，i18n 审计按字面收） */
function refreshErrorText(code: string): string {
  switch (code) {
    case 'cloudDisabled':
      return t('matrix.err.cloudDisabled');
    case 'cardsNotReady':
      return t('matrix.err.cardsNotReady');
    case 'fetchFailed':
      return t('matrix.err.fetchFailed');
    case 'writeFailed':
      return t('matrix.err.writeFailed');
    case 'stale':
      return t('matrix.err.stale');
    case 'noDraft':
      return t('matrix.err.noDraft');
    case 'notRefreshed':
      return t('matrix.err.notRefreshed');
    default:
      return fmt('matrix.err.generic', { code });
  }
}

function skipReasonText(reason: ArchetypeRefreshReportVM['skipped'][number]['reason']): string {
  switch (reason) {
    case 'detail':
      return t('matrix.draft.skip.detail');
    case 'class':
      return t('matrix.draft.skip.class');
    case 'cores':
      return t('matrix.draft.skip.cores');
    case 'invalid':
      return t('matrix.draft.skip.invalid');
  }
}

function listSection(body: HTMLElement, title: string, items: string[]): void {
  if (!items.length) return;
  const h = document.createElement('h3');
  h.textContent = title;
  body.append(h);
  const ul = document.createElement('ul');
  ul.className = 'matrix-draft-list';
  for (const text of items) {
    const li = document.createElement('li');
    li.textContent = text;
    ul.append(li);
  }
  body.append(ul);
}

/** 草稿报告正文：来源（D-11）→ 摘要 → 新增 / 疑似过期 / 未收录 / 查不到的核心卡 → 确认说明 */
function buildDraftBody(body: HTMLElement, r: ArchetypeRefreshReportVM): void {
  body.append(
    infoParagraph(
      fmt('matrix.draft.source', {
        source: r.source,
        format: r.slice.format,
        rank: r.slice.rank,
        time: r.slice.time,
      }),
      'hint',
    ),
  );
  body.append(
    infoParagraph(
      fmtPlural('matrix.draft.summary', r.localCount, {
        local: r.localCount,
        cloud: r.cloudCount,
        added: r.additions.length,
        skipped: r.skipped.length,
      }),
    ),
  );
  if (r.upstreamPatch && r.upstreamPatch !== r.basePatch) {
    body.append(
      infoParagraph(fmt('matrix.draft.patch', { from: r.basePatch ?? '—', to: r.upstreamPatch })),
    );
  }
  if (!r.additions.length) body.append(infoParagraph(t('matrix.draft.noAdditions')));
  listSection(
    body,
    t('matrix.draft.added'),
    r.additions.map((a) =>
      fmt('matrix.draft.addedItem', {
        name: a.name,
        klass: tEnum('class', a.klass),
        games: Math.round(a.totalGames),
        cards: a.coreCards.map((c) => c.name ?? c.id).join(' / '),
      }),
    ),
  );
  listSection(
    body,
    t('matrix.draft.stale'),
    r.report.likelyStale.map((s) =>
      s.nameEn ? fmt('matrix.draft.staleItem', { id: s.id, name: s.nameEn }) : s.id,
    ),
  );
  listSection(
    body,
    t('matrix.draft.skipped'),
    r.skipped.map((s) =>
      fmt('matrix.draft.skippedItem', {
        name: s.name,
        games: Math.round(s.totalGames),
        reason: skipReasonText(s.reason),
      }),
    ),
  );
  listSection(
    body,
    t('matrix.draft.unknownCards'),
    r.report.unknownCoreCards.map((u) => `${u.archetypeId}: ${u.cardId}`),
  );
  if (r.detailFailures.length) {
    body.append(infoParagraph(fmtPlural('matrix.draft.failures', r.detailFailures.length), 'hint'));
  }
  body.append(infoParagraph(t('matrix.draft.confirmNote'), 'hint'));
}

async function applyDraft(draftId: string): Promise<void> {
  const res = await host.api.refreshArchetypes({ action: 'apply', draftId });
  if (!res.ok) {
    toastErr(refreshErrorText(res.error));
    return;
  }
  toastOk(fmt('matrix.applied', { n: 'added' in res ? (res.added ?? 0) : 0 }));
  await refreshArchetypeMatrix();
}

async function startRefresh(btn: HTMLButtonElement | null): Promise<void> {
  const res = await withButtonLoading(btn, () => host.api.refreshArchetypes({ action: 'draft' }));
  syncMatrixButtons();
  if (!res.ok) {
    toastErr(refreshErrorText(res.error));
    return;
  }
  if (!('draftId' in res)) return;
  const report = res;
  const shown = showInfoDialog({
    title: t('matrix.draft.title'),
    build: (body) => buildDraftBody(body, report),
    actions: [
      {
        labelKey: 'matrix.draft.apply',
        closes: true,
        run: () => applyDraft(report.draftId),
      },
    ],
  });
  // 没有说明框宿主（旧 HTML）：退回确认框，至少让用户看到摘要再决定
  if (!shown) {
    const ok = await confirmModal({
      title: t('matrix.draft.title'),
      body: fmtPlural('matrix.draft.summary', report.localCount, {
        local: report.localCount,
        cloud: report.cloudCount,
        added: report.additions.length,
        skipped: report.skipped.length,
      }),
      confirmLabel: t('matrix.draft.apply'),
    });
    if (ok) await applyDraft(report.draftId);
  }
}

async function revertLibrary(btn: HTMLButtonElement | null): Promise<void> {
  const ok = await confirmModal({
    title: t('matrix.revert'),
    body: t('matrix.revertBody'),
    confirmLabel: t('matrix.revert'),
  });
  if (!ok) return;
  const res = await withButtonLoading(btn, () => host.api.refreshArchetypes({ action: 'revert' }));
  if (!res.ok) {
    toastErr(refreshErrorText(res.error));
    return;
  }
  toastOk(t('matrix.reverted'));
  await refreshArchetypeMatrix();
}

/** 绑定刷新 / 恢复按钮（战绩页 bindMatchesEvents 里调一次） */
export function bindArchetypeMatrix(): void {
  const refresh = q<HTMLButtonElement>('#btn-archetypes-refresh');
  onAsync(refresh, 'click', () => startRefresh(refresh));
  const revert = q<HTMLButtonElement>('#btn-archetypes-revert');
  onAsync(revert, 'click', () => revertLibrary(revert));
  // 首拉失败的「重试」（IR2-E-28）
  onAsync(q<HTMLButtonElement>('#btn-matrix-retry'), 'click', () => refreshArchetypeMatrix());
  syncMatrixButtons();
}
