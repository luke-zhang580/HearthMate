// R25-06: execute against the shipped WASM; only host replies are scripted.
(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  const flush = async () => { await frame(); await frame(); };
  const results = [];
  const until = async predicate => {
    const start = performance.now();
    while (!predicate()) {
      if (performance.now() - start > 5000) throw Error('card-details wait after ' + (results.at(-1)?.name || 'setup'));
      await frame();
    }
  };
  const calls = cmd => window.__HM_CALLS__.filter(call => call.cmd === cmd);
  const queue = (cmd, steps) => {
    const n = calls(cmd).length;
    window.__HM_SCRIPT__[cmd] = [...Array(n).fill(null), ...steps];
    return n;
  };
  const held = n => until(() => !!window.__HM_HELD__[`get_card_details#${n}`]);
  const release = async n => {
    if (!window.__HM_RELEASE__('get_card_details', n)) throw Error('missing held details ' + n);
    await flush();
  };
  const check = (name, pass, detail = null) => results.push({ name, pass: !!pass, detail });
  const mock = window.__HM_MOCK__;
  const overlay = window.__TAURI_INTERNALS__.metadata.currentWebview.label !== 'main';
  const pop = () => document.getElementById(overlay ? 'card-pop' : 'main-card-pop');
  const shown = () => !!pop() && !pop().classList.contains('hidden');
  const marker = name => !!pop()?.querySelector(`[data-card-name="${name}"]`);
  const reply = name => ({ hold: true, reply: { card: null, parents: [], related: [{ cardId: name, name, cost: 1 }], dynamic: null } });
  const key = name => window.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true }));

  if (!overlay) {
    document.querySelector('.nav-btn[data-tab="decklib"]').click();
    await until(() => document.getElementById('builder-load-code'));
    const cards = [1, 2].map(id => ({ dbfId: id, count: 1, cardId: `R25_CARD_${id}`, name: `R25 Card ${id}`, cost: 1,
      rarity: 'COMMON', cardClass: 'NEUTRAL', standardLegal: true, runeCost: { blood: 0, frost: 0, unholy: 0 }, deckEligible: true }));
    queue('decode_deck', [{ reply: { ok: true, error: null, format: 2, heroes: [637], heroClass: 'MAGE', cards, sideboards: [] } }]);
    const input = document.getElementById('builder-load-code');
    input.value = 'R25_DETAILS'; input.dispatchEvent(new Event('input', { bubbles: true }));
    document.getElementById('btn-builder-load').click();
    await until(() => document.querySelectorAll('#builder-list [data-card-id]').length === 2);
  }
  const selector = overlay ? '#deck-body [data-card-id]' : '#builder-list [data-card-id]';
  await until(() => new Set([...document.querySelectorAll(selector)].map(row => row.dataset.cardId)).size >= 2);
  const ids = [...new Set([...document.querySelectorAll(selector)].map(row => row.dataset.cardId))].slice(0, 2);
  const focus = id => {
    const row = [...document.querySelectorAll(selector)].find(row => row.dataset.cardId === id);
    if (!row) throw Error('missing anchor ' + id);
    key('Tab'); // Clear the pointer-focus guard before taking the keyboard path.
    row.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
  };
  const revision = () => {
    const state = mock.getState();
    mock.patchState({ cardsDb: { ...state.cardsDb, revision: (state.cardsDb.revision || 0) + 1 } });
  };

  let n = queue('get_card_details', [reply('R25_A_OLD'), reply('R25_B_CURRENT')]);
  focus(ids[0]); await held(n);
  focus(ids[1]); await held(n + 1);
  await release(n + 1); await until(() => marker('R25_B_CURRENT'));
  await release(n);
  check('newer card wins over an older card reply', shown() && marker('R25_B_CURRENT') && !marker('R25_A_OLD'), calls('get_card_details').slice(n));

  key('Control'); await flush();
  check('pinning keeps the current details', shown() && pop().classList.contains('is-pinned') && marker('R25_B_CURRENT'));
  n = queue('get_card_details', [reply('R25_OLD_SOURCE'), reply('R25_CURRENT_SOURCE')]);
  revision(); await held(n);
  const state = mock.getState(), lang = state.lang === 'zh-CN' ? 'en-US' : 'zh-CN';
  mock.patchState({ lang, settings: { ...state.settings, lang } });
  await held(n + 1);
  await release(n + 1); await until(() => marker('R25_CURRENT_SOURCE'));
  await release(n);
  check('language and database revision reject a stale reply for the same pinned card', shown() && pop().classList.contains('is-pinned') && marker('R25_CURRENT_SOURCE') && !marker('R25_OLD_SOURCE'), calls('get_card_details').slice(n));

  const beforeHot = calls('get_card_details').length;
  for (let frame = 0; frame < 4; frame++) {
    const state = mock.getState();
    mock.patchState({ seq: state.seq + 1 });
    await flush();
  }
  check('sequence-only frames do not refetch unchanged card details', calls('get_card_details').length === beforeHot && marker('R25_CURRENT_SOURCE'), { before: beforeHot, after: calls('get_card_details').length });

  // Game fields that neither window projects (think timers) leave the projected frame unchanged.
  const beforeHidden = calls('get_card_details').length;
  for (let frame = 0; frame < 3; frame++) {
    const state = mock.getState();
    mock.patchState({ game: { ...state.game, myThinkSec: (state.game.myThinkSec || 0) + 1 } });
    await flush();
  }
  check('unprojected game fields do not refetch card details', calls('get_card_details').length === beforeHidden && marker('R25_CURRENT_SOURCE'), { before: beforeHidden, after: calls('get_card_details').length });

  // A new turn is a gameplay change: the overlay refetches the shown card once (the main window shows no live pools),
  // and an identical reply must not rebuild the rendered details.
  const beforeTurn = calls('get_card_details').length;
  queue('get_card_details', [{ reply: reply('R25_CURRENT_SOURCE').reply }]);
  pop().querySelector('[data-card-name="R25_CURRENT_SOURCE"]').dataset.probe = 'kept';
  {
    const state = mock.getState();
    mock.patchState({ game: { ...state.game, turn: (state.game.turn || 0) + 1 } });
  }
  if (overlay) await until(() => calls('get_card_details').length > beforeTurn);
  await flush(); await flush();
  const turnCalls = calls('get_card_details').length - beforeTurn;
  check('a new turn refetches the shown card in the overlay only', turnCalls === (overlay ? 1 : 0) && marker('R25_CURRENT_SOURCE'), { overlay, calls: turnCalls });
  check('an identical refetch keeps the rendered details', !!pop().querySelector('[data-probe="kept"]'));

  n = queue('get_card_details', [reply('R25_AFTER_CLOSE')]);
  revision(); await held(n);
  pop().querySelector('.pop-pin-hint').click(); await flush();
  await release(n);
  check('closing drops the late reply without reopening', !shown() && !marker('R25_AFTER_CLOSE'));

  n = queue('get_card_details', [reply('R25_PREVIOUS_OPEN'), reply('R25_REOPENED')]);
  focus(ids[1]); await held(n);
  key('Control'); await flush();
  pop().querySelector('.pop-pin-hint').click(); await flush();
  focus(ids[1]); await held(n + 1);
  await release(n + 1); await until(() => marker('R25_REOPENED'));
  await release(n);
  check('reopening the same card rejects the previous session reply', shown() && marker('R25_REOPENED') && !marker('R25_PREVIOUS_OPEN'));
  const errors = { unhandled: window.__HM_UNHANDLED__, logs: window.__HM_RLOG__ };
  check('no renderer errors or invalid host replies', !errors.unhandled.length && !errors.logs.length, errors);
  return results;
})()
