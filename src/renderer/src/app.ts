export {};

let state: AppState | null = null;
let matchesCache: MatchRecord[] = [];
let matchesKey = '';
/** 战绩表展开中的对局 ts（renderMatches 重建时保留） */
const expandedMatchTs = new Set<number>();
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
/** 竞技场列表折叠：默认只渲染前 50 条，点「显示更多」后展开 */
let arenaShowAll = false;
const ARENA_LIST_LIMIT = 50;

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;

function t(key: string): string {
  return state?.i18n[key] ?? key;
}

function fmt(key: string, vars: Record<string, string | number>): string {
  let s = t(key);
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** 带前缀的枚举翻译（class.MAGE / gt.GT_RANKED / scene.HUB），缺失时显示原文 */
function tEnum(prefix: string, raw?: string): string {
  if (!raw) return t('misc.unknown');
  return state?.i18n[`${prefix}.${raw}`] ?? raw;
}

function isArenaGameType(gt?: string): boolean {
  return gt === 'GT_ARENA' || gt === 'GT_UNDERGROUND_ARENA';
}

/** 卡组名展示：竞技场/地下竞技场无名字时用模式名兜底（不改主进程存储） */
function displayDeckName(name: string | undefined | null, gameType?: string, emptyFallback = ''): string {
  const trimmed = (name ?? '').trim();
  if (trimmed) return trimmed;
  if (isArenaGameType(gameType)) return tEnum('gt', gameType);
  return emptyFallback;
}

function applyI18n(): void {
  document.title = t('app.title');
  document.querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n!);
  });
  document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-i18n-placeholder]').forEach((el) => {
    el.placeholder = t(el.dataset.i18nPlaceholder!);
  });
}

function wlOf(recs: MatchRecord[]): { w: number; l: number; total: number; rate: number } {
  const w = recs.filter((m) => m.result === 'WON').length;
  const l = recs.filter((m) => m.result === 'LOST').length;
  const total = recs.length;
  const decided = w + l;
  return { w, l, total, rate: decided ? Math.round((w / decided) * 100) : 0 };
}

function filteredMatches(): MatchRecord[] {
  const mode = ($('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const klass = ($('#match-filter-class') as HTMLSelectElement | null)?.value ?? '';
  const result = ($('#match-filter-result') as HTMLSelectElement | null)?.value ?? '';
  return matchesCache.filter((m) => {
    if (mode && m.gameType !== mode) return false;
    if (klass && m.myClass !== klass) return false;
    if (result && m.result !== result) return false;
    return true;
  });
}

function fillSelect(sel: HTMLSelectElement, options: { value: string; label: string }[], keep: string): void {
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
  const modes = [...new Set(matchesCache.map((m) => m.gameType).filter(Boolean) as string[])].sort();
  const classes = [...new Set(matchesCache.map((m) => m.myClass).filter(Boolean) as string[])].sort();
  fillSelect(
    modeSel,
    [{ value: '', label: t('matches.filter.all') }, ...modes.map((v) => ({ value: v, label: tEnum('gt', v) }))],
    modeSel.value,
  );
  fillSelect(
    classSel,
    [{ value: '', label: t('matches.filter.all') }, ...classes.map((v) => ({ value: v, label: tEnum('class', v) }))],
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
  ] as const) {
    const opt = document.createElement('option');
    opt.value = value;
    opt.textContent = t(key);
    resultSel.append(opt);
  }
  resultSel.value = cur;
}

function renderBarStats(container: HTMLElement, groups: Map<string, MatchRecord[]>, labelOf: (k: string) => string): void {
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
    fill.className = 'bar-fill';
    fill.style.width = `${rate}%`;
    track.append(fill);
    const text = document.createElement('div');
    text.className = 'bar-text';
    text.textContent = fmt('matches.barLine', { w, l, rate });
    row.append(lab, track, text);
    container.append(row);
  }
}

function renderMatchCharts(recs: MatchRecord[]): void {
  // 0 记录：整体隐藏趋势/职业图表空壳，避免只剩标题框
  const trendCard = document.querySelector('.matches-trend') as HTMLElement | null;
  const statsGrid = document.querySelector('.stats-grid') as HTMLElement | null;
  if (!recs.length) {
    if (trendCard) trendCard.style.display = 'none';
    if (statsGrid) statsGrid.style.display = 'none';
    renderBgStats(recs);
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
  renderBarStats($('#stats-by-class'), byClass, (k) => (k === '_' ? t('misc.unknown') : tEnum('class', k)));
  renderBarStats($('#stats-vs-class'), vsClass, (k) => (k === '_' ? t('misc.unknown') : tEnum('class', k)));
  renderMatchTrend(recs);
  renderBgStats(recs);
}

function isBattlegroundsMatch(m: MatchRecord): boolean {
  return m.gameType === 'GT_BATTLEGROUNDS' || m.gameType === 'GT_BATTLEGROUNDS_FRIENDLY';
}

/** 战棋总览 + 按英雄表现；无战棋局或筛到非战棋模式时隐藏 */
function renderBgStats(filtered: MatchRecord[]): void {
  const wrap = $('#matches-bg-stats') as HTMLElement | null;
  if (!wrap) return;
  const mode = ($('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const bgRecs = filtered.filter(isBattlegroundsMatch);
  const modeIsNonBg = !!mode && mode !== 'GT_BATTLEGROUNDS' && mode !== 'GT_BATTLEGROUNDS_FRIENDLY';
  if (!bgRecs.length || modeIsNonBg) {
    wrap.style.display = 'none';
    return;
  }
  wrap.style.display = '';

  const withPlace = bgRecs.filter((m) => m.bgPlace != null);
  const n = withPlace.length;
  const avgPlace = n ? withPlace.reduce((s, m) => s + (m.bgPlace ?? 0), 0) / n : 0;
  const top4 = n ? withPlace.filter((m) => (m.bgPlace ?? 99) <= 4).length : 0;
  const top1 = n ? withPlace.filter((m) => m.bgPlace === 1).length : 0;
  const pct = (a: number, b: number) => (b ? Math.round((a / b) * 100) : 0);

  const overview = $('#matches-bg-overview');
  overview.innerHTML = '';
  const stats: [string, string][] = [
    [t('matches.bgGames'), String(bgRecs.length)],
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
  const rows = [...byHero.entries()].sort((a, b) => b[1].recs.length - a[1].recs.length);
  for (const [cardId, { name, recs }] of rows) {
    const places = recs.filter((m) => m.bgPlace != null);
    const pn = places.length;
    const avg = pn ? places.reduce((s, m) => s + (m.bgPlace ?? 0), 0) / pn : 0;
    const t4 = pn ? places.filter((m) => (m.bgPlace ?? 99) <= 4).length : 0;
    const t1 = pn ? places.filter((m) => m.bgPlace === 1).length : 0;
    const tr = document.createElement('tr');
    tr.dataset.cardId = cardId;
    const mk = (text: string, num = false) => {
      const td = document.createElement('td');
      td.textContent = text;
      if (num) td.className = 'num';
      return td;
    };
    tr.append(
      mk(name),
      mk(String(recs.length), true),
      mk(pn ? avg.toFixed(1) : '—', true),
      mk(pn ? `${pct(t4, pn)}%` : '—', true),
      mk(pn ? `${pct(t1, pn)}%` : '—', true),
    );
    heroBody.append(tr);
  }
}

/** ts → YYYY-MM（本地时区） */
function monthKey(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

/** 从最新记录往回数同结果（WON/LOST）次数 */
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
function renderMatchTrend(recs: MatchRecord[]): void {
  const chart = $('#matches-trend-chart');
  const streakEl = $('#matches-streak');
  if (!chart || !streakEl) return;
  chart.innerHTML = '';

  const streak = computeStreak(recs);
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
  const months = [...byMonth.keys()].sort();
  if (!months.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    chart.append(hint);
    return;
  }

  const maxN = Math.max(...months.map((k) => byMonth.get(k)!.length), 1);
  for (const ym of months) {
    const list = byMonth.get(ym)!;
    const { rate, total } = wlOf(list);
    const col = document.createElement('div');
    col.className = 'trend-col';
    col.title = fmt('matches.monthBar', { ym, n: total, rate });

    const bar = document.createElement('div');
    bar.className = 'trend-bar';
    bar.style.height = `${Math.max(6, Math.round((list.length / maxN) * 100))}%`;

    const lossFill = document.createElement('div');
    lossFill.className = 'trend-fill loss';
    lossFill.style.flex = String(Math.max(0, 100 - rate));
    const winFill = document.createElement('div');
    winFill.className = 'trend-fill win';
    winFill.style.flex = String(rate);
    bar.append(lossFill, winFill);

    const lab = document.createElement('div');
    lab.className = 'trend-label';
    lab.textContent = ym.slice(5); // MM

    col.append(bar, lab);
    chart.append(col);
  }
}

/** 离屏 canvas 绘制 900×500 战绩分享图（深色底 + 金色描边） */
function buildShareImageDataUrl(recs: MatchRecord[]): string {
  const W = 900;
  const H = 500;
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d')!;
  const gold = '#d4af6a';
  const goldDim = '#a8874b';
  const bg = '#131120';
  const panel = '#1c1830';
  const text = '#f0e6d2';
  const muted = '#9a8f7a';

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
  ctx.font = 'bold 36px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText('HearthMate', 48, 68);

  const { w, l, total, rate } = wlOf(recs);
  let rangeText = t('share.noData');
  if (recs.length) {
    const times = recs.map((m) => m.ts).sort((a, b) => a - b);
    const fmtD = (ts: number) =>
      new Date(ts).toLocaleDateString(state?.lang ?? 'zh-CN', { year: 'numeric', month: 'short', day: 'numeric' });
    rangeText = fmt('share.range', { from: fmtD(times[0]!), to: fmtD(times[times.length - 1]!) });
  }
  ctx.fillStyle = muted;
  ctx.font = '16px "Segoe UI", "Microsoft YaHei", sans-serif';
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
  ctx.fillText(`${rate}%`, 328, 204);
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(`${w}-${l}`, 328 + ctx.measureText(`${rate}%`).width + 16, 204);

  // 分职业胜率前 5
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.byClass'), 48, 270);

  const byClass = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const k = m.myClass || '_';
    if (!byClass.has(k)) byClass.set(k, []);
    byClass.get(k)!.push(m);
  }
  const topClasses = [...byClass.entries()].sort((a, b) => b[1].length - a[1].length).slice(0, 5);
  let y = 292;
  for (const [klass, list] of topClasses) {
    const st = wlOf(list);
    const label = klass === '_' ? t('misc.unknown') : tEnum('class', klass);
    ctx.fillStyle = text;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(label, 48, y + 12);
    // 条背景
    ctx.fillStyle = '#2a2440';
    roundRect(ctx, 160, y, 280, 14, 4);
    ctx.fill();
    // 胜率填充
    if (st.rate > 0) {
      ctx.fillStyle = gold;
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

  const byMonth = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const k = monthKey(m.ts);
    if (!byMonth.has(k)) byMonth.set(k, []);
    byMonth.get(k)!.push(m);
  }
  const months = [...byMonth.keys()].sort().slice(-8);
  const maxN = Math.max(...months.map((k) => byMonth.get(k)!.length), 1);
  const barW = 28;
  const gap = 10;
  const baseX = 580;
  const baseY = 430;
  const maxH = 120;
  months.forEach((ym, i) => {
    const list = byMonth.get(ym)!;
    const st = wlOf(list);
    const h = Math.max(6, Math.round((list.length / maxN) * maxH));
    const x = baseX + i * (barW + gap);
    const barY = baseY - h;
    // 负部分（红）在下、胜部分（金）在上 —— 简化为整柱金色按胜率混合
    ctx.fillStyle = '#3a2a2a';
    roundRect(ctx, x, barY, barW, h, 3);
    ctx.fill();
    const winH = Math.round((h * st.rate) / 100);
    if (winH > 0) {
      ctx.fillStyle = gold;
      roundRect(ctx, x, baseY - winH, barW, winH, 3);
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
  const hs = state.hs;

  const setV = (id: string, text: string, cls?: string) => {
    const el = $(id);
    el.textContent = text;
    el.className = 'v' + (cls ? ` ${cls}` : '');
  };

  setV('#st-hspath', hs.hsPath ?? t('status.notFound'), hs.hsPath ? '' : 'err');
  setV('#st-logsdir', hs.logsDir ?? t('status.notFound'), hs.logsDir ? '' : 'warn');
  setV('#st-process', hs.processRunning ? t('status.running') : t('status.notRunning'), hs.processRunning ? 'ok' : '');
  setV('#st-scene', tEnum('scene', hs.scene));
  setV('#st-logconfig', hs.logConfigChanged ? t('logConfig.changed') : t('logConfig.ok'), hs.logConfigChanged ? 'warn' : 'ok');

  const db = state.cardsDb;
  if (db.status === 'ready') setV('#st-cards', fmt('cards.ready', { count: db.count, locale: db.locale }), 'ok');
  else if (db.status === 'downloading') setV('#st-cards', t('cards.downloading'), 'warn');
  else if (db.status === 'error') setV('#st-cards', fmt('cards.error', { err: db.error ?? '?' }), 'err');
  else setV('#st-cards', t('cards.idle'));

  const obsRow = $('#st-obs-row');
  if (state.settings.obsEnabled) {
    obsRow.classList.remove('hidden');
    setV(
      '#st-obs',
      hs.obsConnected ? t('status.obsConnected') : t('status.obsDisconnected'),
      hs.obsConnected ? 'ok' : 'warn',
    );
  } else {
    setV('#st-obs', t('status.obsDisabled'));
  }

  $('#btn-preview').textContent = state.settings.overlayPreview ? t('btn.overlayPreview.on') : t('btn.overlayPreview.off');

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
    if (hs.httpOverlayUrl) {
      setV('#st-http-overlay', hs.httpOverlayUrl, 'ok');
    } else {
      setV('#st-http-overlay', t('status.httpOverlay.failed'), 'err');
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
    if (hs.cloudStatsUpdatedAt) {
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
      if (typeof mr.scene === 'number') bits.push(`scene=${mr.scene}`);
      if (mr.rank) bits.push(mr.rank);
      if (typeof mr.bgRating === 'number') bits.push(`BG ${mr.bgRating}`);
      setV('#st-mem', bits.join(' · '), 'ok');
    }
  } else {
    memRow.classList.add('hidden');
  }
}

/* ---------- 卡组页 ---------- */
let hoverTimer: ReturnType<typeof setTimeout> | null = null;
let hoverCardId: string | null = null;
const mainCardPop = $('#main-card-pop');

function artLocale(): string {
  return state?.lang === 'en-US' ? 'enUS' : 'zhCN';
}

const QUALITY_GLYPH: Record<number, string> = { 1: '★', 2: '◆', 3: '✦' };

function mkDeckRow(opts: {
  cost: number;
  name: string;
  right: string;
  pct?: string;
  cardId?: string;
  rarity?: string;
  depleted?: boolean;
  premium?: number;
  /** pct 附加 class（如竞技场胜率着色） */
  pctClass?: string;
}): HTMLElement {
  const row = document.createElement('div');
  row.className = 'deck-row' + (opts.depleted ? ' depleted' : '');
  if (opts.cardId) {
    row.dataset.cardId = opts.cardId;
    row.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(opts.cardId)}.png)`;
  }
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem' + (opts.rarity ? ` r-${opts.rarity}` : '');
  gem.textContent = String(opts.cost);
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = opts.name;
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = opts.right;
  row.append(shade, gem, name, cnt);
  // 品质标识（1 金色 / 2 钻石 / 3 异画）
  const p = opts.premium ?? 0;
  if (p > 0) {
    row.classList.add(`q-${p}`);
    row.dataset.premium = String(p);
    const qm = document.createElement('div');
    qm.className = `qmark qm-${p}`;
    qm.textContent = QUALITY_GLYPH[p] ?? '★';
    qm.title = t(`quality.${p}`);
    row.append(qm);
    name.title = `${opts.name}（${t(`quality.${p}`)}）`;
  }
  const pct = document.createElement('div');
  pct.className = 'pct' + (opts.pctClass ? ` ${opts.pctClass}` : '');
  pct.textContent = opts.pct ?? '';
  row.append(pct);
  return row;
}

/* ---------- 悬停卡牌大图 ---------- */
function hideCardPop(): void {
  if (hoverTimer) {
    clearTimeout(hoverTimer);
    hoverTimer = null;
  }
  hoverCardId = null;
  mainCardPop.classList.add('hidden');
  mainCardPop.innerHTML = '';
}

function positionMainPop(anchor: HTMLElement): void {
  const ar = anchor.getBoundingClientRect();
  const popW = mainCardPop.offsetWidth || 270;
  const popH = mainCardPop.offsetHeight || 360;
  let x = ar.right + 10;
  if (x + popW > innerWidth - 8) x = ar.left - popW - 10;
  if (x < 8) x = Math.max(8, innerWidth - popW - 8);
  let y = ar.top;
  if (y + popH > innerHeight - 8) y = Math.max(8, innerHeight - popH - 8);
  if (y < 8) y = 8;
  mainCardPop.style.left = `${x}px`;
  mainCardPop.style.top = `${y}px`;
}

function fallbackText(name: string, cost: number | string): HTMLElement {
  const fb = document.createElement('div');
  fb.className = 'pop-fallback';
  fb.textContent = `${cost} ${name}`;
  return fb;
}

/** 弹窗一次最多展示的相关卡数量（弹窗不可滚动，超出部分以"还有 N 张"提示） */
const POP_REL_MAX = 16;

/** 相关卡"卡条"：卡图背景 + 法力水晶（稀有度配色）+ 卡名 */
function popRelRow(c: CardLiteVM): HTMLElement {
  const row = document.createElement('div');
  row.className = 'pop-rel-row';
  row.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(c.cardId)}.png)`;
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem' + (c.rarity ? ` r-${c.rarity}` : '');
  gem.textContent = String(c.cost);
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = c.name;
  row.append(shade, gem, name);
  return row;
}

function popRelGroup(title: string, cards: CardLiteVM[], twoCol: boolean): HTMLElement[] {
  if (cards.length === 0) return [];
  const head = document.createElement('div');
  head.className = 'pop-title';
  head.textContent = title;
  const grid = document.createElement('div');
  grid.className = 'pop-rel-grid' + (twoCol ? ' two-col' : '');
  for (const c of cards) grid.append(popRelRow(c));
  return [head, grid];
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
function unknownDeckRow(count: number): HTMLElement {
  const row = document.createElement('div');
  row.className = 'deck-row unknown';
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem';
  gem.textContent = '?';
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = t('deck.unknown');
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = `×${count}`;
  row.append(shade, gem, name, cnt);
  return row;
}

/** 对局动态关联区块：备牌区内容（ETC/千变机甲）或"受影响的牌"（神秘访客） */
function dynamicSection(det: CardDetailVM): HTMLElement | null {
  const dyn = det.dynamic;
  if (!dyn || (dyn.cards.length === 0 && !(dyn.unknownCount && dyn.unknownCount > 0))) return null;
  const wrap = document.createElement('div');
  wrap.className = 'pop-related-wrap';
  const title = dyn.kind === 'sideboard' ? t('pop.sideboard') : t('pop.affected');
  wrap.append(...popRelGroup(title, dyn.cards.slice(0, POP_REL_MAX), dyn.cards.length > 8));
  if (dyn.unknownCount && dyn.unknownCount > 0) {
    const u = document.createElement('div');
    u.className = 'pop-rel-more';
    u.textContent = fmt('pop.affectedUnknown', { n: dyn.unknownCount });
    wrap.append(u);
  }
  return wrap;
}

/** 衍生/相关卡区块：来源（母卡）与衍生物分组展示，长列表自动双列并截断 */
function relatedSection(det: CardDetailVM): HTMLElement | null {
  const parents = det.parents;
  const tokens = det.related;
  const total = parents.length + tokens.length;
  if (total === 0) return null;

  const wrap = document.createElement('div');
  wrap.className = 'pop-related-wrap';
  const twoCol = total > 8;
  const shownParents = parents.slice(0, POP_REL_MAX);
  const shownTokens = tokens.slice(0, POP_REL_MAX - shownParents.length);
  wrap.append(...popRelGroup(t('pop.sources'), shownParents, twoCol));
  const tokenTitle = tokens.length > 1 ? `${t('pop.related')} ×${tokens.length}` : t('pop.related');
  wrap.append(...popRelGroup(tokenTitle, shownTokens, twoCol));
  const hidden = total - shownParents.length - shownTokens.length;
  if (hidden > 0) {
    const more = document.createElement('div');
    more.className = 'pop-rel-more';
    more.textContent = fmt('pop.more', { n: hidden });
    wrap.append(more);
  }
  return wrap;
}

async function showCardPop(cardId: string, anchor: HTMLElement): Promise<void> {
  hoverCardId = cardId;
  const rowName = anchor.querySelector('.name')?.textContent ?? cardId;
  const rowCost = anchor.querySelector('.gem')?.textContent ?? '?';
  const premium = parseInt(anchor.dataset.premium ?? '0', 10) || 0;

  mainCardPop.innerHTML = '';
  const art = document.createElement('div');
  art.className = 'pop-art' + (premium > 0 ? ` pq-${premium}` : '');
  const img = document.createElement('img');
  img.src = `https://art.hearthstonejson.com/v1/render/latest/${artLocale()}/256x/${encodeURIComponent(cardId)}.png`;
  img.alt = rowName;
  img.onerror = () => {
    art.innerHTML = '';
    art.append(fallbackText(rowName, rowCost));
  };
  art.append(img);
  mainCardPop.append(art);
  if (premium > 0) {
    const q = document.createElement('div');
    q.className = `pop-quality qm-${premium}`;
    q.textContent = `${QUALITY_GLYPH[premium] ?? '★'} ${t(`quality.${premium}`)}`;
    mainCardPop.append(q);
  }
  mainCardPop.classList.remove('hidden');
  positionMainPop(anchor);

  const det = await window.api.getCardDetails(cardId, premium);
  if (hoverCardId !== cardId) return;
  // 金色卡：官网提供金色卡图时替换
  if (premium === 1 && det.goldImage) img.src = det.goldImage;

  const name = det.card?.name ?? rowName;
  const cost = det.card?.cost ?? rowCost;
  img.onerror = () => {
    art.innerHTML = '';
    art.append(fallbackText(name, cost));
  };
  img.alt = name;

  mainCardPop.querySelector('.pop-related-wrap')?.remove();
  const rel = relatedSection(det);
  if (rel) mainCardPop.append(rel);
  const dyn = dynamicSection(det);
  if (dyn) mainCardPop.append(dyn);
  positionMainPop(anchor);
}

function bindDeckHover(): void {
  const list = $('#deck-cards');
  list.addEventListener('mouseover', (e) => {
    const row = (e.target as HTMLElement).closest('[data-card-id]') as HTMLElement | null;
    if (!row || !list.contains(row)) return;
    const from = e.relatedTarget as HTMLElement | null;
    if (from && row.contains(from)) return;
    const cardId = row.dataset.cardId!;
    if (hoverTimer) clearTimeout(hoverTimer);
    hoverTimer = setTimeout(() => {
      void showCardPop(cardId, row);
    }, 250);
  });
  list.addEventListener('mouseout', (e) => {
    const row = (e.target as HTMLElement).closest('[data-card-id]') as HTMLElement | null;
    if (!row || !list.contains(row)) return;
    const to = e.relatedTarget as HTMLElement | null;
    if (to && row.contains(to)) return;
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
    if (!to?.closest?.('[data-card-id]')) hideCardPop();
  });
  list.addEventListener('scroll', () => hideCardPop(), { passive: true });
  document.getElementById('content')?.addEventListener('scroll', () => hideCardPop(), { passive: true });
}

function renderDeck(): void {
  if (!state) return;
  hideCardPop();
  const meta = $('#deck-meta');
  const list = $('#deck-cards');
  list.innerHTML = '';
  const deck = state.deck;
  if (!deck) {
    meta.textContent = t('deck.none');
    return;
  }
  const sourceLabel = deck.source === 'manual' ? t('deck.source.manual') : t('deck.source.auto');
  meta.innerHTML = '';
  const nameB = document.createElement('b');
  nameB.textContent = displayDeckName(deck.name, state.game.gameType, t('overlay.myDeck'));
  const rest = document.createElement('span');
  const inGame = state.game.inGame || !!state.game.result;
  const metaParts = [sourceLabel];
  if (inGame) {
    // 对局中：显示实时剩余与手牌
    metaParts.push(fmt('deck.remaining', { n: deck.totalRemaining }), fmt('deck.hand', { n: deck.handSize }));
  } else {
    // 非对局：显示卡组总张数
    metaParts.push(fmt('deck.cards', { n: deck.cards.reduce((s, c) => s + c.initial, 0) }));
  }

  // 有卡组码时追加尘成本与 DK 符文（模块级缓存，避免每次 render 重复 IPC）
  const code = deck.code;
  if (code) {
    if (deckAnalysisCache.has(code)) {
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
    } else {
      void window.api.analyzeDeck(code).then((a) => {
        deckAnalysisCache.set(code, a);
        if (state?.deck?.code === code) renderDeck();
      });
    }
  }

  rest.textContent = `　${metaParts.join(' · ')}`;
  meta.append(nameB, rest);

  const total = deck.cards.reduce((s, c) => s + c.remaining, 0);
  for (const c of deck.cards) {
    const pct = c.remaining > 0 && total > 0 && state.game.inGame ? `${Math.round((c.remaining / total) * 100)}%` : '';
    list.append(
      mkDeckRow({
        cost: c.cost,
        name: c.name,
        right: `×${c.remaining}`,
        pct,
        cardId: c.cardId,
        rarity: c.rarity,
        depleted: c.remaining === 0,
        premium: c.premium,
      }),
    );
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'deck-sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    list.append(sep);
    for (const c of g.cards) {
      list.append(mkDeckRow({ cost: c.cost, name: c.name, right: `×${c.remaining}`, cardId: c.cardId, rarity: c.rarity }));
    }
  }
  if (deck.createdCards.length || deck.unknownCount > 0) {
    const sep = document.createElement('div');
    sep.className = 'deck-sep';
    sep.textContent = t('overlay.created');
    list.append(sep);
    for (const c of deck.createdCards) {
      list.append(mkDeckRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
    }
    if (deck.unknownCount > 0) list.append(unknownDeckRow(deck.unknownCount));
  }
}

/* ---------- 卡组库 ---------- */
function deckRecordText(code: string): string {
  const recs = matchesCache.filter((m) => m.deckCode === code);
  if (!recs.length) return t('decklib.noRecord');
  const { w, l, rate } = wlOf(recs);
  return fmt('decklib.record', { w, l, rate });
}

function setDeckLibMsg(ok: boolean, text: string): void {
  const msg = $('#decklib-msg');
  msg.textContent = text;
  msg.className = ok ? 'ok' : 'err';
}

/** 迷你法力曲线柱图 */
function mkCurveChart(curve: number[]): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'deck-analysis-curve';
  const title = document.createElement('div');
  title.className = 'deck-analysis-label';
  title.textContent = t('analysis.curve');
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
    bar.style.height = `${Math.round((curve[i] / max) * 100)}%`;
    bar.title = `${i === 7 ? '7+' : i}: ${curve[i]}`;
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
    btnUse.className = 'btn primary';
    btnUse.textContent = t('decklib.use');
    btnUse.addEventListener('click', async () => {
      const res = await window.api.importDeck(d.code);
      setDeckLibMsg(res.ok, res.ok ? t('decklib.used') : t('deck.import.err'));
    });

    const btnCopy = document.createElement('button');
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
        const a = await window.api.analyzeDeck(d.code);
        deckAnalysisCache.set(d.code, a);
      }
      renderDeckLib();
    });

    const btnEdit = document.createElement('button');
    btnEdit.className = 'btn';
    btnEdit.textContent = t('decklib.edit');
    btnEdit.addEventListener('click', () => {
      editingDeckId = editingDeckId === d.id ? null : d.id;
      renderDeckLib();
    });

    const btnDel = document.createElement('button');
    btnDel.className = 'btn';
    btnDel.textContent = t('decklib.delete');
    btnDel.addEventListener('click', async () => {
      if (!confirm(t('decklib.deleteConfirm'))) return;
      await window.api.deckLibDelete(d.id);
      if (editingDeckId === d.id) editingDeckId = null;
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

      const labName = document.createElement('label');
      labName.textContent = t('decklib.editName');
      const inpName = document.createElement('input');
      inpName.type = 'text';
      inpName.value = d.name;

      const labTags = document.createElement('label');
      labTags.textContent = t('decklib.tags');
      const inpTags = document.createElement('input');
      inpTags.type = 'text';
      inpTags.value = d.tags.join(', ');

      const labNotes = document.createElement('label');
      labNotes.textContent = t('decklib.notes');
      const inpNotes = document.createElement('textarea');
      inpNotes.rows = 2;
      inpNotes.value = d.notes;

      const saveBtn = document.createElement('button');
      saveBtn.className = 'btn primary';
      saveBtn.textContent = t('decklib.save');
      saveBtn.addEventListener('click', async () => {
        const tags = inpTags.value
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter(Boolean);
        await window.api.deckLibUpdate({
          id: d.id,
          patch: { name: inpName.value.trim() || d.name, tags, notes: inpNotes.value },
        });
        editingDeckId = null;
        await reloadDeckLib();
      });

      form.append(labName, inpName, labTags, inpTags, labNotes, inpNotes, saveBtn);
      body.append(form);
    }

    item.append(bar, body);
    list.append(item);
  }
}

async function reloadDeckLib(): Promise<void> {
  deckLibCache = await window.api.deckLibList();
  deckLibLoaded = true;
  renderDeckLib();
}

/* ---------- 战绩页 ---------- */
const MATCH_COL_COUNT = 7;

/** 出牌列表；旧记录无数据时显示占位 */
function renderPlayedList(cards: { cardId: string; name: string; count: number }[] | undefined): HTMLElement {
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
    li.textContent = `${c.name} ×${c.count}`;
    ul.append(li);
  }
  return ul;
}

function renderMatchDetailRow(m: MatchRecord): HTMLTableRowElement {
  const tr = document.createElement('tr');
  tr.className = 'match-detail-row';
  tr.dataset.ts = String(m.ts);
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
  ta.addEventListener('blur', () => {
    void (async () => {
      const ok = await window.api.setMatchNote(m.ts, ta.value);
      if (!ok) return;
      const rec = matchesCache.find((r) => r.ts === m.ts);
      if (rec) rec.note = ta.value;
      hint.textContent = t('matches.noteSaved');
      window.setTimeout(() => {
        if (hint.textContent === t('matches.noteSaved')) hint.textContent = '';
      }, 1600);
      // 同步摘要行的笔记标记
      const summary = document.querySelector(`tr.match-row[data-ts="${m.ts}"]`);
      const mark = summary?.querySelector('.match-note-mark');
      const has = !!ta.value.trim();
      summary?.classList.toggle('has-note', has);
      if (mark) (mark as HTMLElement).style.display = has ? '' : 'none';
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
  refreshMatchFilters();
  const body = $('#matches-body');
  body.innerHTML = '';
  const empty = $('#matches-empty');
  const wr = $('#winrate');
  const filtered = filteredMatches();
  const recs = [...filtered].reverse();
  empty.style.display = recs.length ? 'none' : '';

  const won = filtered.filter((m) => m.result === 'WON').length;
  const total = filtered.length;
  wr.textContent = total ? fmt('matches.winrate', { rate: Math.round((won / total) * 100), won, total }) : '';
  renderMatchCharts(filtered);

  for (const m of recs.slice(0, 200)) {
    const tr = document.createElement('tr');
    tr.className = 'match-row';
    tr.dataset.ts = String(m.ts);
    const hasNote = !!(m.note && m.note.trim());
    if (hasNote) tr.classList.add('has-note');
    if (expandedMatchTs.has(m.ts)) tr.classList.add('expanded');

    const isBg = isBattlegroundsMatch(m);
    const resultText =
      isBg && m.bgPlace != null ? fmt('matches.bgPlace', { n: m.bgPlace }) : tEnum('result', m.result);
    const resultCls =
      m.result === 'WON' ? 'win' : m.result === 'LOST' ? 'loss' : '';
    const oppText = isBg
      ? t('matches.bgLobby')
      : `${tEnum('class', m.oppClass)}${m.oppName ? ` (${m.oppName.split('#')[0]})` : ''}`;

    const cells: [string, string?][] = [
      [new Date(m.ts).toLocaleString(state.lang, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })],
      [tEnum('gt', m.gameType)],
      [tEnum('class', m.myClass)],
      [oppText],
      [resultText, resultCls],
      [String(m.turns)],
      [m.durationSec ? `${Math.floor(m.durationSec / 60)}:${String(m.durationSec % 60).padStart(2, '0')}` : '—'],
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
      if (cls) td.className = cls;
      tr.append(td);
    });

    tr.addEventListener('click', () => {
      if (expandedMatchTs.has(m.ts)) expandedMatchTs.delete(m.ts);
      else expandedMatchTs.add(m.ts);
      renderMatches();
    });
    body.append(tr);

    if (expandedMatchTs.has(m.ts)) {
      body.append(renderMatchDetailRow(m));
    }
  }
}

async function maybeRefetchMatches(): Promise<void> {
  if (!state) return;
  const key = `${state.game.inGame}|${state.game.result ?? ''}`;
  if (key === matchesKey) return;
  matchesKey = key;
  matchesCache = await window.api.getMatches();
  renderMatches();
  if (deckLibLoaded) renderDeckLib();
  void maybeRefetchArena(true);
}

/* ---------- 竞技场页 ---------- */
function renderArena(): void {
  if (!state) return;
  const list = $('#arena-list');
  const empty = $('#arena-empty');
  list.innerHTML = '';
  empty.style.display = arenaCache.length ? 'none' : '';

  // 列表很长时默认只渲染前 N 条，减轻 DOM 压力
  const runs =
    arenaShowAll || arenaCache.length <= ARENA_LIST_LIMIT
      ? arenaCache
      : arenaCache.slice(0, ARENA_LIST_LIMIT);

  for (const run of runs) {
    const card = document.createElement('div');
    card.className = 'card arena-run';

    const head = document.createElement('div');
    head.className = 'arena-run-head';
    const time = document.createElement('div');
    time.className = 'arena-run-time';
    time.textContent = new Date(run.startTs).toLocaleString(state.lang, {
      month: 'numeric',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
    const hero = document.createElement('div');
    hero.className = 'arena-run-hero';
    hero.textContent = run.heroName || run.heroCardId || t('arena.hero');
    const rec = document.createElement('div');
    rec.className = 'arena-run-record';
    rec.textContent = fmt('arena.record', { w: run.wins, l: run.losses });
    if (!run.done) {
      const badge = document.createElement('span');
      badge.className = 'arena-run-badge';
      badge.textContent = t('arena.inProgress');
      head.append(time, hero, rec, badge);
    } else {
      head.append(time, hero, rec);
    }
    card.append(head);

    const picksTitle = document.createElement('div');
    picksTitle.className = 'arena-picks-title';
    picksTitle.textContent = fmt('arena.picks', { n: run.picks.length });
    card.append(picksTitle);

    const picks = document.createElement('div');
    picks.className = 'deck-list arena-picks';
    for (const p of run.picks) {
      let pctClass = '';
      let pct = '';
      if (p.wr != null && Number.isFinite(p.wr)) {
        pct = fmt('cloud.wr', { n: p.wr.toFixed(0) });
        if (p.wr >= 53) pctClass = 'wr-high';
        else if (p.wr <= 47) pctClass = 'wr-low';
      }
      picks.append(
        mkDeckRow({
          cost: p.cost,
          name: p.name || p.cardId,
          right: '',
          pct,
          pctClass,
          cardId: p.cardId,
        }),
      );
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
}

async function maybeRefetchArena(force = false): Promise<void> {
  if (!state) return;
  const key = `${state.game.inGame}|${state.game.result ?? ''}|${matchesCache.length}`;
  if (!force && key === arenaKey && arenaLoaded) return;
  arenaKey = key;
  arenaCache = await window.api.getArenaRuns();
  arenaLoaded = true;
  renderArena();
}

/* ---------- 设置页 ---------- */
function renderSettings(): void {
  if (!state) return;
  const s = state.settings;
  const setIfIdle = (el: HTMLInputElement | HTMLSelectElement, value: string) => {
    if (document.activeElement !== el) el.value = value;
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
  ($('#set-show-grave') as HTMLInputElement).checked = s.showGrave;
  ($('#set-show-timer') as HTMLInputElement).checked = s.showTimer;
  ($('#set-show-oppdeckguess') as HTMLInputElement).checked = s.showOppDeckGuess;
  ($('#set-show-effects') as HTMLInputElement).checked = s.showEffects;
  ($('#set-show-bg') as HTMLInputElement).checked = s.showBgPanel;
  ($('#set-show-bgsim') as HTMLInputElement).checked = s.showBgSim !== false;
  ($('#set-notify-turn') as HTMLInputElement).checked = s.notifyTurnFlash;
  ($('#set-turn-sound') as HTMLInputElement).checked = s.turnSound;
  setIfIdle($('#set-turn-volume') as HTMLInputElement, String(s.turnSoundVolume ?? 0.5));
  $('#set-turn-volume-v').textContent = `${Math.round((s.turnSoundVolume ?? 0.5) * 100)}%`;
  ($('#set-tray') as HTMLInputElement).checked = s.minimizeToTray;
  ($('#set-autolaunch') as HTMLInputElement).checked = s.autoLaunch;
  ($('#set-clipboard') as HTMLInputElement).checked = s.clipboardWatch;
  ($('#set-updates') as HTMLInputElement).checked = s.checkUpdates;
  ($('#set-obs-enabled') as HTMLInputElement).checked = s.obsEnabled;
  ($('#set-twitch') as HTMLInputElement).checked = !!s.twitchEnabled;
  ($('#set-http-overlay') as HTMLInputElement).checked = !!s.httpOverlayEnabled;
  ($('#set-cloud-stats') as HTMLInputElement).checked = !!s.cloudStatsEnabled;
  ($('#set-memory-reader') as HTMLInputElement).checked = !!s.memoryReaderEnabled;
  setIfIdle($('#set-hotkey') as HTMLInputElement, s.hotkeyToggleOverlay);
  setIfIdle($('#set-scale') as HTMLInputElement, String(s.overlayScale));
  setIfIdle($('#set-opacity') as HTMLInputElement, String(s.overlayOpacity));
  setIfIdle($('#set-font-scale') as HTMLInputElement, String(s.overlayFontScale));
  setIfIdle($('#set-hspath') as HTMLInputElement, s.hsPath);
  setIfIdle($('#set-obs-url') as HTMLInputElement, s.obsUrl);
  setIfIdle($('#set-obs-password') as HTMLInputElement, s.obsPassword);
  setIfIdle($('#set-twitch-channel') as HTMLInputElement, s.twitchChannel ?? '');
  setIfIdle($('#set-twitch-oauth') as HTMLInputElement, s.twitchOauth ?? '');
  setIfIdle($('#set-http-overlay-port') as HTMLInputElement, String(s.httpOverlayPort ?? 9666));
  $('#set-scale-v').textContent = `${Math.round(s.overlayScale * 100)}%`;
  $('#set-opacity-v').textContent = `${Math.round(s.overlayOpacity * 100)}%`;
  $('#set-font-scale-v').textContent = `${Math.round(s.overlayFontScale * 100)}%`;
  const urlEl = $('#set-http-overlay-url');
  if (s.httpOverlayEnabled && state.hs.httpOverlayUrl) {
    urlEl.textContent = state.hs.httpOverlayUrl;
    urlEl.className = 'v ok';
  } else if (s.httpOverlayEnabled) {
    urlEl.textContent = t('status.httpOverlay.failed');
    urlEl.className = 'v err';
  } else {
    urlEl.textContent = '—';
    urlEl.className = 'v';
  }
}

function render(): void {
  applyI18n();
  renderStatus();
  renderDeck();
  renderSettings();
  renderMatches();
  if (deckLibLoaded) renderDeckLib();
  if (arenaLoaded) renderArena();
  void maybeRefetchMatches();
}

function bindEvents(): void {
  document.querySelectorAll<HTMLButtonElement>('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
      document.querySelectorAll('.tab').forEach((s) => s.classList.remove('active'));
      btn.classList.add('active');
      $(`#tab-${btn.dataset.tab}`).classList.add('active');
      if (btn.dataset.tab === 'decklib' && !deckLibLoaded) void reloadDeckLib();
      if (btn.dataset.tab === 'arena') void maybeRefetchArena(true);
    });
  });

  $('#btn-preview').addEventListener('click', () => {
    void window.api.setSetting({ overlayPreview: !state?.settings.overlayPreview });
  });
  $('#btn-refresh-cards').addEventListener('click', () => void window.api.refreshCards());
  $('#btn-open-logs').addEventListener('click', () => void window.api.openLogsDir());

  $('#btn-import').addEventListener('click', async () => {
    const ta = $('#deck-import') as HTMLTextAreaElement;
    const res = await window.api.importDeck(ta.value);
    const msg = $('#import-msg');
    msg.textContent = res.ok ? t('deck.import.ok') : t('deck.import.err');
    msg.className = res.ok ? 'ok' : 'err';
    if (res.ok) ta.value = '';
  });
  $('#btn-clear-manual').addEventListener('click', () => void window.api.clearDeck());

  $('#btn-import-opp').addEventListener('click', async () => {
    const ta = $('#opp-deck-import') as HTMLTextAreaElement;
    const res = await window.api.importOppDeck(ta.value);
    const msg = $('#opp-import-msg');
    msg.textContent = res.ok ? t('oppdeck.ok') : t('oppdeck.err');
    msg.className = res.ok ? 'ok' : 'err';
    if (res.ok) ta.value = '';
  });
  $('#btn-clear-opp').addEventListener('click', () => void window.api.clearOppDeck());

  $('#btn-decklib-add').addEventListener('click', async () => {
    const name = ($('#decklib-name') as HTMLInputElement).value.trim();
    const code = ($('#decklib-code') as HTMLTextAreaElement).value;
    const res = await window.api.deckLibSave({ name, code });
    if (res.ok) {
      ($('#decklib-name') as HTMLInputElement).value = '';
      ($('#decklib-code') as HTMLTextAreaElement).value = '';
      setDeckLibMsg(true, t('decklib.saved'));
      await reloadDeckLib();
    } else {
      const errKey = res.error === 'badcode' ? 'decklib.err.badcode' : 'decklib.err';
      setDeckLibMsg(false, t(errKey));
    }
  });

  $('#btn-decklib-save-current').addEventListener('click', async () => {
    const res = await window.api.deckLibSaveCurrent();
    if (res.ok) {
      setDeckLibMsg(true, t('decklib.saved'));
      await reloadDeckLib();
    } else {
      const errKey = res.error === 'nodeck' ? 'decklib.err.nodeck' : 'decklib.err';
      setDeckLibMsg(false, t(errKey));
    }
  });

  for (const id of ['#match-filter-mode', '#match-filter-class', '#match-filter-result']) {
    $(id).addEventListener('change', () => renderMatches());
  }

  const setIoMsg = (ok: boolean, text: string) => {
    const msg = $('#matches-io-msg');
    msg.textContent = text;
    msg.className = ok ? 'hint ok' : 'hint';
  };

  $('#btn-export-csv').addEventListener('click', async () => {
    const res = await window.api.exportMatchesCsv();
    if (res.ok && res.path) setIoMsg(true, fmt('matches.export.ok', { path: res.path }));
    else setIoMsg(false, t('matches.export.cancel'));
  });

  $('#btn-backup').addEventListener('click', async () => {
    const res = await window.api.backupData();
    if (res.ok && res.copied.length) setIoMsg(true, fmt('matches.backup.ok', { files: res.copied.join(', ') }));
    else if (res.ok) setIoMsg(false, t('matches.backup.empty'));
    else setIoMsg(false, t('matches.backup.cancel'));
  });

  $('#btn-share-image').addEventListener('click', async () => {
    try {
      const dataURL = buildShareImageDataUrl(filteredMatches());
      const res = await window.api.saveShareImage(dataURL);
      if (res.ok && res.path) setIoMsg(true, fmt('matches.share.ok', { path: res.path }));
      else if (res.error === 'cancel') setIoMsg(false, t('matches.share.cancel'));
      else setIoMsg(false, t('matches.share.err'));
    } catch {
      setIoMsg(false, t('matches.share.err'));
    }
  });

  ($('#set-lang') as HTMLSelectElement).addEventListener('change', (e) => {
    void window.api.setLang((e.target as HTMLSelectElement).value);
  });
  const bindCheck = (id: string, key: keyof AppSettings) => {
    ($(id) as HTMLInputElement).addEventListener('change', (e) => {
      void window.api.setSetting({ [key]: (e.target as HTMLInputElement).checked });
    });
  };
  bindCheck('#set-overlay', 'overlayEnabled');
  bindCheck('#set-extra-windows', 'extraWindows');
  bindCheck('#set-showopp', 'showOpponentPanel');
  bindCheck('#set-autodetect', 'autoDetectDeck');
  bindCheck('#set-clickthrough', 'clickThroughLocked');
  bindCheck('#set-show-secrets', 'showSecrets');
  bindCheck('#set-show-opphand', 'showOppHand');
  bindCheck('#set-show-handmarks', 'showOppHandMarks');
  bindCheck('#set-show-counters', 'showCounters');
  bindCheck('#set-show-grave', 'showGrave');
  bindCheck('#set-show-timer', 'showTimer');
  bindCheck('#set-show-oppdeckguess', 'showOppDeckGuess');
  bindCheck('#set-show-effects', 'showEffects');
  bindCheck('#set-show-bg', 'showBgPanel');
  bindCheck('#set-show-bgsim', 'showBgSim');
  bindCheck('#set-notify-turn', 'notifyTurnFlash');
  bindCheck('#set-turn-sound', 'turnSound');
  ($('#set-turn-volume') as HTMLInputElement).addEventListener('input', (e) => {
    void window.api.setSetting({ turnSoundVolume: parseFloat((e.target as HTMLInputElement).value) });
  });
  bindCheck('#set-tray', 'minimizeToTray');
  bindCheck('#set-autolaunch', 'autoLaunch');
  bindCheck('#set-clipboard', 'clipboardWatch');
  bindCheck('#set-updates', 'checkUpdates');
  bindCheck('#set-obs-enabled', 'obsEnabled');
  bindCheck('#set-twitch', 'twitchEnabled');
  bindCheck('#set-http-overlay', 'httpOverlayEnabled');
  bindCheck('#set-cloud-stats', 'cloudStatsEnabled');
  bindCheck('#set-memory-reader', 'memoryReaderEnabled');

  ($('#set-hotkey') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ hotkeyToggleOverlay: (e.target as HTMLInputElement).value.trim() });
  });

  ($('#set-scale') as HTMLInputElement).addEventListener('input', (e) => {
    void window.api.setSetting({ overlayScale: parseFloat((e.target as HTMLInputElement).value) });
  });
  ($('#set-opacity') as HTMLInputElement).addEventListener('input', (e) => {
    void window.api.setSetting({ overlayOpacity: parseFloat((e.target as HTMLInputElement).value) });
  });
  ($('#set-font-scale') as HTMLInputElement).addEventListener('input', (e) => {
    void window.api.setSetting({ overlayFontScale: parseFloat((e.target as HTMLInputElement).value) });
  });
  ($('#set-hspath') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ hsPath: (e.target as HTMLInputElement).value.trim() });
  });
  ($('#set-obs-url') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ obsUrl: (e.target as HTMLInputElement).value.trim() });
  });
  ($('#set-obs-password') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ obsPassword: (e.target as HTMLInputElement).value });
  });
  ($('#set-twitch-channel') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ twitchChannel: (e.target as HTMLInputElement).value.trim() });
  });
  ($('#set-twitch-oauth') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ twitchOauth: (e.target as HTMLInputElement).value.trim() });
  });
  ($('#set-http-overlay-port') as HTMLInputElement).addEventListener('change', (e) => {
    const n = parseInt((e.target as HTMLInputElement).value, 10);
    void window.api.setSetting({ httpOverlayPort: Number.isFinite(n) ? n : 9666 });
  });

  $('#btn-reset-overlay').addEventListener('click', () => {
    void window.api.setSetting({
      overlayPosDeck: { x: -1, y: -1 },
      overlayPosOpp: { x: -1, y: -1 },
      overlayPosBg: { x: -1, y: -1 },
      overlayPosHandMarks: { x: -1, y: -1 },
      overlaySizeDeck: { w: 280, h: -1 },
      overlaySizeOpp: { w: 280, h: -1 },
    });
  });

  bindDeckHover();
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
  state = await window.api.getState();
  bindEvents();
  render();
  matchesCache = await window.api.getMatches();
  renderMatches();
  window.api.onState((s) => {
    state = s;
    render();
  });
  window.api.onClipboardDeck((code) => {
    showClipboardBanner(code);
  });
  $('#clipboard-import').addEventListener('click', async () => {
    if (!pendingClipboardCode) return;
    const code = pendingClipboardCode;
    hideClipboardBanner();
    await window.api.importDeck(code);
  });
  $('#clipboard-dismiss').addEventListener('click', () => hideClipboardBanner());
}

void main();
