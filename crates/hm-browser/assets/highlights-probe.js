// Browser measurements for real host highlight captures. Card identities and replies come from the fixture.
(() => {
const LOCATORS = {
  'me.hand': (id) => `section[data-card-side="me"][data-card-zone="hand"][data-card-id="${id}"]`,
  'me.deck.main': (id) => `#deck-panel [data-deck-main="1"][data-card-id="${id}"]`,
  'me.deck.gained': (id) => `#deck-panel [data-deck-gained="1"][data-card-id="${id}"]`,
  'me.board': (id) => `#deck-panel .play-order-block [data-card-id="${id}"]`,
  'me.deck.top': (id) => `#deck-panel [data-deck-known="top"][data-card-id="${id}"]`,
  'me.deck.bottom': (id) => `#deck-panel [data-deck-known="bottom"][data-card-id="${id}"]`,
  'me.spare': (id) => `#deck-panel .sideboard-block [data-card-id="${id}"], #deck-panel .sideboard-drawer [data-card-id="${id}"]`,
  'me.discover': (id) => `.discover-block [data-card-id="${id}"]`,
  'me.grave': (id) => `#deck-panel .grave-block [data-card-id="${id}"]`,
  'opp.board': (id) => `#opp-panel .play-order-block [data-card-id="${id}"]`,
};
function locate(spec) {
  const [kind, id] = spec.split(':');
  const f = LOCATORS[kind];
  if (!f) throw new Error(`unknown locator ${spec}`);
  return f(id);
}


  const snapshot = () => (() => {
  const path = (el) => {
    const parts = [];
    for (let n = el; n && n.nodeType === 1 && n !== document.body; n = n.parentElement) {
      if (n.id) { parts.unshift('#' + n.id); break; }
      let i = 1; for (let p = n.previousElementSibling; p; p = p.previousElementSibling) if (p.tagName === n.tagName) i++;
      const cls = [...n.classList].filter((c) => !/^synergy/.test(c)).slice(0, 2).map((c) => '.' + c).join('');
      parts.unshift(n.tagName.toLowerCase() + cls + ':nth-of-type(' + i + ')');
    }
    return parts.join(' > ');
  };
  return [...document.querySelectorAll('[data-card-id]')].map((el) => {
    const owner = el.closest('[data-card-side]');
    const po = el.closest('.play-order-block');
    const a = (k) => el.getAttribute(k);
    const zone = po ? 'board' : a('data-card-zone') === 'hand' ? 'hand'
      : (a('data-deck-main') === '1' || a('data-deck-gained') === '1' || ['top', 'bottom'].includes(a('data-deck-known'))) ? 'deck' : null;
    return {
      cardId: a('data-card-id'), tag: el.tagName.toLowerCase(), text: (el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 40),
      section: (() => { for (let p = el.previousElementSibling; p; p = p.previousElementSibling) if (p.classList.contains('sep')) return (p.textContent || '').trim().slice(0, 30); return null; })(),
      side: owner ? owner.getAttribute('data-card-side') : null,
      owner: owner ? (owner.id ? '#' + owner.id : owner.tagName.toLowerCase() + '.' + [...owner.classList].join('.')) : null,
      zone, classes: el.className && typeof el.className === 'string' ? el.className : '',
      synergy: el.classList.contains('synergy'), src: el.classList.contains('synergy-src'), locked: el.classList.contains('synergy-locked'),
      attrs: { deckMain: a('data-deck-main'), deckGained: a('data-deck-gained'), deckKnown: a('data-deck-known'), cardZone: a('data-card-zone'), entityId: a('data-entity-id') },
      path: path(el),
    };
  });
})();
  const box = spec => {
    const el=document.querySelector(locate(spec));
    if(!el) throw new Error('missing anchor '+spec);
    el.scrollIntoView({block:'center'});
    const r=el.getBoundingClientRect();
    const x=r.left+Math.min(r.width/2,40),y=r.top+r.height/2;
    return {x,y,hit:el.contains(document.elementFromPoint(x,y))};
  };
  const unfold = () => {
    const heads=[...document.querySelectorAll('.play-order-head[aria-expanded="false"], .sideboard-head[aria-expanded="false"], .grave-head[aria-expanded="false"], .sideboard-trigger[aria-expanded="false"]')];
    heads.forEach(h=>h.click());return heads.length;
  };
  const detailsCalls=()=> (window.__HM_CALLS__||[]).filter(c=>c.cmd==='get_card_details');
  const state = () => ({nodes:snapshot(), calls:detailsCalls(), pop:{pinned:!!document.querySelector('#card-pop.is-pinned'),highlight:document.querySelectorAll('#card-pop .pop-highlight').length,dynamic:document.querySelectorAll('#card-pop .pop-genpool').length,parts:document.querySelectorAll('#card-pop [data-assemble-half]').length}});
  const corrupt = spec => {
    const els=[...document.querySelectorAll(locate(spec))];
    if(!els.length) throw new Error('missing negative-control target '+spec);
    const prior=els.map(el=>el.classList.contains('synergy'));
    els.forEach(el=>el.classList.add('synergy'));
    const out=state();
    els.forEach((el,i)=>el.classList.toggle('synergy',prior[i]));
    return out;
  };
  window.__hmD63={locate,snapshot,box,unfold,detailsCalls,state,corrupt};
})();
