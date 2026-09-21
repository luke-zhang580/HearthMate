/**
 * 明细行时间轴与逐步回放：游标/自动播放/局部 DOM 更新，不碰列表与图表。
 */
import { t, fmt } from '../shared/i18n.js';
import { countPlaysByCard, playsThroughStep } from '../../../shared/matches.js';
import { setTip } from '../ui/tip.js';
import { st } from './state.js';
import { matchRecordKey } from './filters.js';
import { syncMatchesReplayFp } from './fingerprint.js';

function replayButton(iconName: string, label: string): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'btn secondary';
  const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  icon.setAttribute('class', 'ic');
  icon.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `#${iconName}`);
  icon.append(use);
  const labelEl = document.createElement('span');
  labelEl.textContent = label;
  button.append(icon, labelEl);
  return button;
}

function setReplayButtonText(button: HTMLButtonElement, text: string): void {
  const label = button.querySelector('span');
  if (label) label.textContent = text;
}

/** 出牌列表；旧记录无数据时显示占位 */
export function renderPlayedList(
  cards: { cardId: string; name: string; count: number }[] | undefined,
): HTMLElement {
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
    li.textContent = `${c.name} ×${c.count}`; // playedCardLine
    setTip(li, c.name);
    ul.append(li);
  }
  return ul;
}

export function stopMatchReplayPlay(): void {
  if (st.matchReplayPlayTimer != null) {
    window.clearInterval(st.matchReplayPlayTimer);
    st.matchReplayPlayTimer = null;
  }
  st.matchReplayPlayKey = '';
}

function isMatchesTabActive(): boolean {
  return !!document.querySelector('#tab-matches.active');
}

function findMatchByKey(recordKey: string): MatchRecord | undefined {
  return st.matchesCache.find((m) => matchRecordKey(m) === recordKey);
}

function findMatchDetailRow(recordKey: string): HTMLTableRowElement | null {
  return (
    [...document.querySelectorAll<HTMLTableRowElement>('tr.match-detail-row')].find(
      (row) => row.dataset.matchKey === recordKey,
    ) ?? null
  );
}

function findMatchTimeline(recordKey: string): HTMLElement | null {
  return findMatchDetailRow(recordKey)?.querySelector('.match-timeline') ?? null;
}

function fillReplayThrough(
  through: HTMLElement,
  events: readonly MatchTimelinePlay[],
  step: number,
): void {
  through.replaceChildren();
  const head = document.createElement('div');
  head.className = 'hint';
  head.textContent = t('matches.replayThrough');
  through.append(head);
  for (const side of ['me', 'opp'] as const) {
    const cards = countPlaysByCard(playsThroughStep(events, step, side));
    if (!cards.length) continue;
    const label = document.createElement('div');
    label.className = 'hint';
    label.textContent = side === 'me' ? t('matches.replayMine') : t('matches.replayOpp');
    through.append(label, renderPlayedList(cards));
  }
}

/** 只滚时间轴列表，不带动 #content */
function scrollReplayCurrentIntoView(wrap: HTMLElement, playEl: HTMLElement | undefined): void {
  const list = wrap.querySelector<HTMLElement>('.match-timeline-list');
  if (!list || !playEl) return;
  const listRect = list.getBoundingClientRect();
  const playRect = playEl.getBoundingClientRect();
  const relTop = playRect.top - listRect.top + list.scrollTop;
  const relBottom = relTop + playEl.offsetHeight;
  if (relTop < list.scrollTop) list.scrollTop = relTop;
  else if (relBottom > list.scrollTop + list.clientHeight) {
    list.scrollTop = relBottom - list.clientHeight;
  }
}

function replayBarEl<T extends HTMLElement>(wrap: HTMLElement, role: string): T | null {
  return wrap.querySelector<T>(`[data-replay="${role}"]`);
}

/** 步进态：只改该展开行时间轴高亮 / 控件 / 累计出牌，不碰列表与图表 */
export function applyMatchReplayDom(recordKey: string): boolean {
  const wrap = findMatchTimeline(recordKey);
  const events = findMatchByKey(recordKey)?.timeline;
  if (!wrap || !events?.length || !st.matchReplayStep.has(recordKey)) return false;
  const step = Math.max(0, Math.min(events.length - 1, st.matchReplayStep.get(recordKey)!));
  const plays = [...wrap.querySelectorAll<HTMLElement>('.match-timeline-play')];
  if (plays.length !== events.length) return false;
  const prev = replayBarEl<HTMLButtonElement>(wrap, 'prev');
  const next = replayBarEl<HTMLButtonElement>(wrap, 'next');
  const pos = replayBarEl<HTMLElement>(wrap, 'pos');
  const play = replayBarEl<HTMLButtonElement>(wrap, 'play');
  if (!prev || !next || !pos || !play) return false;
  plays.forEach((row, i) => {
    row.classList.toggle('dim', i > step);
    row.classList.toggle('current', i === step);
  });
  prev.disabled = step <= 0;
  next.disabled = step >= events.length - 1;
  pos.textContent = fmt('matches.replayStep', { n: step + 1, total: events.length });
  const playing = st.matchReplayPlayKey === recordKey && st.matchReplayPlayTimer != null;
  setReplayButtonText(play, playing ? t('matches.replayPause') : t('matches.replayPlay'));
  const jump = replayBarEl<HTMLSelectElement>(wrap, 'jump');
  const currentTurn = events[step]?.turn;
  if (jump && currentTurn != null) jump.value = String(currentTurn);
  let through = wrap.querySelector<HTMLElement>('.match-replay-through');
  if (!through) {
    through = document.createElement('div');
    through.className = 'match-replay-through';
    wrap.append(through);
  }
  fillReplayThrough(through, events, step);
  scrollReplayCurrentIntoView(wrap, plays[step]);
  syncMatchesReplayFp();
  return true;
}

/** 进入/退出逐步回放：只替换该行 .match-timeline */
function replaceMatchTimeline(recordKey: string): boolean {
  const rec = findMatchByKey(recordKey);
  const detail = findMatchDetailRow(recordKey);
  if (!detail || !rec) {
    syncMatchesReplayFp();
    return false;
  }
  const next = renderMatchTimeline(rec.timeline, recordKey);
  const old = detail.querySelector('.match-timeline');
  if (old && next) old.replaceWith(next);
  else if (old && !next) old.remove();
  else if (!old && next) {
    const actions = detail.querySelector('.btn-row');
    const td = detail.querySelector('td.match-detail');
    if (actions) actions.before(next);
    else td?.prepend(next);
  }
  syncMatchesReplayFp();
  return true;
}

function refreshMatchReplayRow(recordKey: string, structural: boolean): void {
  const ok = structural ? replaceMatchTimeline(recordKey) : applyMatchReplayDom(recordKey);
  if (ok) return;
  if (!structural && replaceMatchTimeline(recordKey)) return;
  syncMatchesReplayFp();
}

export function setMatchReplayStep(recordKey: string, rawStep: number): void {
  const events = findMatchByKey(recordKey)?.timeline;
  if (!events?.length) return;
  const wasStepping = st.matchReplayStep.has(recordKey);
  st.matchReplayStep.set(recordKey, Math.max(0, Math.min(events.length - 1, rawStep)));
  st.matchReplayFocus = recordKey;
  refreshMatchReplayRow(recordKey, !wasStepping);
}

function tickMatchReplayPlay(recordKey: string): void {
  if (!isMatchesTabActive()) {
    stopMatchReplayPlay();
    applyMatchReplayDom(recordKey);
    return;
  }
  if (!st.expandedMatchKeys.has(recordKey)) {
    stopMatchReplayPlay();
    syncMatchesReplayFp();
    return;
  }
  const events = findMatchByKey(recordKey)?.timeline;
  if (!events?.length) {
    stopMatchReplayPlay();
    syncMatchesReplayFp();
    return;
  }
  const cur = st.matchReplayStep.get(recordKey) ?? 0;
  if (cur >= events.length - 1) {
    stopMatchReplayPlay();
    if (!applyMatchReplayDom(recordKey)) replaceMatchTimeline(recordKey);
    return;
  }
  st.matchReplayStep.set(recordKey, cur + 1);
  if (!applyMatchReplayDom(recordKey)) {
    stopMatchReplayPlay();
    syncMatchesReplayFp();
  }
}

function startMatchReplayPlay(recordKey: string): void {
  const prevKey = st.matchReplayPlayKey;
  stopMatchReplayPlay();
  if (prevKey && prevKey !== recordKey) applyMatchReplayDom(prevKey);
  st.matchReplayPlayKey = recordKey;
  st.matchReplayPlayTimer = window.setInterval(() => {
    tickMatchReplayPlay(recordKey);
  }, 900);
  applyMatchReplayDom(recordKey);
}

function toggleMatchReplay(recordKey: string): void {
  if (st.matchReplayStep.has(recordKey)) {
    stopMatchReplayPlay();
    st.matchReplayStep.delete(recordKey);
    if (st.matchReplayFocus === recordKey) st.matchReplayFocus = '';
  } else {
    st.matchReplayStep.set(recordKey, 0);
    st.matchReplayFocus = recordKey;
  }
  refreshMatchReplayRow(recordKey, true);
}

export function renderMatchTimeline(
  events: MatchTimelinePlay[] | undefined,
  recordKey?: string,
): HTMLElement | null {
  if (!events) return null;
  const wrap = document.createElement('div');
  wrap.className = 'match-timeline';
  const title = document.createElement('h3');
  title.textContent = t('matches.timeline');
  wrap.append(title);
  if (events.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'hint';
    empty.textContent = t('matches.timelineEmpty');
    wrap.append(empty);
    return wrap;
  }
  const stepping = recordKey != null && st.matchReplayStep.has(recordKey);
  const step = stepping
    ? Math.max(0, Math.min(events.length - 1, st.matchReplayStep.get(recordKey)!))
    : -1;
  if (recordKey) {
    const bar = document.createElement('div');
    bar.className = 'match-replay-bar';
    const toggle = replayButton('i-play', stepping ? t('matches.replayAll') : t('matches.replay'));
    toggle.addEventListener('click', () => {
      toggleMatchReplay(recordKey);
    });
    bar.append(toggle);
    if (stepping) {
      const prev = replayButton('i-chevron-left', t('matches.replayPrev'));
      prev.dataset.replay = 'prev';
      prev.disabled = step <= 0;
      prev.addEventListener('click', () => {
        setMatchReplayStep(recordKey, (st.matchReplayStep.get(recordKey) ?? 0) - 1);
      });
      const next = replayButton('i-chevron-right', t('matches.replayNext'));
      next.dataset.replay = 'next';
      next.disabled = step >= events.length - 1;
      next.addEventListener('click', () => {
        setMatchReplayStep(recordKey, (st.matchReplayStep.get(recordKey) ?? 0) + 1);
      });
      const pos = document.createElement('span');
      pos.className = 'hint';
      pos.dataset.replay = 'pos';
      pos.textContent = fmt('matches.replayStep', { n: step + 1, total: events.length });
      bar.append(prev, next, pos);
      const turns = [...new Set(events.map((ev) => ev.turn))];
      if (turns.length > 1) {
        const jump = document.createElement('select');
        jump.dataset.replay = 'jump';
        jump.setAttribute('aria-label', t('matches.replayTurn'));
        for (const turn of turns) {
          const opt = document.createElement('option');
          opt.value = String(turn);
          opt.textContent = fmt('matches.timelineTurn', { n: turn });
          jump.append(opt);
        }
        const currentTurn = events[step]?.turn;
        if (currentTurn != null) jump.value = String(currentTurn);
        jump.addEventListener('change', () => {
          const want = Number(jump.value);
          const idx = (findMatchByKey(recordKey)?.timeline ?? events).findIndex(
            (ev) => ev.turn === want,
          );
          if (idx >= 0) setMatchReplayStep(recordKey, idx);
        });
        bar.append(jump);
      }
      const playing = st.matchReplayPlayKey === recordKey && st.matchReplayPlayTimer != null;
      const play = replayButton(
        'i-timer',
        playing ? t('matches.replayPause') : t('matches.replayPlay'),
      );
      play.dataset.replay = 'play';
      play.addEventListener('click', () => {
        const nowPlaying = st.matchReplayPlayKey === recordKey && st.matchReplayPlayTimer != null;
        if (nowPlaying) {
          stopMatchReplayPlay();
          applyMatchReplayDom(recordKey);
          return;
        }
        startMatchReplayPlay(recordKey);
      });
      bar.append(play);
    }
    wrap.append(bar);
  }
  const list = document.createElement('div');
  list.className = 'match-timeline-list';
  let lastTurn = Number.NaN;
  events.forEach((ev, i) => {
    if (ev.turn !== lastTurn) {
      lastTurn = ev.turn;
      const turn = document.createElement('div');
      turn.className = 'match-timeline-turn';
      turn.textContent = fmt('matches.timelineTurn', { n: ev.turn });
      if (recordKey) {
        turn.tabIndex = 0;
        const jumpTurn = () => setMatchReplayStep(recordKey, i);
        turn.addEventListener('click', jumpTurn);
        turn.addEventListener('keydown', (e) => {
          if (e.key !== 'Enter' && e.key !== ' ') return;
          e.preventDefault();
          jumpTurn();
        });
      }
      list.append(turn);
    }
    const row = document.createElement('div');
    row.className = 'match-timeline-play ' + (ev.side === 'me' ? 'me' : 'opp');
    if (stepping && i > step) row.classList.add('dim');
    if (stepping && i === step) row.classList.add('current');
    row.dataset.cardId = ev.cardId;
    const side = document.createElement('span');
    side.className = 'side';
    side.textContent = ev.side === 'me' ? t('matches.timelineMe') : t('matches.timelineOpp');
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = ev.name;
    row.append(side, name);
    list.append(row);
  });
  wrap.append(list);
  if (stepping) {
    const through = document.createElement('div');
    through.className = 'match-replay-through';
    fillReplayThrough(through, events, step);
    wrap.append(through);
  }
  return wrap;
}
