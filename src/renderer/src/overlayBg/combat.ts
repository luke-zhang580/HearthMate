/**
 * 「上次战斗」区块：双方快照 + 胜率估算展示；本模块只持有折叠 / 样本展开两项本地状态。
 *
 * 手动重摆 / 最佳站位 / 盘面导入导出曾在这里（`rerunBgResim` / `buildCombatTools` /
 * `buildBoardIoPanel`）：Rust 宿主按裁决 R1 不移植战斗模拟，`simUnsupportedReason` 恒非空，
 * 那套交互的入口按钮永远不渲染，已于 TD-06 删除。`BgVM.sim*` 契约形状与 `showBgSim` 设置项保留
 *（改进计划 §8 D-5 待拍板），展示与 fail-close 提示照旧。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
import { setTip, setTipKv } from '../ui/tip.js';
import { svgIcon } from '../shared/dom.js';
import { shapeMark } from '../shared/cardRow.js';
import { showKvPop, hideTextPop } from '../shared/cardPop.js';
import { bgRound } from '../overlayMath.js';
import {
  bgCombatAtkHp,
  bgCombatColHasTurn,
  bgLastCombatShouldShow,
  bgSimUiEnabled,
  simUnsupportedI18nKey,
  trinketsUnknownShouldShow,
  pickOppCombatBoard as sharedPickOppCombatBoard,
} from '../../../shared/overlay.js';
import { BG_SIM_ITERS } from '../../../shared/bgView.js';
import { host } from './state.js';

/* 对 src/shared/overlay.ts 泛型实现的 BgVM 适配（只传英雄数组），无独立逻辑。 */
const pickOppCombatBoard = (bg: BgVM) =>
  sharedPickOppCombatBoard<BgBoardCardVM, BgHeroVM>(bg.heroes);

/** 战棋「上次战斗」区块折叠状态（默认折叠） */
let bgCombatCollapsed = true;

/** 「查看一局样本」展开状态（默认收起：样本是排障视角，不该挤占常显区） */
let bgSampleOpen = false;

/**
 * 一局样本回放：折叠按钮 + 展开后的步骤表。
 * 步骤已在 worker 内压成「谁打谁 / 掉多少血 / 谁死了」，这里只做文案拼装。
 */
function buildCombatSample(sample: NonNullable<BgSimResultVM['sample']>): HTMLElement[] {
  const out: HTMLElement[] = [];
  const toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'btn bg-resim-btn';
  toggle.textContent = bgSampleOpen ? t('bg.sampleHide') : t('bg.sampleShow');
  toggle.addEventListener('click', (e) => {
    e.stopPropagation();
    bgSampleOpen = !bgSampleOpen;
    host.render();
  });
  out.push(toggle);
  if (!bgSampleOpen) return out;
  const box = document.createElement('div');
  box.className = 'bg-sim-detail';
  const head = document.createElement('div');
  head.textContent = t(`bg.sampleOutcome.${sample.outcome}`);
  box.append(head);
  for (const step of sample.steps) {
    const row = document.createElement('div');
    const bits: string[] = [];
    if (step.source || step.target) {
      bits.push(fmt('bg.sampleStep', { source: step.source ?? '—', target: step.target ?? '—' }));
    }
    if (step.damage != null) bits.push(fmt('bg.sampleDamage', { n: step.damage }));
    if (step.deaths?.length)
      bits.push(fmt('bg.sampleDeaths', { list: step.deaths.join(t('list.sep')) }));
    row.textContent = bits.length ? bits.join(' · ') : step.type;
    box.append(row);
  }
  if (sample.truncated) {
    const more = document.createElement('div');
    more.textContent = t('bg.sampleTruncated');
    box.append(more);
  }
  out.push(box);
  return out;
}

/** 一个大数：`<b>62</b><small>▲ 胜</small>`（形状是主通道、颜色是副通道，§3.8） */
function bigNum(kind: 'win' | 'tie' | 'loss', value: number, labelKey: string): HTMLElement {
  const box = document.createElement('div');
  box.className = `bg-bignum ${kind}`;
  const b = document.createElement('b');
  b.textContent = String(Math.round(value));
  const small = document.createElement('small');
  small.append(shapeMark(kind === 'win' ? 'good' : kind === 'loss' ? 'bad' : 'neutral'));
  const label = document.createElement('span');
  label.textContent = t(labelKey);
  small.append(label);
  box.append(b, small);
  return box;
}

/** 一行「图标 + 文字」的小提示（虚线条下方的 ≤6 字原因） */
function whyLine(iconId: string, text: string, cls: string): HTMLElement {
  const el = document.createElement('div');
  el.className = cls;
  el.append(svgIcon(iconId, 'ic xs'));
  const span = document.createElement('span');
  span.textContent = text;
  el.append(span);
  return el;
}

/**
 * §6.11 ③ 常显结果区：6px 三色比例条 + 三大数。
 * 不支持模拟 → 虚线条 + ? + ≤6 字原因，**不显示伪胜率**。
 * 附加警告（未判定 / 饰品不可见 / pro 回退 / 伤害未封顶）收进 `i-warn-f`「+n」chip，
 * hover 走 `#card-pop` 文字模式，不再拼成一长串灰字。
 */
function buildCombatOdds(
  odds: BgSimResultVM | null | undefined,
  opts: {
    unsupportedReason: string;
    /** B2：点名是哪张饰品让概率消失；空表示原因不在具体某张牌上 */
    unsupportedTrinkets?: { cardId: string; name: string }[];
  },
): HTMLElement[] {
  const out: HTMLElement[] = [];
  const total = odds ? odds.win + odds.tie + odds.loss : 0;
  if (!odds || total <= 0) {
    // 键名走 simUnsupportedI18nKey 白名单（未知原因 fail-close 到 bg.simUnsupported.unknown）
    const reasonKey = opts.unsupportedReason
      ? simUnsupportedI18nKey(opts.unsupportedReason)
      : undefined;
    if (!reasonKey) return out;
    const why = t(reasonKey);
    const shortWhy = t(reasonKey.replace('bg.simUnsupported.', 'bg.simUnsupportedShort.'));
    const ratio = document.createElement('div');
    ratio.className = 'bg-ratio unsupported';
    setTip(ratio, why);
    out.push(ratio, whyLine('i-unknown', shortWhy, 'bg-unsupported-why'));
    // B2：只说「饰品未建模」用户无从判断影响面，直接列出是哪张
    if (opts.unsupportedTrinkets?.length) {
      const list = opts.unsupportedTrinkets.map((tr) => tr.name).join(t('list.sep'));
      out.push(whyLine('i-info', fmt('bg.simUnsupportedTrinketList', { list }), 'bg-sim-detail'));
    }
    return out;
  }

  const ratio = document.createElement('div');
  ratio.className = 'bg-ratio';
  for (const [cls, value] of [
    ['win', odds.win],
    ['tie', odds.tie],
    ['loss', odds.loss],
  ] as const) {
    const seg = document.createElement('i');
    seg.className = cls;
    seg.style.flexGrow = String(Math.max(0, value));
    seg.style.flexBasis = '0';
    ratio.append(seg);
  }
  setTipKv(
    ratio,
    [
      [t('matches.filter.won'), `${odds.win}%`],
      [t('matches.filter.tied'), `${odds.tie}%`],
      [t('matches.filter.lost'), `${odds.loss}%`],
    ],
    t('bg.lastCombat'),
  );
  out.push(ratio);

  const nums = document.createElement('div');
  nums.className = 'bg-bignums';
  nums.append(
    bigNum('win', odds.win, 'matches.filter.won'),
    bigNum('tie', odds.tie, 'matches.filter.tied'),
    bigNum('loss', odds.loss, 'matches.filter.lost'),
  );
  if (odds.lethalFor != null) {
    const lethal = document.createElement('div');
    lethal.className = 'bg-lethal';
    lethal.textContent = fmt('bg.simLethalFor', { n: odds.lethalFor });
    nums.append(lethal);
  }

  const warns: [string, string][] = [];
  if (odds.unknown)
    warns.push([t('legend.shape.unknown'), fmt('bg.simUnknown', { n: odds.unknown })]);
  if (trinketsUnknownShouldShow(liveState()?.settings.showBgSim, odds)) {
    warns.push([t('bg.trinkets'), t('bg.simTrinketsUnknown')]);
  }
  if (odds.proFallback) warns.push([t('bg.lastCombat'), t('bg.simProFallback')]);
  if (odds.damageCapUnknown) warns.push([t('bg.simLethalFor'), t('bg.simDamageCapUnknown')]);
  if (odds.cardsStale) warns.push([t('bg.lastCombat'), t('bg.simCardsStale')]);
  if (warns.length > 0) {
    const chip = document.createElement('span');
    chip.className = 'bg-chip bg-sim-warn';
    chip.append(svgIcon('i-warn-f', 'ic xs'));
    const n = document.createElement('span');
    n.textContent = `+${warns.length}`;
    chip.append(n);
    setTipKv(chip, warns, t('bg.lastCombat'));
    // 悬浮层没有 #hm-tip：详情走 #card-pop 文字模式（setTipKv 写的 title 是降级路径）
    chip.addEventListener('mouseenter', () => showKvPop(t('bg.lastCombat'), warns, chip));
    chip.addEventListener('mouseleave', () => hideTextPop());
    nums.append(chip);
  }
  out.push(nums);
  return out;
}

/** 标题右侧「引擎 · N 次」的 N：结果自带迭代数优先，缺省回落 BG_SIM_ITERS */
export function bgEngineIterations(odds: BgSimResultVM | null | undefined): number {
  return odds?.iterations ?? BG_SIM_ITERS;
}

/** ① 标题行：折叠箭头 + 「上次战斗」+ 右侧引擎来源（§6.11 ③） */
function buildCombatHead(odds: BgSimResultVM | null | undefined, simUi: boolean): HTMLElement {
  // ① 标题行 20px：chevron + 「上次战斗」+ 右侧 .src 引擎说明（§6.11 ③）
  const head = document.createElement('div');
  head.className = 'sep bg-combat-head head';
  head.style.cursor = 'pointer';
  head.append(svgIcon(bgCombatCollapsed ? 'i-chevron-right' : 'i-chevron-down', 'ic chev'));
  const headLabel = document.createElement('span');
  headLabel.className = 'sep-label';
  headLabel.textContent = t('bg.lastCombat');
  head.append(headLabel);
  if (odds && simUi) {
    // 引擎长说明不再拼进标题，只进 tooltip（§10 长文案处理）。
    // 胜 / 平 / 负 数字已在下方三大数，标题右侧只放引擎来源，不重复胜率。
    const pro = odds.engine === 'pro';
    if (pro) {
      const src = document.createElement('span');
      src.className = 'src';
      src.textContent = fmt('overlay.bgEngine', { n: bgEngineIterations(odds) });
      setTip(src, t('bg.simNotePro'));
      head.append(src);
    } else {
      setTip(headLabel, t('bg.simNoteBasic'));
    }
  }
  host.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgCombatCollapsed = !bgCombatCollapsed;
    host.render();
  });
  return head;
}

/**
 * ③ 展开后的细节：伤害 / 致死两行 + 样本回放 + 站位启发式说明 + 未知输入标注。
 * 折叠态与「没有结果」都不进这里（调用方守卫）。
 */
function buildCombatDetails(bg: BgVM, odds: BgSimResultVM): HTMLElement[] {
  const out: HTMLElement[] = [];
  // 两行：伤害 / 致死。§4.1：成功与失败不能长得一样 → 补 ok / err 类
  const damage: string[] = [];
  if (odds.avgDamageDealt != null) {
    const key = odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageDealtPctl' : 'bg.simDamageDealt';
    damage.push(
      fmt(key, {
        avg: odds.avgDamageDealt,
        min: odds.minDamageDealt ?? odds.avgDamageDealt,
        max: odds.maxDamageDealt ?? odds.avgDamageDealt,
      }),
    );
  }
  if (odds.avgDamageTaken != null) {
    const key = odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageTakenPctl' : 'bg.simDamageTaken';
    damage.push(
      fmt(key, {
        avg: odds.avgDamageTaken,
        min: odds.minDamageTaken ?? odds.avgDamageTaken,
        max: odds.maxDamageTaken ?? odds.avgDamageTaken,
      }),
    );
  }
  const lethal: string[] = [];
  if (odds.lethalFor != null) lethal.push(fmt('bg.simLethalFor', { n: odds.lethalFor }));
  if (odds.lethalAgainst != null) {
    lethal.push(fmt('bg.simLethalAgainst', { n: odds.lethalAgainst }));
  }
  if (damage.length > 0 || lethal.length > 0) {
    const detail = document.createElement('div');
    detail.className = 'bg-sim-detail ok';
    for (const line of [damage, lethal]) {
      if (line.length === 0) continue;
      const row = document.createElement('div');
      row.textContent = line.join(' · ');
      detail.append(row);
    }
    out.push(detail);
  }
  // 「查看一局样本」：官方引擎 includeOutcomeSamples 录下的一局，按占比最高的结局取
  if (odds.sample) out.push(...buildCombatSample(odds.sample));
  // B3：最优站位是启发式排序，不是穷举最优——不说清楚用户会当成定论
  if (odds.bestMineHeuristic) {
    const note = document.createElement('div');
    note.className = 'bg-unsupported-why';
    note.textContent = t('bg.bestPosHeuristic');
    setTip(note, t('bg.bestPosHeuristic'));
    out.push(note);
  }
  // B4：被引擎默认值顶替的输入（对手酒馆等级→1 / 英雄生命→40 / 英雄→占位）
  // 会实打实改变结果，必须明示，不能让用户把默认值当已知。
  if (bg.simUnknownInputs?.length) {
    const list = bg.simUnknownInputs.map((k) => t(`bg.simUnknown.${k}`)).join(t('list.sep'));
    const row = document.createElement('div');
    row.className = 'bg-unsupported-why';
    row.textContent = fmt('bg.simUnknownInputs', { list });
    setTip(row, fmt('bg.simUnknownInputs', { list }));
    out.push(row);
  }

  return out;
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

  const odds = bg.simResult;
  const simUi = bgSimUiEnabled(liveState()!.settings.showBgSim);

  wrap.append(buildCombatHead(odds, simUi));
  if (simUi) {
    wrap.append(
      ...buildCombatOdds(odds, {
        unsupportedReason: bg.simUnsupportedReason || '',
        ...(bg.simUnsupportedTrinkets?.length
          ? { unsupportedTrinkets: bg.simUnsupportedTrinkets }
          : {}),
      }),
    );
  }
  if (!bgCombatCollapsed && odds && simUi) wrap.append(...buildCombatDetails(bg, odds));
  wrap.append(...buildCombatColumns(bg, mine, opp));

  body.append(wrap);
}

/**
 * 战棋主区指纹切片里来自本模块的部分：折叠态与样本展开态都改变 DOM 结构，必须进指纹。
 */
export function combatSliceState(): { bgCombatCollapsed: boolean; bgSampleOpen: boolean } {
  return { bgCombatCollapsed, bgSampleOpen };
}
