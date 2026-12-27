// Execute against the shipped WASM; only host replies are scripted.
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
  const overlay = window.__TAURI_INTERNALS__.metadata.currentWebview.label !== 'main';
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
  await until(() => document.querySelector(selector));
  const row = document.querySelector(selector);
  const before = calls('get_card_details').length;
  row.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
  for (const type of ['mouseover', 'click', 'contextmenu']) {
    row.dispatchEvent(new MouseEvent(type, { bubbles: true }));
  }
  await new Promise(resolve => setTimeout(resolve, 450));
  await flush();
  const popups = document.querySelectorAll('#main-card-pop, #card-pop, #hm-played-pool').length;
  const requests = calls('get_card_details').length - before;
  if (!overlay) {
    return [{ pass: popups === 0 && requests === 0, popups, requests }];
  }
  queue('get_card_details', [{
    reply: {
      card: { cardId: 'TOY_330', name: '奇利亚斯豪华版3000型', cost: 4 },
      parents: [],
      related: [{ cardId: 'TOY_330t5', name: '计数模块', cost: 4 }],
      relatedGroups: [{ labelKey: 'pop.related', cards: [{ cardId: 'TOY_330t5', name: '计数模块', cost: 4 }] }],
      dynamic: null,
    },
  }]);
  row.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
  await new Promise(resolve => setTimeout(resolve, 200));
  row.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
  await until(() => {
    const pool = document.getElementById('hm-pool-tooltip');
    return !!pool && !pool.hidden && !!pool.querySelector('.hm-pool-main') && !!pool.querySelector('.hm-pool-side');
  });
  return [{ pass: popups === 0, popups, requests }];
})()
