// R25-06: the shipped WASM handles busy/retry; only host completion order is scripted.
(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  const flush = async () => { await frame(); await frame(); };
  const results = [];
  const until = async predicate => {
    const start = performance.now();
    while (!predicate()) {
      if (performance.now() - start > 5000) throw Error('replay retry wait after ' + (results.at(-1)?.name || 'setup'));
      await frame();
    }
  };
  const calls = () => window.__HM_CALLS__.filter(call => call.cmd === 'get_match_replay');
  const queue = steps => {
    const n = calls().length;
    window.__HM_SCRIPT__.get_match_replay = [...Array(n).fill(null), ...steps];
    return n;
  };
  const held = n => until(() => !!window.__HM_HELD__[`get_match_replay#${n}`]);
  const release = async n => {
    if (!window.__HM_RELEASE__('get_match_replay', n)) throw Error('missing held replay ' + n);
    await flush();
  };
  const check = (name, pass, detail = null) => results.push({ name, pass: !!pass, detail });
  const section = () => document.querySelector('[data-board-replay-key]');
  const retry = () => document.querySelector('[data-board-replay-retry]');
  const toggle = () => document.querySelector('[data-board-replay-toggle]').click();
  const report = () => document.querySelector('.match-replay-report')?.textContent || '';
  const busy = { ok: false, error: 'busy' };
  const success = text => ({ ok: true, error: null, replay: { bgMode: false, turns: [], lines: 1, report: [text] } });
  const mock = window.__HM_MOCK__;
  const lang = mock.getState().lang;

  queue([{ reply: busy }]);
  document.querySelector('.nav-btn[data-tab="matches"]').click();
  await until(() => document.querySelector('tr.match-row'));
  document.querySelector('tr.match-row').click();
  await until(() => document.querySelector('[data-board-replay-toggle]'));
  toggle(); await until(retry);
  for (let i = 0; i < 4; i++) await flush();
  const expected = lang === 'zh-CN' ? '正在处理其他复盘，请稍后重试。' : 'Other replays are being processed. Please retry shortly.';
  check('busy stays open with a localized retry and no automatic request loop', section()?.querySelector('[role="alert"]')?.textContent === expected && retry()?.textContent === (lang === 'zh-CN' ? '重试' : 'Retry') && calls().length === 1, { alert: section()?.querySelector('[role="alert"]')?.textContent, requests: calls().length });

  let n = queue([{ hold: true, reply: busy }]);
  const button = retry(); button.click(); button.click();
  await held(n); await flush();
  check('repeated retry clicks launch one request and display loading', calls().length === n + 1 && !!section()?.querySelector('[role="status"]') && !retry(), calls().slice(n));
  await release(n); await until(retry);
  check('a second busy result keeps retry available in the same open replay', section()?.querySelector('[role="alert"]')?.textContent === expected && !report() && calls().length === n + 1);

  n = queue([{ hold: true, reply: success('R25_RETRY_READY') }]);
  retry().click(); await held(n); await release(n);
  await until(() => report() === 'R25_RETRY_READY');
  check('retry after capacity becomes available displays the successful report', !retry() && !section()?.querySelector('[role="alert"]') && calls().length === n + 1);

  toggle(); await flush();
  n = queue([{ hold: true, reply: busy }, { hold: true, reply: success('R25_REOPEN_READY') }]);
  toggle(); await held(n);
  toggle(); await flush();
  toggle(); await held(n + 1);
  await release(n + 1); await until(() => report() === 'R25_REOPEN_READY');
  await release(n);
  check('late busy from a closed replay cannot replace a newer successful open', report() === 'R25_REOPEN_READY' && !retry() && !section()?.querySelector('[role="alert"]'));

  toggle(); await flush();
  n = queue([{ hold: true, reply: success('R25_OLD_DATABASE') }, { hold: true, reply: success('R25_NEW_DATABASE') }]);
  toggle(); await held(n);
  const state = mock.getState();
  mock.patchState({ cardsDb: { ...state.cardsDb, revision: (state.cardsDb.revision || 0) + 1 } });
  await until(() => !section());
  toggle(); await held(n + 1); await release(n);
  check('database revision change invalidates the pending replay before it lands', !!section()?.querySelector('[role="status"]') && !report() && calls().length === n + 2);
  await release(n + 1); await until(() => report() === 'R25_NEW_DATABASE');
  check('a new replay uses the current source after invalidation', !retry() && report() === 'R25_NEW_DATABASE');

  const before = calls().length;
  for (let turn = 40; turn < 44; turn++) {
    const state = mock.getState();
    mock.patchState({ game: { ...state.game, turn } });
    await flush();
  }
  check('unrelated hot frames retain the report without reloading', report() === 'R25_NEW_DATABASE' && calls().length === before, { before, after: calls().length });
  const errors = { unhandled: window.__HM_UNHANDLED__, logs: window.__HM_RLOG__ };
  check('no renderer errors or invalid host replies', !errors.unhandled.length && !errors.logs.length, errors);
  return results;
})()
