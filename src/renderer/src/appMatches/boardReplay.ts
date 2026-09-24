/**
 * 战绩明细行的「逐回合复盘」（WP-4E / F1-10）。
 *
 * 数据来自主进程 `get-match-replay`：对局结束时本机保存的 Power.log 片段，由 hm-core 重放出逐回合
 * 快照（双方生命 / 手牌 / 牌库 / 法力 / 场面 / 本回合打出；战棋是每轮的生命 / 酒馆等级 / 名次 /
 * 阵容）与一份文字战报。这里只渲染，不做任何推断；不上传、不含 AI。
 *
 * 状态按战绩键缓存在本模块：明细行随整表重建时，`renderMatchDetailRow` 调
 * `renderBoardReplaySection` 原样恢复（加载中 / 失败 / 当前回合）。
 */
import { t, fmt } from '../shared/i18n.js';
import { btnLabel } from '../shared/dom.js';
import { host } from './state.js';
import { makeButton } from './ui.js';

type BoardReplayState =
  | { phase: 'loading' }
  | { phase: 'ready'; vm: MatchReplayVM; index: number }
  | { phase: 'error'; error: string };

const replays = new Map<string, BoardReplayState>();

/** 快照下拉 / 标题里的回合名：构筑「第 n 回合 · 我方 / 对手」，战棋「第 n 轮」 */
export function replayTurnLabel(turn: ReplayTurnVM): string {
  if (turn.bg) return fmt('matches.replayReport.bgRound', { round: turn.round });
  return fmt(turn.side === 'me' ? 'matches.replayReport.turnMe' : 'matches.replayReport.turnOpp', {
    round: turn.round,
  });
}

/** 数值缺省显示 `?`（与文字战报同口径） */
function num(v: number | undefined): string {
  return v == null ? '?' : String(v);
}

/** 英雄生命：`24`，有护甲 `24+3` */
export function replayHeroText(side: ReplaySideVM): string {
  if (side.heroHp == null) return '?';
  return side.heroArmor && side.heroArmor > 0
    ? `${side.heroHp}+${side.heroArmor}`
    : String(side.heroHp);
}

/** 一张牌：名字，随从带身材 `名字 3/2` */
export function replayCardText(card: ReplayCardVM): string {
  const name = card.name || card.cardId;
  return card.atk != null && card.health != null ? `${name} ${card.atk}/${card.health}` : name;
}

function replayErrorText(error: string): string {
  if (error === 'notfound') return t('matches.boardReplay.notFound');
  if (error === 'corrupt') return t('matches.boardReplay.corrupt');
  return t('matches.boardReplay.failed');
}

function findDetailRow(recordKey: string): HTMLTableRowElement | null {
  return (
    [...document.querySelectorAll<HTMLTableRowElement>('tr.match-detail-row')].find(
      (row) => row.dataset.matchKey === recordKey,
    ) ?? null
  );
}

function cardList(title: string, cards: readonly ReplayCardVM[]): HTMLElement {
  const box = document.createElement('div');
  box.className = 'match-board-replay-cards';
  const head = document.createElement('div');
  head.className = 'hint';
  head.textContent = title;
  box.append(head);
  if (!cards.length) {
    const empty = document.createElement('div');
    empty.className = 'hint';
    empty.textContent = t('matches.replayReport.boardEmpty');
    box.append(empty);
    return box;
  }
  const ul = document.createElement('ul');
  for (const card of cards) {
    const li = document.createElement('li');
    li.textContent = replayCardText(card);
    ul.append(li);
  }
  box.append(ul);
  return box;
}

function column(title: string): HTMLElement {
  const col = document.createElement('div');
  col.className = 'match-board-replay-side';
  const h = document.createElement('h4');
  h.textContent = title;
  col.append(h);
  return col;
}

function statLine(text: string): HTMLElement {
  const p = document.createElement('p');
  p.className = 'match-board-replay-stat';
  p.textContent = text;
  return p;
}

/** 一个快照：构筑两列（我方 / 对手），战棋一列（我方） */
function renderTurn(turn: ReplayTurnVM): HTMLElement {
  const grid = document.createElement('div');
  grid.className = 'match-board-replay-grid';
  if (turn.bg) {
    const bg = turn.bg;
    const col = column(t('matches.replayMine'));
    col.append(
      statLine(
        fmt('matches.replayReport.bgVitals', {
          hp: num(bg.health),
          tier: num(bg.techLevel),
          place: num(bg.place),
        }),
      ),
    );
    if (bg.opponent) col.append(statLine(fmt('matches.replayReport.bgVs', { name: bg.opponent })));
    col.append(cardList(t('matches.boardReplay.warband'), bg.board));
    grid.append(col);
    return grid;
  }
  const sides: [string, ReplaySideVM][] = [
    [t('matches.replayMine'), turn.me],
    [t('matches.replayOpp'), turn.opp],
  ];
  for (const [title, side] of sides) {
    const col = column(title);
    col.append(
      statLine(
        fmt('matches.boardReplay.stats', {
          hp: replayHeroText(side),
          hand: side.hand,
          deck: side.deck,
          mana: num(side.manaMax),
        }),
      ),
    );
    col.append(cardList(t('matches.boardReplay.board'), side.board));
    if (side.played.length) col.append(cardList(t('matches.boardReplay.played'), side.played));
    grid.append(col);
  }
  return grid;
}

function renderReady(wrap: HTMLElement, recordKey: string, vm: MatchReplayVM, index: number): void {
  const turns = vm.turns;
  if (turns.length) {
    const cur = Math.max(0, Math.min(turns.length - 1, index));
    const bar = document.createElement('div');
    bar.className = 'match-replay-bar';
    const prev = makeButton(t('matches.replayPrev'), {
      className: 'btn secondary',
      icon: 'i-chevron-left',
    });
    prev.dataset.boardReplay = 'prev';
    prev.disabled = cur <= 0;
    prev.addEventListener('click', () => setBoardReplayTurn(recordKey, cur - 1));
    const jump = document.createElement('select');
    jump.dataset.boardReplay = 'jump';
    jump.setAttribute('aria-label', t('matches.replayTurn'));
    turns.forEach((turn, i) => {
      const opt = document.createElement('option');
      opt.value = String(i);
      opt.textContent = replayTurnLabel(turn);
      jump.append(opt);
    });
    jump.value = String(cur);
    jump.addEventListener('change', () => setBoardReplayTurn(recordKey, Number(jump.value)));
    const next = makeButton(t('matches.replayNext'), {
      className: 'btn secondary',
      icon: 'i-chevron-right',
    });
    next.dataset.boardReplay = 'next';
    next.disabled = cur >= turns.length - 1;
    next.addEventListener('click', () => setBoardReplayTurn(recordKey, cur + 1));
    bar.append(prev, jump, next);
    wrap.append(bar, renderTurn(turns[cur]!));
  }
  if (vm.truncated) {
    const note = document.createElement('p');
    note.className = 'hint';
    note.textContent = t('matches.replayReport.truncated');
    wrap.append(note);
  }
  const head = document.createElement('h4');
  head.textContent = t('matches.boardReplay.report');
  const pre = document.createElement('pre');
  pre.className = 'match-replay-report';
  pre.textContent = vm.report.join('\n');
  wrap.append(head, pre);
}

/** 复盘区（展开时）；未展开返回 null */
export function renderBoardReplaySection(recordKey: string): HTMLElement | null {
  const state = replays.get(recordKey);
  if (!state) return null;
  const wrap = document.createElement('div');
  wrap.className = 'match-board-replay';
  wrap.dataset.boardReplayKey = recordKey;
  const title = document.createElement('h3');
  title.textContent = t('matches.boardReplay.title');
  const src = document.createElement('p');
  src.className = 'hint';
  src.textContent = t('matches.boardReplay.source');
  wrap.append(title, src);
  if (state.phase === 'loading') {
    const p = document.createElement('p');
    p.className = 'hint';
    p.setAttribute('role', 'status');
    p.textContent = t('matches.boardReplay.loading');
    wrap.append(p);
  } else if (state.phase === 'error') {
    const p = document.createElement('p');
    p.className = 'hint err';
    p.setAttribute('role', 'alert');
    p.textContent = replayErrorText(state.error);
    wrap.append(p);
  } else {
    renderReady(wrap, recordKey, state.vm, state.index);
  }
  return wrap;
}

/** 开合按钮的文案 / aria 随状态同步 */
function syncToggle(row: HTMLElement, recordKey: string): void {
  const btn = row.querySelector<HTMLButtonElement>('button[data-board-replay-toggle]');
  if (!btn) return;
  const open = replays.has(recordKey);
  btnLabel(btn).textContent = open ? t('matches.boardReplay.close') : t('matches.boardReplay.open');
  btn.setAttribute('aria-expanded', String(open));
}

/** 只替换该明细行里的复盘区，不碰整表 */
function rerender(recordKey: string): void {
  const row = findDetailRow(recordKey);
  if (!row) return;
  const old = row.querySelector('.match-board-replay');
  const next = renderBoardReplaySection(recordKey);
  if (old && next) old.replaceWith(next);
  else if (old) old.remove();
  else if (next) {
    const actions = row.querySelector('td.match-detail > .btn-row');
    if (actions) actions.after(next);
    else row.querySelector('td.match-detail')?.append(next);
  }
  syncToggle(row, recordKey);
}

/** 跳到第 index 个快照（越界夹住） */
export function setBoardReplayTurn(recordKey: string, index: number): void {
  const state = replays.get(recordKey);
  if (state?.phase !== 'ready') return;
  const last = Math.max(0, state.vm.turns.length - 1);
  replays.set(recordKey, { ...state, index: Math.max(0, Math.min(last, index)) });
  rerender(recordKey);
}

/** 展开 / 收起复盘区；展开时向主进程要一次重放结果（收起后到达的结果丢弃） */
export async function toggleBoardReplay(recordKey: string): Promise<void> {
  if (replays.has(recordKey)) {
    replays.delete(recordKey);
    rerender(recordKey);
    return;
  }
  replays.set(recordKey, { phase: 'loading' });
  rerender(recordKey);
  let next: BoardReplayState;
  try {
    const res = await host.api.getMatchReplay(recordKey);
    next = res.ok
      ? { phase: 'ready', vm: res.replay, index: 0 }
      : { phase: 'error', error: res.error };
  } catch {
    next = { phase: 'error', error: 'failed' };
  }
  if (!replays.has(recordKey)) return;
  replays.set(recordKey, next);
  rerender(recordKey);
}

/** 明细行操作区的开合按钮（只给带来源键的战绩：旧记录没有片段） */
export function makeBoardReplayButton(recordKey: string): HTMLButtonElement {
  const open = replays.has(recordKey);
  // IR2-E-34：与出牌列表的「逐条显示出牌」（▷ i-play）区分——这里是重放本局日志片段的场面复盘，
  // 用沙漏（按回合推进），文案也各说各的
  const btn = makeButton(open ? t('matches.boardReplay.close') : t('matches.boardReplay.open'), {
    className: 'btn secondary',
    icon: 'i-hourglass',
  });
  btn.dataset.boardReplayToggle = '1';
  btn.setAttribute('aria-expanded', String(open));
  btn.addEventListener('click', () => {
    void toggleBoardReplay(recordKey);
  });
  return btn;
}
