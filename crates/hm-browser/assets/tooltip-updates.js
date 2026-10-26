// Real WASM delegates; synthetic DOM pointer events isolate updates from pointer geometry.
// Main-window language changes use the real metric component and current repository dictionaries.
(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  const flush = async () => { await frame(); await frame(); };
  const results = [];
  const check = (name, pass, detail) => results.push({ name, pass: !!pass, detail });
  const until = async predicate => {
    const start = performance.now();
    while (!predicate()) {
      if (performance.now() - start > 5000) throw Error('tooltip wait after ' + (results.at(-1)?.name || 'setup'));
      await frame();
    }
  };
  const tip = () => document.getElementById('hm-tip');
  const shown = () => !!tip() && !tip().hidden && tip().classList.contains('show');
  const snapshot = anchor => ({ title: anchor.getAttribute('title'), dataTip: anchor.getAttribute('data-tip'),
    text: tip()?.textContent, shown: shown(), connected: anchor.isConnected });
  const over = anchor => anchor.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
  const out = anchor => anchor.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
  const mock = window.__HM_MOCK__;
  const overlay = window.__TAURI_INTERNALS__.metadata.currentWebview.label !== 'main';

  if (!overlay) {
    document.querySelector('.nav-btn[data-tab="matches"]').click();
    await until(() => !!document.getElementById('matches-games')?.getAttribute('data-tip'));
    const anchor = document.getElementById('matches-games');
    for (const [from, to] of [['zh-CN', 'en-US'], ['en-US', 'zh-CN']]) {
      const language = async lang => {
        const state = mock.getState();
        mock.patchState({ lang, settings: { ...state.settings, lang }, i18n: window.__HM_TIP_DICT__[lang] });
        await until(() => anchor.getAttribute('data-tip') === window.__HM_TIP_DICT__[lang]['stats.activeScopeHint']);
        await flush();
      };
      await language(from);
      const expected = window.__HM_TIP_DICT__[to]['stats.activeScopeHint'];
      const before = snapshot(anchor);
      check(from + ' unhovered title follows locale', before.title === before.dataTip, before);
      over(anchor); await until(shown);
      await language(to);
      const changed = snapshot(anchor);
      check(from + ' to ' + to + ' updates the hovered metric without a native bubble',
        document.getElementById('matches-games') === anchor && changed.title === null && changed.dataTip === expected && changed.text === expected, changed);
      out(anchor); await flush();
      const after = snapshot(anchor);
      check(to + ' metric restores current title after leaving', !after.shown && after.title === expected, after);
    }
    over(anchor); await until(shown);
    mock.emit('focus-main', { tab: 'status' });
    await until(() => !anchor.isConnected && !!document.getElementById('tab-status'));
    anchor.setAttribute('title', 'detached page title'); await flush();
    let gone = snapshot(anchor);
    check('host deep-link hides the open tooltip and releases its detached anchor', !gone.shown && !gone.connected && gone.title === 'detached page title', gone);
    mock.emit('focus-main', { tab: 'matches' });
    await until(() => !!document.getElementById('matches-games')?.getAttribute('data-tip'));
    const pending = document.getElementById('matches-games');
    over(pending); mock.emit('focus-main', { tab: 'status' });
    await until(() => !pending.isConnected);
    await new Promise(resolve => setTimeout(resolve, 450));
    gone = snapshot(pending);
    check('host deep-link cancels a tooltip still waiting to appear', !gone.shown && !gone.connected, gone);
  }

  // These probes exercise the installed delegate, not a JavaScript copy of its implementation.
  const anchor = document.createElement('button');
  anchor.id = 'r25-tip-update-probe';
  anchor.textContent = 'Tooltip update probe';
  anchor.style.cssText = 'position:fixed;left:20px;top:200px';
  document.body.appendChild(anchor);
  const set = (text, native = text) => {
    anchor.setAttribute('data-tip', text);
    anchor.setAttribute('title', native);
  };
  set('before'); over(anchor); await until(shown);
  set('after'); await flush();
  let s = snapshot(anchor);
  check('attribute update repaints an open tooltip and keeps title suppressed', s.shown && s.text === 'after' && s.title === null, s);
  out(anchor); await flush();
  s = snapshot(anchor);
  check('leave restores the new title', !s.shown && s.title === 'after', s);

  // No microtask checkpoint separates the writes and leave: finish must drain pending mutations.
  set('pending old'); over(anchor);
  set('pending new'); out(anchor); await flush();
  s = snapshot(anchor);
  check('same-task update and leave preserves the current title', !s.shown && s.title === 'pending new', s);

  set('clear while arming'); over(anchor);
  anchor.removeAttribute('data-tip'); anchor.removeAttribute('title'); out(anchor);
  await new Promise(resolve => setTimeout(resolve, 450));
  s = snapshot(anchor);
  check('same-task clear cancels the delayed tooltip and does not restore a stale title', !s.shown && s.title === null && s.dataTip === null, s);

  set('clear visible'); over(anchor); await until(shown);
  anchor.removeAttribute('data-tip'); anchor.removeAttribute('title'); out(anchor); await flush();
  s = snapshot(anchor);
  check('same-task clear of an open tooltip leaves no native fallback', !s.shown && s.title === null, s);

  set('visual old', 'native fallback'); over(anchor); await until(shown);
  anchor.setAttribute('data-tip', 'visual new'); await flush();
  s = snapshot(anchor);
  check('changing only the custom template keeps its separate native fallback', s.shown && s.text === 'visual new' && s.title === null, s);
  out(anchor); await flush();
  s = snapshot(anchor);
  check('separate native fallback survives a custom-only update', !s.shown && s.title === 'native fallback', s);

  set('custom removed'); over(anchor); await until(shown);
  anchor.removeAttribute('data-tip'); anchor.setAttribute('title', 'native only'); await flush();
  s = snapshot(anchor);
  check('removing the custom template preserves an explicitly updated native title', !s.shown && s.title === 'native only', s);

  set('handoff old'); over(anchor); await until(shown);
  const next = document.createElement('button');
  next.textContent = 'Next tooltip anchor';
  next.style.cssText = 'position:fixed;left:20px;top:240px';
  next.setAttribute('data-tip', 'next anchor'); next.setAttribute('title', 'next anchor');
  document.body.appendChild(next);
  set('handoff current'); over(next);
  const restored = anchor.getAttribute('title');
  set('detached observer');
  await until(() => shown() && tip().textContent === 'next anchor');
  const previous = snapshot(anchor), current = snapshot(next);
  check('changing anchors flushes the old title and observes only the new anchor',
    restored === 'handoff current' && previous.title === 'detached observer' && current.title === null && current.text === 'next anchor',
    { restored, previous, current });
  out(next); await flush(); next.remove();

  anchor.removeAttribute('data-tip');
  anchor.setAttribute('data-tip-title', 'Old heading');
  anchor.setAttribute('data-tip-kv', JSON.stringify([['Count', '1']]));
  anchor.setAttribute('title', 'Old heading: 1');
  over(anchor); await until(shown);
  anchor.setAttribute('data-tip-title', 'New heading');
  anchor.setAttribute('data-tip-kv', JSON.stringify([['Count', '2']]));
  anchor.setAttribute('title', 'New heading: 2'); await flush();
  s = snapshot(anchor);
  check('heading and key-value templates update while hovered', s.shown && s.title === null && s.text === 'New headingCount2', s);
  anchor.removeAttribute('data-tip-kv');
  anchor.setAttribute('data-tip-legend', JSON.stringify([['i-info-f', 'New legend']]));
  anchor.setAttribute('title', 'New heading: New legend'); await flush();
  s = snapshot(anchor);
  check('switching to a legend replaces the prior template', s.shown && s.title === null && s.text === 'New headingNew legend' && tip().querySelectorAll('svg').length === 1, s);
  out(anchor); await flush();
  s = snapshot(anchor);
  check('leaving a changed template restores its current native title', !s.shown && s.title === 'New heading: New legend', s);
  anchor.removeAttribute('data-tip-title'); anchor.removeAttribute('data-tip-legend');

  set('keyboard old'); anchor.focus(); await until(shown);
  set('keyboard new'); await flush();
  s = snapshot(anchor);
  check('keyboard focus sees current custom text without a native bubble', document.activeElement === anchor && s.shown && s.text === 'keyboard new' && s.title === null, s);
  anchor.blur(); await flush();
  s = snapshot(anchor);
  check('focusout restores the current keyboard tooltip title', !s.shown && s.title === 'keyboard new', s);
  anchor.remove();
  const errors = { unhandled: window.__HM_UNHANDLED__, logs: window.__HM_RLOG__ };
  check('no renderer errors', !errors.unhandled.length && !errors.logs.length, errors);
  return results;
})()
