// Native save dialogs are host boundaries here; shipped WASM owns loading/focus/lifecycle.
(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  const flush = async () => { await frame(); await frame(); };
  const results = [], errors = [];
  window.addEventListener('error', e => errors.push(String(e.message)));
  window.addEventListener('unhandledrejection', e => errors.push(String(e.reason)));
  const check = (name, pass, detail = null) => results.push({ name, pass: !!pass, detail });
  const until = async predicate => {
    const start = performance.now();
    while (!predicate()) {
      if (performance.now() - start > 5000) throw Error('export focus wait after ' + (results.at(-1)?.name || 'setup'));
      await frame();
    }
  };
  const calls = cmd => window.__HM_CALLS__.filter(x => x.cmd === cmd);
  const queue = (cmd, steps) => {
    const n = calls(cmd).length;
    window.__HM_SCRIPT__[cmd] = [...Array(n).fill(null), ...steps];
    return n;
  };
  const held = (cmd, n) => until(() => !!window.__HM_HELD__[`${cmd}#${n}`]);
  const release = async (cmd, n) => {
    if (!window.__HM_RELEASE__(cmd, n)) throw Error('missing held export ' + cmd);
    await flush();
  };
  // The legacy generic mock omits shareCard; supply the required host projection for this one-game fixture.
  const summary = await window.__TAURI__.core.invoke('get_match_summary', { query: {} });
  summary.shareCard = { rate: 100, rateTone: 'wr-high', lowSample: true, bgGames: 0, bgOnly: false,
    classes: [], months: [], bgHeroes: [], bgPlaces: [], bgWinCut: 4 };
  const summaryStart = queue('get_match_summary', Array.from({ length: 32 }, () => ({ reply: summary })));
  const replay = () => [...document.querySelectorAll('.match-detail-content button')].find(x => /导出回放|Export replay/i.test(x.textContent));
  const content = () => document.getElementById('content');
  const focus = () => ({ tag: document.activeElement.tagName, id: document.activeElement.id, text: document.activeElement.textContent.slice(0, 70) });
  const enter = async () => {
    document.querySelector('.nav-btn[data-tab="matches"]').click();
    await until(() => document.querySelector('tr.match-row') && !document.getElementById('btn-share-image')?.disabled);
    if (!replay()) document.querySelector('tr.match-row').click();
    await until(replay);
    await flush();
  };
  const specs = [
    { label: 'csv', cmd: 'export_matches_csv', button: () => document.getElementById('btn-export-csv') },
    { label: 'share', cmd: 'save_share_image', button: () => document.getElementById('btn-share-image') },
    { label: 'replay', cmd: 'export_match_replay', button: replay },
  ];
  for (const { label, cmd, button } of specs) {
    await enter();
    for (const [kind, reply] of [['cancel', { ok: false, error: 'cancel' }], ['saved', { ok: true, path: 'C:\\exports\\result' }], ['refused', { ok: false, error: 'write' }], ['rejected', null]]) {
      const b = button(); b.focus();
      const n = queue(cmd, [{ hold: true, ...(reply ? { reply } : { fail: 'reject' }) }]);
      b.click(); await held(cmd, n); await flush();
      b.dispatchEvent(new MouseEvent('click', { bubbles: true })); await flush();
      check(`${label} ${kind} is disabled and single flight`, b.disabled && b.classList.contains('is-loading') && document.activeElement === document.body && calls(cmd).length === n + 1, { disabled: b.disabled, focus: focus(), calls: calls(cmd).length - n });
      if (kind === 'cancel') {
        const args = calls(cmd).at(-1).args;
        const payloadOk = label === 'csv' ? args.opts.includeArchived === false && args.opts.preserveRealNames === false && !!args.opts.filter
          : label === 'replay' ? args.payload.key === document.querySelector('tr.match-row').dataset.matchKey && args.payload.preserveRealNames === false
          : args.dataUrl.startsWith('data:image/png;base64,') && args.dataUrl.length > 1000;
        check(`${label} keeps the production export payload`, payloadOk, label === 'share' ? { prefix: args.dataUrl.slice(0, 22), length: args.dataUrl.length } : args);
      }
      content().scrollTo({ top: 0, behavior: 'instant' }); await flush();
      const top = content().scrollTop;
      await release(cmd, n); await until(() => !b.disabled); await flush();
      check(`${label} ${kind} restores focus without scrolling`, document.activeElement === b && !b.classList.contains('is-loading') && content().scrollTop === top, { focus: focus(), top, afterTop: content().scrollTop });
    }
    const b = button(); b.focus();
    let n = queue(cmd, [{ hold: true, reply: { ok: false, error: 'cancel' } }]);
    b.click(); await held(cmd, n); await flush();
    const other = document.getElementById('match-filter-mode'); other.focus();
    await release(cmd, n); await until(() => !b.disabled); await flush();
    check(`${label} preserves focus moved while waiting`, document.activeElement === other, focus());

    b.focus(); n = queue(cmd, [{ hold: true, reply: { ok: false, error: 'cancel' } }]);
    b.click(); await held(cmd, n); await flush();
    const destination = label === 'replay' ? document.querySelector('tr.match-row') : document.querySelector('.nav-btn[data-tab="status"]');
    destination.focus(); destination.click(); await flush();
    const active = document.activeElement;
    check(`${label} pending trigger is removed by closing its view`, !b.isConnected);
    await release(cmd, n); await flush();
    check(`${label} late result leaves destination focus intact`, document.activeElement === active && !b.isConnected, focus());
  }
  check('all export completions avoid asynchronous runtime errors', errors.length === 0, errors);
  check('all summaries used the required host share projection', calls('get_match_summary').length - summaryStart <= 32);
  return results;
})()
