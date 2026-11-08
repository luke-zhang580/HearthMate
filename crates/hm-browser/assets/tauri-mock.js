/*
 * HearthMate 渲染层（hm-ui 主窗与 WASM 悬浮层）的 Tauri 宿主替身（hm-browser 起真实 Chromium 时经 CDP
 * `Page.addScriptToEvaluateOnNewDocument` 注入，早于页面的任何脚本执行）。
 *
 * 用途：IR-E2-08-r1（独立审阅 raw/E2.md）——主窗 217 个用例里跑层叠 / 布局的为 0
 * （`src/test/fixtures/dom.ts` 的 happy-dom 从不加载 CSS），层叠类回归（模态框不居中、
 * 结论条溢出、表头 sticky 失效、条形数值列不右对齐、页头横向溢出）全绿门禁下也能合入。
 * 本文件配合 hm-browser（crates/hm-browser，原 harness.mjs 的 Rust 移植）起真实浏览器加载**已构建**的渲染层（`dist/tauri`），只替身
 * Tauri 的 IPC 面，CSS 层叠与字体度量全部走真实渲染，不是 happy-dom 近似。
 *
 * 移植自审阅期间的一次性截图工具（同构，非逐字复制）：
 * 审阅归档里截图工具目录下的 `hm-review-shots/D2/mock/tauri-mock.js`（仓库外，IR-H / IR-E2 等条目的复现证据用的
 * 就是那份脚本）。相对原版删掉了对审阅专用卡表服务（`/__mock/data/cards-<locale>.json`）
 * 的 fetch 依赖：本仓库自己的冒烟场景不需要真实卡库，`window.__HM_SCENARIO__.cardsTable`
 * 留空即可，`search_cards` / `decode_deck` / `get_card_details` 在空表下也不会抛错。
 *
 * 前置：window.__HM_SCENARIO__ = { label, state, matches, archived, deckLib, analyses,
 *        arenaRuns, aboutInfo, exportPath, settingsUiSchema, noChannel, fail: {cmd: 'reject'|value},
 *        script: {cmd: [{ms, hold, fail, reply}, …]} }（script 见 invoke 前的「按调用排队的脚本」）
 * r13 w3-switch：同一份替身也驱动 WASM 主窗（hm-ui 的 bridge.rs 同一套命令名 / 具名参数）。状态流同真宿主走
 * core.Channel（subscribe_state_stream，见下方「状态流 Channel」）；场景给 noChannel: true 时不提供 Channel，
 * hm-ui 回落三个事件。hm-ui 按契约类型严格解码回包，所以回包要合契约形状（如 coinPlay 只认 coin / play）；
 * 宿主恒给的字段这里也要给（hm-ui 不再替缺字段兜底），战绩摘要连同宿主附上的各项展示投影见 summary()。
 * 实现 hm-ui `bridge.rs` 用到的最小面（原 TS 渲染层 api.ts 已随 r15 删除）：
 *   window.__TAURI__.core.invoke / convertFileSrc / Channel、event.listen、webviewWindow.getCurrentWebviewWindow
 *   window.__TAURI_INTERNALS__.metadata.currentWebview.label
 * 命令名 = 通道名 kebab → snake（ipcCommandName），参数 = IPC_ARG_NAMES 的具名对象
 * （见 crates/hm-app/src/ipc/mod.rs 头注释、crates/hm-ui/src/bridge.rs）。
 *
 * 调试钩子：window.__HM_CALLS__（调用记录）、window.__HM_MOCK__.emit / pushState / patchState，
 * 竞态控制：window.__HM_SCRIPT__（按调用排队的回包脚本）/ __HM_HELD__ / __HM_RELEASE__(cmd, n)。
 */
(() => {
  'use strict';
  const SC = window.__HM_SCENARIO__ || {};
  const label = SC.label || 'main';
  // 备份占用上限的 mock 清单（get_backup_usage / delete_backups 共用；新的在前）
  let mockBackupUsage = null;
  function backupUsage() {
    if (!mockBackupUsage) {
      const GB = 1024 * 1024 * 1024;
      const packages = [
        { name: 'hearthmate-backup-20261011-090000', kind: 'manual', bytes: 300 * 1024 * 1024, createdAt: '2026-10-11T09:00:00.000Z' },
        { name: 'hearthmate-backup-20261010-180000-pre-restore', kind: 'preRestore', bytes: 200 * 1024 * 1024, createdAt: '2026-10-10T18:00:00.000Z' },
        { name: 'hearthmate-backup-20261009-120000-pre-clear', kind: 'preClear', bytes: 100 * 1024 * 1024, createdAt: '2026-10-09T12:00:00.000Z' },
      ];
      const totalBytes = packages.reduce((sum, p) => sum + p.bytes, 0);
      mockBackupUsage = SC.backupUsage
        ? JSON.parse(JSON.stringify(SC.backupUsage))
        : { totalBytes, capBytes: 2 * GB, overCap: false, packages };
    }
    return JSON.parse(JSON.stringify(mockBackupUsage));
  }
  const origin = location.origin;
  const calls = [];
  const rlog = [];
  const unhandled = [];
  window.__HM_CALLS__ = calls;
  window.__HM_RLOG__ = rlog;
  window.__HM_UNHANDLED__ = unhandled;

  const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
  let state = SC.state;
  const listeners = [];
  let listenerSeq = 1;

  /* ───────── 状态流 Channel（H-55）：真宿主的每窗都经 subscribe_state_stream 收帧，冒烟走同一条路 ─────────
     一条消息 = 1 字节流标签 + 与事件载荷逐字节相同的 UTF-8 JSON（hm-contract `encode_stream_message`，
     STATE_STREAM_FORMAT = 1）。同一扇窗再订阅就替换旧订阅（真宿主按窗口 label 替换）。投递是同步的，
     与事件回落同时序：场景推帧后当场就能量 DOM。 */
  const STREAM_TAGS = { i18n: 0x69, 'state-shard': 0x68, state: 0x73 };
  const utf8 = new TextEncoder();
  let channelSeq = 1;
  let stream = null;
  class Channel {
    constructor() {
      this.id = channelSeq++;
      this.onmessage = () => {};
    }
    toJSON() {
      return `__CHANNEL__:${this.id}`;
    }
  }
  function streamPush(event, payload) {
    const tag = STREAM_TAGS[event];
    if (!stream || tag === undefined) return;
    const body = utf8.encode(JSON.stringify(payload));
    const msg = new Uint8Array(body.length + 1);
    msg[0] = tag;
    msg.set(body, 1);
    try {
      stream.channel.onmessage(msg.buffer);
    } catch (err) {
      unhandled.push(`channel ${event}: ${err && err.stack ? err.stack : err}`);
    }
  }

  function emit(event, payload) {
    // 宿主的状态 = 最后广播的那一帧（A10-W-25 定位，10-10）：场景经 __HM_MOCK__.emit 推的整帧也要成为替身的现状，
    // 否则替身处理 set_setting 时把补丁合进开局那份旧状态、用旧序号回显，hm-ui 按序号丢弃（state.rs「seq ≥ last_seq
    // 才收」），等不到位置回显、之后以该旧帧为底稿的推帧也一并被丢。真宿主的 seq 单调递增，不会这样。
    if (event === 'state' && payload && typeof payload === 'object' && (payload.seq || 0) >= (state.seq || 0)) {
      state = clone(payload);
    }
    streamPush(event, payload);
    for (const l of listeners.slice()) {
      if (l.event !== event) continue;
      if (l.target && l.target.kind === 'WebviewWindow' && l.target.label !== label) continue;
      try {
        l.handler({ event, id: l.id, payload: clone(payload) });
      } catch (err) {
        unhandled.push(`listener ${event}: ${err && err.stack ? err.stack : err}`);
      }
    }
  }

  function pushState() {
    state = { ...state, seq: (state.seq || 0) + 1 };
    emit('state', state);
  }

  /* 宿主推一帧只改几个顶层字段的新状态（seq 递增）：如推战绩修订 `patchState({ matchesRevision: 43 })`。 */
  function patchState(patch) {
    state = { ...state, ...(patch || {}) };
    pushState();
    return state.seq;
  }

  window.__HM_MOCK__ = {
    emit,
    pushState,
    patchState,
    getState: () => state,
  };

  /* ───────── 战绩：分页 + 摘要（口径近似 Rust hm-data MatchStore；摘要同 `summary_reply`） ───────── */
  const monthKey = (ts) => {
    const d = new Date(ts);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
  };
  const durBucket = (s) => (s < 300 ? 'short' : s <= 900 ? 'mid' : 'long');
  const rankTier = (rank) => {
    if (rank?.legend > 0) return 'legend';
    const stars = rank?.stars;
    if (!Number.isInteger(stars) || stars < 1 || stars > 50 || (stars === 10 && rank.starScale !== 50)) return 'unknown';
    return ['bronze', 'silver', 'gold', 'platinum', 'diamond'][Math.floor((stars - 1) / 10)];
  };
  const recKey = (r) => (r.sourceKey ? `source:${r.sourceKey}` : `ts:${r.ts}`);
  function allRecords(includeArchived) {
    const act = SC.matches || [];
    return includeArchived ? act.concat(SC.archived || []) : act.slice();
  }
  /* `byResult = false`：除「结果」外的同一筛选（连胜用，同宿主 `MatchFilter::without_result`）。 */
  function filterRecords(q = {}, byResult = true) {
    const recs = allRecords(!!q.includeArchived);
    const oppQ = (q.oppName || '').toLowerCase();
    const noteQ = (q.note || '').toLowerCase();
    return recs
      .filter((m) => {
        if (q.gameType && m.gameType !== q.gameType) return false;
        if (q.myClass && m.myClass !== q.myClass) return false;
        if (byResult && q.result && m.result !== q.result) return false;
        if (q.formatType && m.formatType !== q.formatType) return false;
        if (q.month && monthKey(m.ts) !== q.month) return false;
        if (q.oppClass && m.oppClass !== q.oppClass) return false;
        if (noteQ && !(m.note || '').toLowerCase().includes(noteQ)) return false;
        if (q.coinPlay && m.coinPlay !== q.coinPlay) return false;
        if (q.duration && durBucket(m.durationSec || 0) !== q.duration) return false;
        if (q.rankTier && rankTier(m.rank) !== q.rankTier) return false;
        if (oppQ && !(m.oppName || '').toLowerCase().includes(oppQ)) return false;
        return true;
      })
      .sort((a, b) => b.ts - a.ts || recKey(b).localeCompare(recKey(a)));
  }
  const bucket = () => ({ w: 0, l: 0, tied: 0, total: 0 });
  function add(b, r) {
    b.total += 1;
    if (r.result === 'WON') b.w += 1;
    else if (r.result === 'LOST') b.l += 1;
    else if (r.result === 'TIED') b.tied += 1;
  }
  /* 战棋桶（口径同 hm-data `compute_summary` 的 MatchSummaryBg）：单人进 `bg`（名次墙 8 档）、Duo 进 `bgDuo`（4 档，另计
     前二 top2）；越界名次只进 placeN / placeSum；英雄按基础英雄 id（去 `_SKIN_*`）聚合。
     IR-E2-08-r2：cascade-smoke 的 IR-E2-03 要量 #matches-bg-heroes 的表头，英雄表只在摘要有单人战棋局时出现。 */
  const isBg = (gt) => !!gt && gt.startsWith('GT_BATTLEGROUNDS');
  const isBgDuo = (gt) => !!gt && gt.includes('BATTLEGROUNDS_DUO');
  const heroBaseId = (id) => {
    const at = id.indexOf('_SKIN_');
    return at > 0 ? id.slice(0, at) : id;
  };
  const bgBucket = (slots, duo) => ({
    games: 0,
    placeN: 0,
    placeSum: 0,
    top4: 0,
    top1: 0,
    places: new Array(slots).fill(0),
    heroes: {},
    ...(duo ? { top2: 0 } : {}),
  });
  function addPlace(b, place, slots) {
    b.placeN += 1;
    b.placeSum += place;
    if (place <= 4) b.top4 += 1;
    if (place <= 2 && b.top2 !== undefined) b.top2 += 1;
    if (place === 1) b.top1 += 1;
    if (place >= 1 && place <= slots) b.places[place - 1] += 1;
  }
  function addBg(s, r) {
    const duo = isBgDuo(r.gameType);
    const b = duo ? (s.bgDuo ||= bgBucket(4, true)) : s.bg;
    const place = Number.isInteger(r.bgPlace) ? r.bgPlace : null;
    b.games += 1;
    if (place !== null) addPlace(b, place, duo ? 4 : 8);
    if (!r.bgHeroCardId) return;
    const id = heroBaseId(r.bgHeroCardId);
    const hero = (b.heroes[id] ||= {
      name: r.bgHeroName || id,
      games: 0,
      placeN: 0,
      placeSum: 0,
      top4: 0,
      top1: 0,
      ...(duo ? { top2: 0 } : {}),
    });
    hero.games += 1;
    if (place !== null) addPlace(hero, place, 0);
  }
  /* 以下照抄宿主的展示投影（hm-data `matches::view::attach_summary_views` 与 `matches::panels`）：胜率
     round(w / (w + l) × 100)（无胜负记 0）、色阶 ≥56 高 / ≥45 中 / 其余低；职业 / 对阵 /
     先后手按局数降序（稳定排序），时长固定 short / mid / long 在前；场均名次色档 ≤3.5 好 / ≥5 差 / 其余中。
     缺省字段写 undefined，经 JSON 往返去掉，对应契约的 Option 缺省。 */
  const SERIES_MAX_POINTS = 2000;
  const RANK_LEGEND_MAX = 20000;
  const RANK_LEGEND_BASE = RANK_LEGEND_MAX + 50 + 1;
  const RANK_TIERS = ['bronze', 'silver', 'gold', 'platinum', 'diamond'];
  const rateOf = (w, l) => (w + l > 0 ? Math.round((w / (w + l)) * 100) : 0);
  const percentOf = (part, whole) => Math.round((part / whole) * 100);
  const wrTone = (rate) => (rate >= 56 ? 'wr-high' : rate >= 45 ? 'wr-mid' : 'wr-low');
  const placeTone = (avg) => (avg <= 3.5 ? 'good' : avg >= 5 ? 'bad' : 'neutral');
  function barRow(key, b) {
    const rate = rateOf(b.w, b.l);
    return {
      key,
      w: b.w,
      l: b.l,
      tied: b.tied,
      total: b.total,
      rate,
      rateTone: wrTone(rate),
    };
  }
  const rowsByTotal = (groups) =>
    Object.entries(groups)
      .map(([k, b]) => barRow(k, b))
      .sort((a, b) => b.total - a.total);
  const DURATION_ORDER = ['short', 'mid', 'long'];
  function barRows(s) {
    const d = s.byDuration;
    const known = DURATION_ORDER.filter((k) => d[k]).map((k) => barRow(k, d[k]));
    const rest = Object.entries(d)
      .filter(([k]) => !DURATION_ORDER.includes(k))
      .map(([k, b]) => barRow(k, b));
    return {
      byClass: rowsByTotal(s.byClass),
      vsClass: rowsByTotal(s.vsClass),
      byCoin: rowsByTotal(s.byCoin),
      byDuration: known.concat(rest),
    };
  }
  const pct = (part, whole) =>
    whole > 0 && part !== undefined ? Math.round((part / whole) * 100) : undefined;
  const avgPlace = (sum, n) => (n > 0 ? sum / n : undefined);
  function placeWall(places, slots) {
    const wall = places.length === slots ? places.map((n) => Math.max(0, n)) : [];
    return wall.some((n) => n > 0) ? wall : [];
  }
  function bgBucketStats(b, duo) {
    const heroes = Object.entries(b.heroes)
      .sort((x, y) => y[1].games - x[1].games)
      .map(([cardId, h]) => ({
        cardId,
        name: h.name,
        games: h.games,
        avg: avgPlace(h.placeSum, h.placeN),
        topRate: pct(duo ? h.top2 : h.top4, h.placeN),
        top1Rate: pct(h.top1, h.placeN),
      }));
    return {
      games: b.games,
      placeN: b.placeN,
      avg: avgPlace(b.placeSum, b.placeN),
      topRate: pct(duo ? b.top2 : b.top4, b.placeN),
      top1Rate: pct(b.top1, b.placeN),
      wall: placeWall(b.places, duo ? 4 : 8),
      heroes,
    };
  }
  function bgStats(s) {
    const out = {};
    if (s.bg.games > 0) out.solo = bgBucketStats(s.bg, false);
    if (s.bgDuo && s.bgDuo.games > 0) out.duo = bgBucketStats(s.bgDuo, true);
    return out;
  }
  function bgHeadline(solo, duo) {
    const b = solo.placeN > 0 ? solo : duo && duo.placeN > 0 ? duo : null;
    if (!b) return undefined;
    const avg = b.placeSum / b.placeN;
    const isDuo = b !== solo;
    return {
      avg,
      rate: percentOf(isDuo ? b.top2 || 0 : b.top4, b.placeN),
      n: b.placeN,
      duo: isDuo,
      avgTone: placeTone(avg),
    };
  }
  function shareCard(s) {
    const solo = s.bg;
    const duo = s.bgDuo;
    const bgGames = solo.games + (duo ? duo.games : 0);
    const bgOnly = s.total === 0 && bgGames > 0;
    const head = bgHeadline(solo, duo);
    const headDuo = !!head && head.duo;
    let bgHeroes = [];
    let bgPlaces = [];
    if (bgOnly) {
      const b = headDuo ? duo || solo : solo;
      bgHeroes = Object.values(b.heroes)
        .filter((h) => h.placeN > 0)
        .sort((x, y) => y.games - x.games)
        .slice(0, 5)
        .map((h) => {
          const rate = percentOf(headDuo ? h.top2 || 0 : h.top4, h.placeN);
          return { name: h.name, games: h.games, avg: h.placeSum / h.placeN, rate, good: rate >= 50 };
        });
      bgPlaces = Array.from({ length: headDuo ? 4 : 8 }, (_, i) => Math.max(0, b.places[i] || 0));
    }
    const rate = rateOf(s.w, s.l);
    return {
      rate,
      bgGames,
      bgOnly,
      bgHead: head,
      classes: rowsByTotal(s.byClass).slice(0, 5),
      months: Object.keys(s.months)
        .sort()
        .slice(-8)
        .map((k) => barRow(k, s.months[k])),
      bgHeroes,
      bgPlaces,
      bgWinCut: headDuo ? 2 : 4,
      rateTone: wrTone(rate),
    };
  }
  function bgBestPlace(b) {
    if (b.places.length) {
      const at = b.places.findIndex((n) => n > 0);
      return at >= 0 ? at + 1 : undefined;
    }
    return b.top1 > 0 ? 1 : undefined;
  }
  function bgOnlyMetrics(solo, duoBucket) {
    const duo = solo.games <= 0;
    const b = duo ? duoBucket : solo;
    if (!b || b.games <= 0) return undefined;
    const n = b.placeN;
    const avg = n > 0 ? b.placeSum / n : undefined;
    return {
      duo,
      games: b.games,
      duoExtra: duo ? 0 : duoBucket ? duoBucket.games : 0,
      placeN: n,
      avg,
      rate: n > 0 ? percentOf(duo ? b.top2 || 0 : b.top4, n) : undefined,
      best: bgBestPlace(b),
      avgTone: avg === undefined ? undefined : placeTone(avg),
    };
  }
  function rankLabel(rank) {
    if (rank.legend > 0) return { legend: rank.legend };
    const level = rank.stars;
    if (level === 10 && rank.starScale !== 50) return undefined;
    if (!Number.isInteger(level) || level < 1 || level > 50) return undefined;
    return { tier: RANK_TIERS[Math.floor((level - 1) / 10)], n: 10 - ((level - 1) % 10) };
  }
  function rankScore(rank) {
    if (rank.legend > 0) return RANK_LEGEND_BASE - Math.min(rank.legend, RANK_LEGEND_MAX);
    return rankLabel(rank) ? rank.stars : undefined;
  }
  /* 段位折线（宿主 `match_rank_series`）：只取天梯标准 / 狂野局与缺赛制的记录，只画最近一局所在赛制；它不足 2 点时
     改画最近一局最晚、且点数够的那个赛制。 */
  function rankSeries(recs) {
    const all = recs
      .filter(
        (r) =>
          r.rank &&
          r.gameType === 'GT_RANKED' &&
          (r.formatType == null || r.formatType === 'FT_STANDARD' || r.formatType === 'FT_WILD'),
      )
      .sort((a, b) => a.ts - b.ts)
      .map((r) => ({ ts: r.ts, score: rankScore(r.rank), rank: r.rank, format: r.formatType || '' }))
      .filter((p) => p.score !== undefined);
    const latest = all.length ? all[all.length - 1].format : '';
    const byFormat = new Map();
    for (const p of all) {
      if (!byFormat.has(p.format)) byFormat.set(p.format, []);
      byFormat.get(p.format).push(p);
    }
    let format = latest;
    if ((byFormat.get(latest) || []).length < 2) {
      const candidates = [...byFormat]
        .filter(([, list]) => list.length >= 2)
        .map(([key, list]) => [key, list[list.length - 1].ts])
        .sort((a, b) => b[1] - a[1]);
      if (candidates.length) format = candidates[0][0];
    }
    const chosen = byFormat.get(format) || [];
    const omitted = Math.max(0, chosen.length - SERIES_MAX_POINTS);
    const shown = chosen.slice(omitted);
    return {
      format,
      latestFormat: latest,
      otherFormats: all.length - chosen.length,
      omitted,
      points: shown.map((p) => ({ ts: p.ts, score: p.score, label: rankLabel(p.rank) })),
      last: shown.length ? rankLabel(shown[shown.length - 1].rank) : undefined,
    };
  }
  function ratingCurve(points) {
    points.sort((a, b) => a.ts - b.ts);
    const omitted = Math.max(0, points.length - SERIES_MAX_POINTS);
    const shown = points.slice(omitted);
    const ratings = shown.map((p) => p.rating);
    const stats = ratings.length
      ? {
          first: ratings[0],
          last: ratings[ratings.length - 1],
          delta: ratings[ratings.length - 1] - ratings[0],
          min: Math.min(...ratings),
          max: Math.max(...ratings),
        }
      : undefined;
    return { omitted, points: shown, stats };
  }
  function bgRatingSeries(recs) {
    const solo = [];
    const duo = [];
    for (const r of recs) {
      if (!isBg(r.gameType) || !(r.bgRating > 0)) continue;
      (isBgDuo(r.gameType) ? duo : solo).push({ ts: r.ts, rating: r.bgRating });
    }
    return { solo: ratingCurve(solo), duo: ratingCurve(duo) };
  }
  function trendTicks(maxN) {
    const max = Math.max(1, maxN);
    const mid = Math.round(max / 2);
    const ticks = [{ frac: 0, value: max }];
    if (mid > 0 && mid < max) ticks.push({ frac: 1 - mid / max, value: mid });
    ticks.push({ frac: 1, value: 0 });
    return ticks;
  }
  function monthTrend(months) {
    const keys = Object.keys(months).sort();
    if (!keys.length) return { max: 0, ticks: [], bars: [] };
    const max = Math.max(1, ...keys.map((k) => months[k].total));
    let lastYear = null;
    const bars = keys.map((ym) => {
      const b = months[ym];
      const year = ym.slice(0, 4);
      const yearMark = lastYear !== null && lastYear !== year;
      lastYear = year;
      return {
        ym,
        w: b.w,
        l: b.l,
        tied: b.tied,
        total: b.total,
        rate: rateOf(b.w, b.l),
        heightPct: Math.max(6, percentOf(b.total, max)),
        yearMark,
      };
    });
    return { max, ticks: trendTicks(max), bars };
  }
  function withSelected(base, keep) {
    const out = base.slice();
    if (keep && !out.includes(keep)) {
      out.push(keep);
      out.sort();
    }
    return out;
  }
  const filterOptions = (f, q) => ({
    gameTypes: withSelected(f.gameTypes, q.gameType),
    myClasses: withSelected(f.myClasses, q.myClass),
    formatTypes: withSelected(f.formatTypes, q.formatType),
    months: withSelected(f.months, q.month),
    oppClasses: withSelected(f.oppClasses, q.oppClass),
  });
  /* 连胜（宿主 `streak_of_newest_first`）：新 → 旧，首局是胜 / 负才有。 */
  function streakOf(newest) {
    const first = newest.length ? newest[0].result : undefined;
    if (first !== 'WON' && first !== 'LOST') return undefined;
    let count = 0;
    while (count < newest.length && newest[count].result === first) count += 1;
    return { result: first, count };
  }
  /* 摘要本体（hm-data `compute_summary`）+ 回包上的展示投影（`attach_summary_views`）。IR-H2-04：总胜负、月份、先后手、
     时长、分职业 / 对阵职业与连胜只统计非战棋局，战棋只进 bg / bgDuo；facets 是统计范围的全集。 */
  function summary(q = {}) {
    const recs = filterRecords(q);
    const s = {
      ...bucket(),
      byClass: {},
      vsClass: {},
      months: {},
      byCoin: {},
      byDuration: {},
      facets: { gameTypes: [], myClasses: [], formatTypes: [], months: [], oppClasses: [] },
      bg: bgBucket(8, false),
      scope: q.includeArchived ? 'all' : 'active',
    };
    const facet = (k, v) => {
      if (v && !s.facets[k].includes(v)) s.facets[k].push(v);
    };
    for (const r of allRecords(!!q.includeArchived)) {
      facet('gameTypes', r.gameType);
      facet('myClasses', r.myClass);
      if (r.formatType !== 'FT_UNKNOWN') facet('formatTypes', r.formatType);
      facet('months', monthKey(r.ts));
      facet('oppClasses', r.oppClass);
    }
    for (const k of Object.keys(s.facets)) s.facets[k].sort();
    for (const r of recs) {
      s.firstTs = s.firstTs === undefined ? r.ts : Math.min(s.firstTs, r.ts);
      s.lastTs = s.lastTs === undefined ? r.ts : Math.max(s.lastTs, r.ts);
      if (isBg(r.gameType)) {
        addBg(s, r);
        continue;
      }
      add(s, r);
      add((s.byClass[r.myClass || '_'] ||= bucket()), r);
      add((s.vsClass[r.oppClass || '_'] ||= bucket()), r);
      add((s.months[monthKey(r.ts)] ||= bucket()), r);
      if (r.coinPlay) add((s.byCoin[r.coinPlay] ||= bucket()), r);
      add((s.byDuration[durBucket(r.durationSec || 0)] ||= bucket()), r);
    }
    s.streak = streakOf(filterRecords(q, false).filter((r) => !isBg(r.gameType)));
    const share = shareCard(s);
    if (share.bgOnly) s.bgOnlyMetrics = bgOnlyMetrics(s.bg, s.bgDuo);
    s.shareCard = share;
    s.rankSeries = rankSeries(recs);
    s.bgRatingSeries = bgRatingSeries(recs);
    s.monthTrend = monthTrend(s.months);
    s.filterOptions = filterOptions(s.facets, q);
    s.barRows = barRows(s);
    s.bgStats = bgStats(s);
    return s;
  }
  /* 审阅 A11：真实存储按来源键去重，记录键（recordKey）在一次分页结果里必然唯一；界面的展开 / 回放状态按键索引，
     重复键会让一次点击连带另一行。正向场景里出现重复键当场抛错（经 invoke 变成拒绝的 Promise，战绩页走失败态，
     冒烟断言随之红），不让它静默制造假缺陷或掩盖真缺陷。 */
  function assertUniqueKeys(recs) {
    const seen = new Set();
    for (const r of recs) {
      const k = recKey(r);
      if (seen.has(k)) throw new Error(`mock: duplicate recordKey ${k}（场景夹具的来源键须全局唯一）`);
      seen.add(k);
    }
  }
  function matchRow(r) {
    const row = {
      recordKey: recKey(r), ts: r.ts, result: r.result, turns: r.turns || 0,
      durationSec: r.durationSec || 0, hasNote: !!r.note,
    };
    for (const key of ['gameType', 'myClass', 'oppClass', 'oppName', 'bgPlace', 'bgHeroName', 'bgHeroBaseId', 'archived']) {
      if (r[key] !== undefined) row[key] = r[key];
    }
    return row;
  }
  function matchPage(q = {}) {
    const recs = filterRecords(q).slice().reverse();
    const sort = q.sort || 'newest';
    if (sort !== 'newest') recs.sort((a,b) => {
      let order = 0;
      if (sort === 'oldest') order = b.ts-a.ts;
      else if (sort === 'longest' || sort === 'shortest') {
        const ad=a.durationSec||0, bd=b.durationSec||0;
        order = Number(ad>0)-Number(bd>0) || (sort==='longest' ? ad-bd : bd-ad);
      } else if (sort === 'mostTurns') order=(a.turns||0)-(b.turns||0);
      else if (sort === 'fewestTurns') order=(b.turns||0)-(a.turns||0);
      return order || a.ts-b.ts || recKey(a).localeCompare(recKey(b));
    });
    assertUniqueKeys(recs);
    const revision = state.matchesRevision || 0;
    const total = recs.length;
    const archived = q.includeArchived ? undefined : (SC.archived || []).length;
    if (q.sinceRevision === revision) {
      return { records: [], total, archived, revision, reset: false, removedKeys: [] };
    }
    // 同宿主 hm-domain `parse_match_page_query`：缺省 500 条（MATCH_PAGE_DEFAULT_LIMIT）、上限 1000，取整后夹紧，
    // 不是有限数按缺省
    const pageInt = (raw, fallback, min, max) =>
      typeof raw === 'number' && Number.isFinite(raw) ? Math.min(max, Math.max(min, Math.floor(raw))) : fallback;
    const limit = pageInt(q.limit, 500, 1, 1000);
    let end = Math.max(0, total - pageInt(q.offset, 0, 0, Number.MAX_SAFE_INTEGER));
    const before = q.before && q.baseRevision === revision ? recs.findIndex(r => recKey(r) === q.before) : -1;
    if (before >= 0) end = before;
    const reset = before < 0;
    const page = recs.slice(Math.max(0, end - limit), end).map(matchRow);
    return { records: page, total, archived, revision, reset, removedKeys: [] };
  }
  function matchDetail(key) {
    const r = allRecords(true).find(r => recKey(r) === key);
    if (!r) throw new Error('mock: match not found');
    const detail = { recordKey: key, revision: state.matchesRevision || 0, hasReplaySource: !!r.sourceKey };
    for (const field of ['deckName', 'formatType', 'coinPlay', 'note', 'mulliganView', 'timeline', 'myPlayed', 'oppPlayed']) {
      if (r[field] !== undefined) detail[field] = clone(r[field]);
    }
    return detail;
  }

  /* 用户皮肤预设槽（wp17 W-U3「另存为预设」）：存时带 id 覆盖该槽、否则新建；列表 / 选中照它回。回包同契约
     SkinPresetSelectionReply（preset / json / image / ok）——存成后界面重拉列表并选中新槽，没有替身会落错误 toast */
  const userPresets = [];
  const presetReply = (slot) => ({ preset: clone(slot.preset), json: slot.json, image: slot.image, ok: true });
  function saveUserPreset(p) {
    const now = Date.now();
    let slot = p.id ? userPresets.find((x) => x.preset.id === p.id) : undefined;
    if (!slot) {
      slot = { preset: { id: `mock-user-${userPresets.length + 1}`, name: '', createdAt: now, updatedAt: now } };
      userPresets.push(slot);
    }
    slot.preset.name = String(p.name ?? '');
    slot.preset.updatedAt = now;
    slot.json = String(p.json ?? '');
    slot.image = String(p.image ?? '');
    return presetReply(slot);
  }
  function selectUserPreset(id) {
    const slot = userPresets.find((x) => x.preset.id === id);
    return slot ? presetReply(slot) : { ok: false, error: 'invalid' };
  }

  /* ───────── 命令表（只实现本冒烟套件用到的最小面；其余按「未知命令」拒绝，
     由调用方自己兜底——hm-ui 的 bridge 调用失败都走 BridgeError 分支） ───────── */
  const ok = { ok: true, error: null };
  const handlers = {
    get_state: () => clone(state),
    renderer_ready: () => {
      setTimeout(() => emit('state', state), 0);
      return null;
    },
    // 订阅回包同契约 StateStreamSubscribed：认识的 format + 订阅号，hm-ui 才留在 Channel 上、不回落事件
    subscribe_state_stream: (args) => {
      const channel = args.onFrame;
      if (!channel || typeof channel.onmessage !== 'function') {
        throw new Error('mock: subscribe_state_stream without a Channel');
      }
      stream = { channel, sub: (stream ? stream.sub : 0) + 1 };
      return { ok: true, format: 1, sub: stream.sub };
    },
    // 审阅 A08：状态流回执（只在 Channel 路径发；noChannel 场景走事件回落、不发）
    state_stream_ack: () => ({ ok: true }),
    get_about_info: () =>
      SC.aboutInfo ?? {
        version: '0.9.0',
        commit: 'cascade-smoke',
        buildDate: '2026-09-24',
        dataDir: 'C:\\Users\\player\\AppData\\Roaming\\HearthMate',
        logsDir: 'C:\\Users\\player\\AppData\\Roaming\\HearthMate\\logs',
        // 契约 AboutInfo 的必填项（hm-ui 严格解码，缺了「关于」框打不开；TS 主窗不读）
        licensesDir: 'C:\\Program Files\\HearthMate',
        updateRepo: '',
      },
    open_app_dir: ({ kind }) =>
      kind === 'data' || kind === 'logs'
        ? { ok: true, error: null }
        : { ok: false, error: 'invalid' },
    renderer_log: ({ payload }) => {
      rlog.push(payload);
      return { ok: true };
    },
    set_lang: ({ lang }) => {
      state = { ...state, lang, settings: { ...state.settings, lang } };
      pushState();
      return { ...ok };
    },
    set_setting: async ({ patch }) => {
      state = { ...state, settings: { ...state.settings, ...(patch || {}) } };
      const settings = state.settings;
      const skinKey = s => JSON.stringify(Object.entries(s).filter(([k]) => k.startsWith('skin') || k === 'overlayOpacity'));
      const identity = skinKey(settings);
      if (Object.keys(patch || {}).some(k => k.startsWith('skin') || k === 'overlayOpacity')) {
        const evaluate = prefersLight => handlers.skin_evaluate_draft({ payload: { settings, overlayOpacity: settings.overlayOpacity, prefersLight } });
        const fixed = await evaluate(false);
        const light = settings.skinBase === 'auto' ? await evaluate(true) : null;
        if (skinKey(state.settings) === identity) state = { ...state, skin: { main: fixed.main, overlay: fixed.overlay,
          ...(light ? { autoLight: { main: light.main, overlay: light.overlay } } : {}) } };
      }
      pushState();
      return { ...ok };
    },
    get_match_page: ({ query }) => matchPage(query),
    get_match_detail: ({ key }) => matchDetail(key),
    get_match_summary: ({ query }) => summary(query),
    get_archive_summary: () => {
      const months = {};
      for (const r of SC.archived || []) {
        if (!(r.gameType || '').startsWith('GT_BATTLEGROUNDS')) add((months[monthKey(r.ts)] ||= bucket()), r);
      }
      const keys = Object.keys(months).sort();
      const nonBgWl = bucket();
      for (const b of Object.values(months)) for (const k of ['w', 'l', 'tied', 'total']) nonBgWl[k] += b[k];
      const total = (SC.archived || []).length;
      const decided = nonBgWl.w + nonBgWl.l;
      return { total, months: Object.fromEntries(keys.map(k => [k, months[k]])), nonBgTotal: nonBgWl.total,
        bgTotal: total - nonBgWl.total, firstMonth: keys[0], lastMonth: keys.at(-1),
        rate: decided ? Math.round(nonBgWl.w / decided * 100) : undefined, nonBgWl,
        monthRows: keys.slice().reverse().map(k => barRow(k, months[k])) };
    },
    get_archetype_matrix: ({ query }) => clone(SC.archetypeMatrix || {
      decks: [], rows: [], total: 0, identified: 0, backfilled: 0,
      scope: query?.includeArchived ? 'all' : 'active',
    }),
    get_arena_runs: () => clone(SC.arenaRuns || []),
    deck_lib_list: () => clone(SC.deckLib || []),
    analyze_deck: ({ code }) => clone((SC.analyses || {})[code] ?? null),
    overlay_set_ignore: () => null,
    open_logs_dir: () => ({ ok: true }),
    open_backups_dir: () => ({ ok: true }),
    recheck_log_config: () => ({
      ok: true,
      error: state?.hs?.logConfigError?.detail ?? null,
      changed: false,
      path: 'C:\\Users\\player\\AppData\\Local\\Blizzard\\Hearthstone\\log.config',
      config: '',
    }),
    get_card_details: () => ({ card: null, parents: [], related: [], dynamic: null }),
    get_http_overlay_url: () => null,
    export_matches_csv: () =>
      SC.exportPath === undefined
        ? { ok: true, path: 'C:\\Users\\player\\Documents\\HearthMate\\matches.csv' }
        : { ok: true, path: SC.exportPath },
    backup_data: () => ({
      ok: true,
      copied: ['settings.json', 'matches.json'],
      path: 'C:\\Users\\player\\AppData\\Roaming\\HearthMate\\backups',
      overCap: false,
      pruned: 0,
    }),
    // 备份占用上限（用户 2026-10-11 裁定）：缺省 3 个包（手动 / 恢复前 / 清除前）、未超限；场景可用 SC.backupUsage 整份覆盖
    get_backup_usage: () => ({ ok: true, error: null, ...backupUsage() }),
    delete_backups: (a) => {
      const names = a && a.names;
      if (!Array.isArray(names) || names.some((n) => typeof n !== 'string')) {
        return { ok: false, error: 'invalid' };
      }
      const u = backupUsage();
      const deleted = u.packages.filter((p) => names.includes(p.name)).map((p) => p.name);
      u.packages = u.packages.filter((p) => !deleted.includes(p.name));
      u.totalBytes = u.packages.reduce((sum, p) => sum + p.bytes, 0);
      u.overCap = u.capBytes > 0 && u.totalBytes > u.capBytes;
      mockBackupUsage = u;
      return { ok: true, error: null, deleted, usage: clone(u) };
    },
    export_diagnostics: () => ({
      ok: true,
      path: 'C:\\Users\\player\\Desktop\\hm-diag',
      files: [],
    }),
    save_share_image: () => ({ ok: true, path: 'C:\\Users\\player\\Pictures\\share.png' }),
    search_cards: () => ({ cards: SC.searchCards || [], truncated: false }),
    get_deck_stats: () => ({
      ok: true,
      error: null,
      stats: {
        scope: 'active',
        activeLimit: 2000,
        listKey: 'list:x',
        w: 0,
        l: 0,
        tied: 0,
        total: 0,
        rate: 0,
        rateTone: wrTone(0),
        byOpp: {},
        byNameCount: 0,
      },
    }),
    get_deck_stats_batch: ({ payload }) => ({
      ok: true,
      stats: payload.map(() => handlers.get_deck_stats().stats),
    }),
    skin_evaluate_draft: async ({ payload }) => {
      const response = await fetch(`${origin}/__mock/skin-evaluate`, {
        method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(payload),
      });
      if (!response.ok) throw new Error(`skin draft host: ${response.status}`);
      return response.json();
    },
    skin_preset_list: () => ({ ok: true, schemaVersion: 1, presets: userPresets.map((x) => clone(x.preset)) }),
    skin_preset_save: ({ payload }) => saveUserPreset(payload || {}),
    skin_preset_select: ({ id }) => selectUserPreset(id),
    // r13 w3-switch：WASM 设置页的行由宿主下发；run.mjs 按 HM_SMOKE_SETTINGS_SCHEMA 填进场景，没有时回失败信封
    get_settings_ui_schema: () =>
      clone(SC.settingsUiSchema ?? { ok: false, error: 'mock-no-schema' }),
    focus_main: () => ({ ok: true }),
    overlay_hint_shown: () => ({ ok: true }),
    overlay_notify: () => ({ ok: true }),
    // r15d d-twitch：Twitch Device Code 授权（契约 TwitchAuthReply，clientIdConfigured 必填）。场景没给 SC.twitchClientId 时回
    // false，同出货包没配应用 ID（设置页不露「连接 Twitch」）；给 true 时按配了应用 ID 回（块露出）。不跑真流程：一律回 idle
    twitch_auth: () => ({
      ok: true,
      phase: 'idle',
      autoRefresh: false,
      clientIdConfigured: SC.twitchClientId === true,
    }),
  };

  const hasOwn = (o, k) => !!o && Object.prototype.hasOwnProperty.call(o, k);

  /* 现有行为：SC.fail[cmd] 优先（'reject' → 拒绝，其它值 → 固定回包），否则走处理函数，没有处理函数按未知命令拒绝。 */
  let skinCatalog;
  async function baseReply(cmd, args) {
    const fail = hasOwn(SC.fail, cmd) ? SC.fail[cmd] : undefined;
    if (fail === 'reject') throw new Error(`mock: ${cmd} rejected`);
    const h = handlers[cmd];
    if (fail === undefined && !h) throw new Error(`mock: unknown command ${cmd}`);
    const reply = fail !== undefined ? clone(fail) : await h(args || {});
    if (cmd === 'skin_preset_list' && reply.ok) {
      skinCatalog ||= fetch(`${origin}/__mock/skin-catalog`).then(async response => {
        if (!response.ok) throw new Error(`skin catalog host: ${response.status}`);
        return response.json();
      });
      return { ...reply, ...await skinCatalog };
    }
    return reply;
  }

  /* ───────── 按调用排队的脚本（审阅 A04–A06 竞态回归，见 hm-browser smoke/wmain.rs 的 AUDIT-A0x） ─────────
     window.__HM_SCRIPT__[cmd] = [{ ms, hold, fail, reply }, …]：该命令第 n 次调用（从 0 数，开页起的全部调用都计数，
     含脚本装上之前的）取第 n 项；取完或该命令没有脚本时回落现有行为（baseReply）。每项字段都可省：
       fail   同 SC.fail：'reject' → 拒绝；其它值 → 当作回包（不调处理函数）
       reply  固定回包（不调处理函数）；fail / reply 都没给时按现有行为在调用那一刻算回包
       hold   true：回包压住，直到 __HM_RELEASE__(cmd, n) 放行，用来精确控制几个回包的先后到达
       ms     （放行后）回包落定前再等的毫秒数
     场景可经 SC.script 预置（开页即生效），页内也可直接改 window.__HM_SCRIPT__。调用记录（__HM_CALLS__）照旧在发出
     那一刻记。window.__HM_HELD__：压住未放行的调用（键 `${cmd}#${n}`）；__HM_RELEASE__(cmd, n) 放行一条，返回是否放行了
     （第 n 次调用还没发出或已放行过时回 false，调用方先等调用发出再放行）。 */
  window.__HM_SCRIPT__ = clone(SC.script) || {};
  const callCount = {};
  const held = {};
  window.__HM_HELD__ = held;
  window.__HM_RELEASE__ = (cmd, n) => {
    const k = `${cmd}#${n}`;
    const go = held[k];
    if (!go) return false;
    delete held[k];
    go();
    return true;
  };
  function scriptedReply(cmd, args, step) {
    if (hasOwn(step, 'fail')) {
      return step.fail === 'reject'
        ? Promise.reject(new Error(`mock: ${cmd} rejected (script)`))
        : Promise.resolve(clone(step.fail));
    }
    if (hasOwn(step, 'reply')) return Promise.resolve(clone(step.reply));
    return baseReply(cmd, args);
  }

  function invoke(cmd, args) {
    calls.push({ cmd, args: clone(args), t: Math.round(performance.now()) });
    const n = callCount[cmd] || 0;
    callCount[cmd] = n + 1;
    const queue = window.__HM_SCRIPT__ && window.__HM_SCRIPT__[cmd];
    const step = Array.isArray(queue) ? queue[n] : undefined;
    if (!step || typeof step !== 'object') return baseReply(cmd, args);
    const p = scriptedReply(cmd, args, step);
    const gate = step.hold
      ? new Promise((go) => {
          held[`${cmd}#${n}`] = go;
        })
      : Promise.resolve();
    const ms = Number(step.ms) || 0;
    const wait = () =>
      gate.then(() => (ms > 0 ? new Promise((ok) => setTimeout(ok, ms)) : undefined));
    // 失败也照样压住 / 延迟后再交回（p 的拒绝在这里当场接住，不会先冒成 unhandledrejection）
    return p.then(
      (v) => wait().then(() => v),
      (e) => wait().then(() => Promise.reject(e)),
    );
  }

  function convertFileSrc(filePath, protocol) {
    const proto = protocol || 'asset';
    const p = String(filePath || '')
      .split('/')
      .map((seg) => encodeURIComponent(seg))
      .join('/');
    return `${origin}/__proto/${proto}/${p}`;
  }

  window.__TAURI_INTERNALS__ = {
    metadata: { currentWebview: { label }, currentWindow: { label } },
  };
  window.__TAURI__ = {
    core: SC.noChannel ? { invoke, convertFileSrc } : { invoke, convertFileSrc, Channel },
    event: {
      listen(event, handler, options) {
        const id = listenerSeq++;
        const entry = { event, handler, target: options && options.target, id };
        listeners.push(entry);
        return Promise.resolve(() => {
          const i = listeners.indexOf(entry);
          if (i >= 0) listeners.splice(i, 1);
        });
      },
    },
    webviewWindow: { getCurrentWebviewWindow: () => ({ label }) },
  };

  window.addEventListener('unhandledrejection', (e) => {
    unhandled.push(`unhandledrejection: ${e.reason && e.reason.stack ? e.reason.stack : e.reason}`);
  });
  window.addEventListener('error', (e) => {
    unhandled.push(`error: ${e.message} @ ${e.filename}:${e.lineno}`);
  });
})();
