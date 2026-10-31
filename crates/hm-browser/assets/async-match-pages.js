// R25-06: revision changes and filter changes during a real WASM pagination request.
(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  const flush = async () => { await frame(); await frame(); };
  const results = [];
  const until = async predicate => {
    const start = performance.now();
    while (!predicate()) {
      if (performance.now() - start > 5000) throw Error('match-page wait after ' + (results.at(-1)?.name || 'setup'));
      await frame();
    }
  };
  const calls = () => window.__HM_CALLS__.filter(call => call.cmd === 'get_match_page');
  const queue = steps => {
    const n = calls().length;
    window.__HM_SCRIPT__.get_match_page = [...Array(n).fill(null), ...steps];
    return n;
  };
  const held = n => until(() => !!window.__HM_HELD__[`get_match_page#${n}`]);
  const release = async n => {
    if (!window.__HM_RELEASE__('get_match_page', n)) throw Error('missing held page ' + n);
    await flush();
  };
  const check = (name, pass, detail = null) => results.push({ name, pass: !!pass, detail });
  const keys = () => [...document.querySelectorAll('#matches-body tr[data-match-key]')].map(row => row.dataset.matchKey);
  const record = (key, offset) => ({ recordKey: key, ts: Date.now() - offset, result: 'WON', turns: 10,
    durationSec: 60, gameType: 'GT_RANKED', myClass: 'MAGE', oppClass: 'WARRIOR', oppName: key, hasNote: false });
  const page = (records, revision, total, reset) => ({ records, revision, total, reset, removedKeys: [] });
  const more = async () => {
    await until(() => document.getElementById('btn-matches-more') && !document.getElementById('btn-matches-more').disabled && !document.getElementById('btn-matches-more').classList.contains('hidden'));
    document.getElementById('btn-matches-more').click();
  };
  const mock = window.__HM_MOCK__;
  window.__HM_SCENARIO__.archived = [
    { ...record('R25_ARCHIVE_WIN', 0), ts: Date.UTC(2026, 8, 10, 12), result: 'WON' },
    { ...record('R25_ARCHIVE_LOSS', 0), ts: Date.UTC(2026, 9, 10, 12), result: 'LOST' },
    { ...record('R25_ARCHIVE_BG', 0), ts: Date.UTC(2026, 9, 10, 12), gameType: 'GT_BATTLEGROUNDS', bgPlace: 1 },
    { ...record('R25_ARCHIVE_DUO', 0), ts: Date.UTC(2026, 9, 10, 12), gameType: 'GT_BATTLEGROUNDS_DUO', bgPlace: 1 },
  ];
  const archive = await window.__TAURI__.core.invoke('get_archive_summary');
  check('archive mock preserves the current mixed-mode contract', archive.total === 4 && archive.nonBgTotal === 2 && archive.bgTotal === 2 && archive.rate === 50 && archive.firstMonth === '2026-09' && archive.lastMonth === '2026-10' && archive.nonBgWl.w === 1 && archive.nonBgWl.l === 1 && JSON.stringify(archive.monthRows.map(row => row.key)) === '["2026-10","2026-09"]', archive);
  const matrix = await window.__TAURI__.core.invoke('get_archetype_matrix', { query: { includeArchived: true } });
  check('empty matrix mock preserves the requested scope', matrix.scope === 'all' && matrix.thinMin === 5 && matrix.decks.length === 0 && matrix.rows.length === 0, matrix);
  mock.patchState({ matchesRevision: 42 });
  queue([{ reply: page([record('R25_BASE_1', 2000), record('R25_BASE_2', 1000)], 42, 4, true) }]);
  document.querySelector('.nav-btn[data-tab="matches"]').click();
  await until(() => keys().length === 2);
  let n = queue([
    { hold: true, reply: page([record('R25_OLDER', 3000)], 42, 4, false) },
    { reply: page([record('R25_NEW', 0)], 43, 5, false) },
  ]);
  await more(); await held(n);
  mock.patchState({ matchesRevision: 43 }); await flush();
  check('revision update keeps the existing request single flight', calls().length === n + 1 && calls()[n].args.query.baseRevision === 42 && !!calls()[n].args.query.before, calls()[n]);
  await release(n);
  await until(() => keys().includes('R25_NEW') && calls().length === n + 2);
  check('addition during pagination catches up to the new revision without duplicates', keys().length === 4 && new Set(keys()).size === 4 && keys().includes('R25_OLDER') && calls()[n + 1].args.query.sinceRevision === 42, { keys: keys(), followup: calls()[n + 1] });

  n = queue([
    { hold: true, reply: page([record('R25_BEFORE_CLEAR', 4000)], 43, 5, false) },
    { reply: page([], 44, 0, true) },
  ]);
  await more(); await held(n);
  mock.patchState({ matchesRevision: 44 }); await flush();
  await release(n);
  await until(() => keys().length === 0 && calls().length === n + 2);
  check('clear during pagination removes all old rows after catching up', keys().length === 0 && calls()[n + 1].args.query.sinceRevision === 43, { keys: keys(), followup: calls()[n + 1] });

  queue([{ reply: page([record('R25_FILTER_BASE', 1000)], 45, 4, true) }]);
  mock.patchState({ matchesRevision: 45 });
  await until(() => keys().includes('R25_FILTER_BASE'));
  n = queue([
    { hold: true, reply: page([record('R25_OLD_FILTER', 2000)], 45, 4, false) },
    { reply: page([record('R25_NEW_FILTER', 0)], 45, 1, true) },
  ]);
  await more(); await held(n);
  const sort = document.getElementById('matches-sort');
  sort.value = 'oldest'; sort.dispatchEvent(new Event('change', { bubbles: true }));
  await until(() => keys().includes('R25_NEW_FILTER'));
  await release(n);
  check('an older page cannot overwrite a newer sort scope', keys().length === 1 && keys()[0] === 'R25_NEW_FILTER' && document.getElementById('matches-sort').value === 'oldest', { keys: keys(), requests: calls().slice(n) });
  const errors = { unhandled: window.__HM_UNHANDLED__, logs: window.__HM_RLOG__ };
  check('no renderer errors or invalid host replies', !errors.unhandled.length && !errors.logs.length, errors);
  return results;
})()
