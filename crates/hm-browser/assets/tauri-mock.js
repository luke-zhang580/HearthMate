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
 *        arenaRuns, aboutInfo, exportPath, settingsUiSchema, fail: {cmd: 'reject'|value},
 *        script: {cmd: [{ms, hold, fail, reply}, …]} }（script 见 invoke 前的「按调用排队的脚本」）
 * r13 w3-switch：同一份替身也驱动 WASM 主窗（hm-ui 的 bridge.rs 同一套命令名 / 具名参数；没有 core.Channel 时
 * 回落三个事件）。hm-ui 按契约类型严格解码回包，所以回包要合契约形状（如 coinPlay 只认 coin / play），
 * 战绩摘要另附宿主派生的 barRows / bgStats（见 summary()）。
 * 实现 hm-ui `bridge.rs` 用到的最小面（原 TS 渲染层 api.ts 已随 r15 删除）：
 *   window.__TAURI__.core.invoke / convertFileSrc、event.listen、webviewWindow.getCurrentWebviewWindow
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

  function emit(event, payload) {
    // 宿主的状态 = 最后广播的那一帧（A10-W-25 定位，10-10）：场景经 __HM_MOCK__.emit 推的整帧也要成为替身的现状，
    // 否则替身处理 set_setting 时把补丁合进开局那份旧状态、用旧序号回显，hm-ui 按序号丢弃（state.rs「seq ≥ last_seq
    // 才收」），等不到位置回显、之后以该旧帧为底稿的推帧也一并被丢。真宿主的 seq 单调递增，不会这样。
    if (event === 'state' && payload && typeof payload === 'object' && (payload.seq || 0) >= (state.seq || 0)) {
      state = clone(payload);
    }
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

  /* ───────── 战绩：分页 + 摘要（口径近似 Rust hm-data MatchStore） ───────── */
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
  function filterRecords(q = {}) {
    const recs = allRecords(!!q.includeArchived);
    const oppQ = (q.oppName || '').toLowerCase();
    const noteQ = (q.note || '').toLowerCase();
    return recs
      .filter((m) => {
        if (q.gameType && m.gameType !== q.gameType) return false;
        if (q.myClass && m.myClass !== q.myClass) return false;
        if (q.result && m.result !== q.result) return false;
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
    else b.tied += 1;
  }
  /* 战棋单人桶（口径同 hm-data MatchSummaryBg：名次 1..8 计 placeN / 前四 / 吃鸡 / 名次墙，英雄按 cardId 聚合）。
     IR-E2-08-r2：cascade-smoke 的 IR-E2-03 要量 #matches-bg-heroes 的表头，英雄表只在摘要有单人战棋局时出现。 */
  const isBgSolo = (gt) =>
    !!gt && gt.startsWith('GT_BATTLEGROUNDS') && !gt.includes('BATTLEGROUNDS_DUO');
  function addBg(bg, r) {
    const place = Number.isInteger(r.bgPlace) && r.bgPlace >= 1 && r.bgPlace <= 8 ? r.bgPlace : 0;
    bg.games += 1;
    const hero = r.bgHeroCardId
      ? (bg.heroes[r.bgHeroCardId] ||= {
          name: r.bgHeroName || r.bgHeroCardId,
          games: 0,
          placeN: 0,
          placeSum: 0,
          top4: 0,
          top1: 0,
        })
      : null;
    if (hero) hero.games += 1;
    if (!place) return;
    bg.places[place - 1] += 1;
    for (const b of hero ? [bg, hero] : [bg]) {
      b.placeN += 1;
      b.placeSum += place;
      if (place <= 4) b.top4 += 1;
      if (place === 1) b.top1 += 1;
    }
  }
  /* r13 w3-switch：WASM 主窗的战绩页只读宿主派生好的展示行（`MatchSummary.barRows` / `bgStats`，hm-data
     `matches::panels` 的 match_bar_rows / match_bg_stats；TS 主窗不读这两个字段）。口径照抄宿主：胜率
     round(w / (w + l) × 100)（无胜负记 0）、色阶 ≥56 高 / ≥45 中 / 其余低、0 < 局数 < 200 记样本少；职业 / 对阵 /
     先后手按局数降序（稳定排序），时长固定 short / mid / long 在前；战棋桶的场均 / 前四率 / 第一率与名次墙。
     缺省字段写 undefined，经 clone（JSON）去掉，对应契约的 Option 缺省。 */
  const wrTone = (rate) => (rate >= 56 ? 'wr-high' : rate >= 45 ? 'wr-mid' : 'wr-low');
  function barRow(key, b) {
    const decided = b.w + b.l;
    const rate = decided ? Math.round((b.w / decided) * 100) : 0;
    return {
      key,
      w: b.w,
      l: b.l,
      tied: b.tied,
      total: b.total,
      rate,
      rateTone: wrTone(rate),
      lowSample: b.total > 0 && b.total < 200,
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
  const pct = (part, whole) => (whole > 0 ? Math.round((part / whole) * 100) : undefined);
  const avgPlace = (sum, n) => (n > 0 ? sum / n : undefined);
  function bgBucketStats(bg) {
    const wall =
      bg.places.length === 8 && bg.places.some((n) => n > 0)
        ? bg.places.map((n) => Math.max(0, n))
        : [];
    const heroes = Object.entries(bg.heroes)
      .sort((a, b) => b[1].games - a[1].games)
      .map(([cardId, h]) => ({
        cardId,
        name: h.name,
        games: h.games,
        avg: avgPlace(h.placeSum, h.placeN),
        topRate: pct(h.top4, h.placeN),
        top1Rate: pct(h.top1, h.placeN),
      }));
    return {
      games: bg.games,
      placeN: bg.placeN,
      avg: avgPlace(bg.placeSum, bg.placeN),
      topRate: pct(bg.top4, bg.placeN),
      top1Rate: pct(bg.top1, bg.placeN),
      wall,
      heroes,
    };
  }
  function summary(q = {}) {
    const recs = filterRecords(q);
    const s = {
      ...bucket(),
      byClass: {},
      vsClass: {},
      months: {},
      byDeck: {},
      byCoin: {},
      byDuration: {},
      byDeckList: {},
      deckListKeys: {},
      facets: { gameTypes: [], myClasses: [], formatTypes: [], months: [], oppClasses: [] },
      bg: {
        games: 0,
        placeN: 0,
        placeSum: 0,
        top4: 0,
        top1: 0,
        places: [0, 0, 0, 0, 0, 0, 0, 0],
        heroes: {},
      },
      scope: q.includeArchived ? 'all' : 'active',
    };
    const facet = (k, v) => {
      if (v && !s.facets[k].includes(v)) s.facets[k].push(v);
    };
    for (const r of allRecords(!!q.includeArchived)) {
      facet('gameTypes', r.gameType);
      facet('myClasses', r.myClass);
      facet('formatTypes', r.formatType);
      facet('months', monthKey(r.ts));
      facet('oppClasses', r.oppClass);
    }
    for (const r of recs) {
      add(s, r);
      add((s.byClass[r.myClass || '_'] ||= bucket()), r);
      add((s.vsClass[r.oppClass || '_'] ||= bucket()), r);
      if (r.deckCode) {
        add((s.byDeck[r.deckCode] ||= bucket()), r);
        s.deckListKeys[r.deckCode] = `list:${r.deckCode.slice(0, 12)}`;
        add((s.byDeckList[s.deckListKeys[r.deckCode]] ||= bucket()), r);
      }
      add((s.months[monthKey(r.ts)] ||= bucket()), r);
      if (r.coinPlay) add((s.byCoin[r.coinPlay] ||= bucket()), r);
      add((s.byDuration[durBucket(r.durationSec || 0)] ||= bucket()), r);
      if (isBgSolo(r.gameType)) addBg(s.bg, r);
    }
    for (const k of Object.keys(s.facets)) s.facets[k].sort();
    if (recs.length) {
      s.firstTs = recs[recs.length - 1].ts;
      s.lastTs = recs[0].ts;
    }
    s.barRows = barRows(s);
    s.bgStats = s.bg.games > 0 ? { solo: bgBucketStats(s.bg) } : {};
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
    const limit = Math.min(1000, Math.max(1, q.limit || 200));
    let end = Math.max(0, total - Math.max(0, q.offset || 0));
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
    // 审阅 A08：状态流回执（Channel 路径才发；本替身没有 core.Channel，hm-ui 走事件回落、不发）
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
        const evaluate = prefersLight => handlers.skin_evaluate_draft({ payload: { settings, overlayOpacity: settings.overlayOpacity, prefersLight, restoreSettings: null } });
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
      scope: query?.includeArchived ? 'all' : 'active', thinMin: 5,
    }),
    get_arena_runs: () => clone(SC.arenaRuns || []),
    deck_lib_list: () => clone(SC.deckLib || []),
    analyze_deck: ({ code }) => clone((SC.analyses || {})[code] ?? null),
    overlay_set_ignore: () => null,
    open_logs_dir: () => ({ ok: true }),
    open_backups_dir: () => ({ ok: true }),
    recheck_log_config: () => ({
      ok: true,
      error: (state && state.hs && state.hs.logConfigError) || null,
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
    search_cards: () => ({ cards: [], truncated: false }),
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
    // r15d d-twitch：Twitch Device Code 授权（契约 TwitchAuthReply）。clientIdConfigured 缺省 false，同出货包没配应用 ID
    // （设置页不露「连接 Twitch」）；场景给 SC.twitchClientId = true 时按配了应用 ID 回（块露出）。不跑真流程：一律回 idle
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
    core: { invoke, convertFileSrc },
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
