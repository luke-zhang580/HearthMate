/**
 * 「上次战斗」区块：双方（Duo 四方）快照；本模块只持有折叠这一项本地状态。
 *
 * 胜率估算 / 手动重摆 / 最佳站位 / 盘面导入导出曾在这里：Rust 宿主按裁决 R1 不移植战斗模拟，
 * 交互入口已于 TD-06 删除；D-5（2026-09-23）再删掉 `BgVM.sim*` 契约、`showBgSim` 设置与
 * 常驻的「? 暂不支持」虚线条（F2-11），本区块只剩阵容回看。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { svgIcon } from '../shared/dom.js';
import { bgRound } from '../overlayMath.js';
import {
  bgCombatAtkHp,
  bgCombatColHasTurn,
  bgLastCombatShouldShow,
  pickOppCombatBoard as sharedPickOppCombatBoard,
} from '../../../shared/overlay.js';
import { host } from './state.js';

/* 对 src/shared/overlay.ts 泛型实现的 BgVM 适配（只传英雄数组），无独立逻辑。 */
const pickOppCombatBoard = (bg: BgVM) =>
  sharedPickOppCombatBoard<BgBoardCardVM, BgHeroVM>(bg.heroes);

/** 战棋「上次战斗」区块折叠状态（默认折叠） */
let bgCombatCollapsed = true;

/** ① 标题行：折叠箭头 + 「上次战斗」 */
function buildCombatHead(): HTMLElement {
  const head = document.createElement('div');
  head.className = 'sep bg-combat-head head';
  head.style.cursor = 'pointer';
  head.append(svgIcon(bgCombatCollapsed ? 'i-chevron-right' : 'i-chevron-down', 'ic chev'));
  const headLabel = document.createElement('span');
  headLabel.className = 'sep-label';
  headLabel.textContent = t('bg.lastCombat');
  head.append(headLabel);
  host.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgCombatCollapsed = !bgCombatCollapsed;
    host.render();
  });
  return head;
}

/** ④ 双方（Duo 四方）阵容列 */
function buildCombatColumns(
  bg: BgVM,
  mine: BgBoardSnapVM | null | undefined,
  opp: { turn: number; cards: BgBoardCardVM[]; label: string } | null,
): HTMLElement[] {
  const out: HTMLElement[] = [];
  if (!bgCombatCollapsed) {
    const cols = document.createElement('div');
    cols.className = 'bg-combat-cols';

    const mkCol = (
      title: string,
      snap: { turn: number; cards: readonly BgBoardCardVM[] } | null | undefined,
    ) => {
      const col = document.createElement('div');
      col.className = 'bg-combat-col';
      const th = document.createElement('div');
      th.className = 'sep bg-combat-col-title';
      th.textContent = bgCombatColHasTurn(snap?.turn)
        ? `${title} · ${fmt('bg.turnLabel', { n: bgRound(snap!.turn) })}`
        : title;
      col.append(th);
      const cards = snap?.cards;
      if (cards && cards.length) {
        for (const c of cards) {
          col.append(
            host.mkRow({
              cost: c.cost,
              name: c.name,
              right: bgCombatAtkHp(c.atk, c.health),
              cardId: c.cardId,
            }),
          );
        }
      } else {
        const empty = document.createElement('div');
        empty.className = 'bg-board-names';
        empty.textContent = '—';
        col.append(empty);
      }
      return col;
    };

    cols.append(
      mkCol(t('bg.myBoard'), mine),
      ...(bg.duoBoards?.myTeammate
        ? [
            mkCol(
              `${t('bg.myTeammateBoard')} · ${bg.duoBoards.myTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.myTeammate.board,
            ),
          ]
        : []),
      mkCol(opp ? `${t('bg.oppBoard')} · ${opp.label}` : t('bg.oppBoard'), opp),
      ...(bg.duoBoards?.oppTeammate
        ? [
            mkCol(
              `${t('bg.oppTeammateBoard')} · ${bg.duoBoards.oppTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.oppTeammate.board,
            ),
          ]
        : []),
    );
    out.push(cols);
  }
  return out;
}

export function renderBgLastCombatSection(body: HTMLElement): void {
  const bg = liveState()?.bg;
  if (!bg) return;
  const mine = bg.myCombatBoard;
  const opp = pickOppCombatBoard(bg);
  if (!bgLastCombatShouldShow(mine, opp)) return;

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';
  wrap.append(buildCombatHead(), ...buildCombatColumns(bg, mine, opp));
  body.append(wrap);
}

/** 战棋主区指纹切片里来自本模块的部分：折叠态改变 DOM 结构，必须进指纹。 */
export function combatSliceState(): { bgCombatCollapsed: boolean } {
  return { bgCombatCollapsed };
}
