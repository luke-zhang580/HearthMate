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
    if (step.deaths?.length) bits.push(fmt('bg.sampleDeaths', { list: step.deaths.join('、') }));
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

/**
 * 「上次战斗」区块：双方快照、胜率估算、手动重摆 / 最佳站位 / 盘面导入导出；本模块持有重摆与 IO 状态。
 */
import { currentState as liveState } from '../shared/context.js';
import { onAsync } from '../shared/dom.js';
import { t, fmt } from '../shared/i18n.js';
import { setTip, setTipKv } from '../ui/tip.js';
import { svgIcon } from '../shared/dom.js';
import { shapeMark } from '../shared/cardRow.js';
import { showKvPop, hideTextPop } from '../shared/cardPop.js';
import { bgRound } from '../overlayMath.js';
import {
  bgCombatAtkHp,
  bgCombatColHasTurn,
  bgCombatFpSlice,
  bgCombatOppColumn,
  bgCombatSignature as sharedBgCombatSignature,
  bgHeroEffectiveHealth,
  bgHeroMine as sharedBgHeroMine,
  bgHeroOpp as sharedBgHeroOpp,
  bgLastCombatShouldShow,
  bgResimAllowed,
  bgResimButtonVisible,
  bgSimUiEnabled,
  bgTierFromHeroes,
  simUnsupportedI18nKey,
  trinketsUnknownShouldShow,
  pickOppCombatBoard as sharedPickOppCombatBoard,
} from '../../../shared/overlay.js';
import { applyBestMineOrder, boardToSimPayload } from '../../../shared/bgSimPayload.js';
import {
  BG_BOARD_EXPORT_VERSION,
  BG_SIM_ITERS,
  bgBoardJsonBoards,
  bgBoardMinionToJson,
} from '../../../shared/bgView.js';
import { host } from './state.js';

/**
 * 英雄有效生命：优先用主进程算好的 effectiveHealth（与自动模拟、存活判定同一算法），
 * 缺省时才退回 shared 的 `health + armor`——后者在伤害超过生命时会把护甲当成剩余血量。
 */
function heroHealthForSim(hero: BgHeroVM | undefined): number | undefined {
  if (hero?.effectiveHealth != null) return hero.effectiveHealth;
  return bgHeroEffectiveHealth(hero);
}

/* 下面四个是对 src/shared/overlay.ts 泛型实现的 BgVM 适配（只传英雄数组 / 拆 opts），无独立逻辑。 */
const bgHeroMine = (bg: BgVM): BgHeroVM | undefined => sharedBgHeroMine(bg.heroes);
const bgHeroOpp = (bg: BgVM): BgHeroVM | undefined => sharedBgHeroOpp(bg.heroes);
const pickOppCombatBoard = (bg: BgVM) =>
  sharedPickOppCombatBoard<BgBoardCardVM, BgHeroVM>(bg.heroes);
const bgCombatSignature = (
  bg: BgVM,
  mine: BgBoardSnapVM | null | undefined,
  opp: { turn: number; cards: BgBoardCardVM[]; label: string } | null,
): string =>
  sharedBgCombatSignature({
    mine,
    opp,
    duo: bg.duoBoards,
    me: bgHeroMine(bg),
    opponent: bgHeroOpp(bg),
    unsupported: bg.simUnsupportedReason,
    simContext: bg.simContext,
  });

/** 战棋「上次战斗」区块折叠状态（默认折叠） */
let bgCombatCollapsed = true;

/** 「查看一局样本」展开状态（默认收起：样本是排障视角，不该挤占常显区） */
let bgSampleOpen = false;

/** 战棋「重摆」模式：本地调整我方顺序并重跑模拟 */
let bgResimMode = false;
let bgResimMine: BgBoardCardVM[] | null = null;
let bgResimOpp: BgBoardCardVM[] | null = null;
let bgResimOdds: BgSimResultVM | null = null;
let bgResimStatus: 'idle' | 'loading' | 'error' = 'idle';
let bgResimSignature = '';
let bgResimRequestSeq = 0;
let bgBoardIoOpen = false;
let bgBoardIoText = '';
let bgBoardIoMsg = '';
/** 主进程 fail-close 拒绝原因（B-13：`unsupported:<reason>`）；仅 status='error' 时展示 */
let bgResimBlockReason = '';

/**
 * simulate-bg-battle 的返回可能是 ipcErr 形状（B-13 显式拒绝）：拆成结果 / 原因。
 * preload 声明的返回类型仍是 BgSimResultVM，这里按运行时形状判定。
 */
function splitSimReply(r: unknown): { odds: BgSimResultVM | null; blockReason: string } {
  if (r && typeof r === 'object' && (r as { ok?: unknown }).ok === false) {
    const error = String((r as { error?: unknown }).error ?? '');
    return { odds: null, blockReason: error.startsWith('unsupported:') ? error.slice(12) : '' };
  }
  return { odds: (r as BgSimResultVM | null) ?? null, blockReason: '' };
}

/**
 * overlay 侧盘面 JSON（主进程 simulate-bg-battle 仍会再 sanitize）。
 * B8：结构解析与字段映射走 shared/bgView 的 v2 单源——悬浮层以前自带一份有损的 v1
 * 解析，把附魔整个丢掉，导入后仍标 engine:'pro'。
 */
function parseOverlayBoardJson(
  text: string,
): { mine: BgBoardCardVM[]; opp: BgBoardCardVM[] } | null {
  const parsed = bgBoardJsonBoards(text);
  if (!parsed.ok) return null;
  const toCards = (rows: readonly ReturnType<typeof bgBoardMinionToJson>[]): BgBoardCardVM[] =>
    rows.map((row) => ({ ...row, name: row.name || row.cardId, cost: row.cost ?? 0 }));
  return { mine: toCards(parsed.mine), opp: toCards(parsed.opp) };
}

/**
 * 手动重摆 / 最佳站位共用上下文：异常 + 可用部落。
 * 非白名单异常时 rerunBgResim 已因 simUnsupportedReason 提前 return，此处只带白名单内的。
 * availableRaces 空/缺省不传（未知 ≠ 无部落）。
 */
function bgManualSimCtx(bg: BgVM): {
  anomalies?: string[];
  availableRaces?: string[];
} {
  return {
    ...(bg.anomaly?.cardId ? { anomalies: [bg.anomaly.cardId] } : {}),
    ...(bg.availableRaces?.length ? { availableRaces: bg.availableRaces } : {}),
  };
}

/** 可重摆口径单源：shared/overlay.bgResimAllowed */
async function rerunBgResim(bg: BgVM, oppCards: BgBoardCardVM[]): Promise<void> {
  const mineCards = bgResimMine;
  const allowed = bgResimAllowed({
    simUnsupportedReason: bg.simUnsupportedReason,
    hasDuoBoards: !!bg.duoBoards,
    mineLen: mineCards?.length ?? 0,
    oppLen: (bgResimOpp ?? oppCards).length,
    apiPresent: !!host.api.simulateBgBattle,
  });
  if (!allowed || !mineCards) return;
  const requestSeq = ++bgResimRequestSeq;
  const signature = bgResimSignature;
  bgResimOdds = null;
  bgResimStatus = 'loading';
  host.render();
  try {
    const mine = bgHeroMine(bg);
    const opponent = bgHeroOpp(bg);
    const r = await host.api.simulateBgBattle({
      mine: boardToSimPayload(mineCards),
      opp: boardToSimPayload(bgResimOpp ?? oppCards),
      myTier: bgTierFromHeroes(bg, true),
      oppTier: bgTierFromHeroes(bg, false),
      // 英雄上下文：pro 引擎可用英雄技能/特性提高重摆精度
      myHero: mine?.heroCardId,
      oppHero: opponent?.heroCardId,
      myHealth: heroHealthForSim(mine),
      oppHealth: heroHealthForSim(opponent),
      currentTurn: bg.simContext?.currentTurn,
      numberOfPlayersAlive: bg.simContext?.numberOfPlayersAlive,
      ...bgManualSimCtx(bg),
    });
    if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
    const reply = splitSimReply(r);
    bgResimOdds = reply.odds;
    bgResimBlockReason = reply.blockReason;
    bgResimStatus = reply.odds ? 'idle' : 'error';
    host.render();
  } catch {
    if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
    bgResimOdds = null;
    bgResimBlockReason = '';
    bgResimStatus = 'error';
    host.render();
  }
}

/**
 * 新一轮战斗（签名变化）重置重摆 / 盘面 IO 状态。
 * 由 renderBgPanel 在取主区指纹之前调用（O-19：重置在指纹之后发生会让下一帧再整建一次）；
 * 渲染函数内再调一次是幂等的兜底。返回是否发生了重置。
 */
export function syncBgCombatSignature(bg: BgVM): boolean {
  const mine = bg.myCombatBoard;
  const opp = pickOppCombatBoard(bg);
  if (!mine && !opp) return false;
  const signature = bgCombatSignature(bg, mine, opp);
  if (signature === bgResimSignature) return false;
  bgResimSignature = signature;
  bgResimRequestSeq++;
  bgResimMode = false;
  bgResimMine = null;
  bgResimOpp = null;
  bgResimOdds = null;
  bgResimStatus = 'idle';
  bgResimBlockReason = '';
  bgBoardIoOpen = false;
  bgBoardIoText = '';
  bgBoardIoMsg = '';
  return true;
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

/** 一行「图标 + 文字」的小提示（虚线条下方的 ≤6 字原因 / 计算中） */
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
 * 不支持模拟 → 虚线条 + ? + ≤6 字原因，**不显示伪胜率**；计算中 → 灰条 + `i-loading`。
 * 附加警告（未判定 / 饰品不可见 / pro 回退 / 伤害未封顶）收进 `i-warn-f`「+n」chip，
 * hover 走 `#card-pop` 文字模式，不再拼成一长串灰字。
 */
function buildCombatOdds(
  odds: BgSimResultVM | null | undefined,
  opts: {
    computing: boolean;
    unsupportedReason: string;
    failed: boolean;
    /** B2：点名是哪张饰品让概率消失；空表示原因不在具体某张牌上 */
    unsupportedTrinkets?: { cardId: string; name: string }[];
  },
): HTMLElement[] {
  const out: HTMLElement[] = [];
  if (opts.computing) {
    const ratio = document.createElement('div');
    ratio.className = 'bg-ratio computing';
    out.push(ratio, whyLine('i-loading', t('bg.resimLoading'), 'bg-unsupported-why'));
    return out;
  }
  const total = odds ? odds.win + odds.tie + odds.loss : 0;
  if (!odds || total <= 0) {
    // 键名走 simUnsupportedI18nKey 白名单（未知原因 fail-close 到 bg.simUnsupported.unknown）
    const reasonKey = opts.unsupportedReason
      ? simUnsupportedI18nKey(opts.unsupportedReason)
      : undefined;
    const why = reasonKey ? t(reasonKey) : opts.failed ? t('bg.resimError') : '';
    const shortWhy = reasonKey
      ? t(reasonKey.replace('bg.simUnsupported.', 'bg.simUnsupportedShort.'))
      : why;
    if (!why) return out;
    const ratio = document.createElement('div');
    ratio.className = 'bg-ratio unsupported';
    setTip(ratio, why);
    out.push(ratio);
    out.push(
      opts.failed && !opts.unsupportedReason
        ? whyLine('i-err-f', why, 'bg-sim-detail err')
        : whyLine('i-unknown', shortWhy, 'bg-unsupported-why'),
    );
    // B2：只说「饰品未建模」用户无从判断影响面，直接列出是哪张
    if (opts.unsupportedTrinkets?.length) {
      const list = opts.unsupportedTrinkets.map((tr) => tr.name).join('、');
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

/** 可折叠「上次战斗」：我方 myCombatBoard + 对手最新 boards + 胜率估算 / 重摆 */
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
    const list = bg.simUnknownInputs.map((k) => t(`bg.simUnknown.${k}`)).join('、');
    const row = document.createElement('div');
    row.className = 'bg-unsupported-why';
    row.textContent = fmt('bg.simUnknownInputs', { list });
    setTip(row, fmt('bg.simUnknownInputs', { list }));
    out.push(row);
  }

  return out;
}

/**
 * ④ 工具区：重摆 / 最佳站位 / 盘面导出导入。
 * 全屏悬浮层拿不到键盘焦点，导入面板只在独立窗口里给 textarea（见 overlay.bgIoSolo）。
 */
function buildCombatTools(
  bg: BgVM,
  mine: BgBoardSnapVM | null | undefined,
  opp: { turn: number; cards: BgBoardCardVM[]; label: string } | null,
): HTMLElement[] {
  const out: HTMLElement[] = [];
  // 重摆按钮（有我方阵容且开启模拟时）
  if (
    bgResimButtonVisible({
      collapsed: bgCombatCollapsed,
      mineLen: mine?.cards.length ?? 0,
      oppLen: opp?.cards.length ?? 0,
      simUnsupportedReason: bg.simUnsupportedReason,
      hasDuoBoards: !!bg.duoBoards,
      showBgSim: liveState()!.settings.showBgSim,
    }) &&
    mine &&
    opp
  ) {
    const tools = document.createElement('div');
    tools.className = 'bg-combat-tools';
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn bg-resim-btn';
    btn.textContent = bgResimMode ? t('bg.resimDone') : t('bg.resim');
    setTip(btn, t('bg.simNoteBasic'));
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (bgResimMode) {
        bgResimRequestSeq++;
        bgResimMode = false;
        bgResimMine = null;
        // 导入的假对手盘随重摆一起退出，否则继续覆盖真实对手直到下次战斗（O-05）
        bgResimOpp = null;
        bgResimOdds = null;
        bgResimStatus = 'idle';
        host.render();
      } else {
        bgResimMode = true;
        bgCombatCollapsed = false;
        bgResimMine = mine.cards.map((c) => ({ ...c }));
        bgResimOdds = null;
        bgResimStatus = 'idle';
        host.render();
      }
    });
    tools.append(btn);
    const best = document.createElement('button');
    best.type = 'button';
    best.className = 'btn bg-resim-btn';
    best.textContent = t('bg.bestPos');
    onAsync(best, 'click', async (e) => {
      e.stopPropagation();
      if (!host.api.simulateBgBattle || !mine?.cards.length || !opp?.cards.length) return;
      // 与 rerunBgResim 同口径：进入时 ++ 序号，盘面变化或连点使在途请求作废
      const requestSeq = ++bgResimRequestSeq;
      const signature = bgResimSignature;
      bgResimMode = true;
      bgResimMine = mine.cards.map((c) => ({ ...c }));
      bgResimStatus = 'loading';
      host.render();
      try {
        const r = await host.api.simulateBgBattle({
          mine: boardToSimPayload(bgResimMine),
          opp: boardToSimPayload(bgResimOpp ?? opp.cards),
          myTier: bgTierFromHeroes(bg, true),
          oppTier: bgTierFromHeroes(bg, false),
          myHero: bgHeroMine(bg)?.heroCardId,
          oppHero: bgHeroOpp(bg)?.heroCardId,
          myHealth: heroHealthForSim(bgHeroMine(bg)),
          oppHealth: heroHealthForSim(bgHeroOpp(bg)),
          currentTurn: bg.simContext?.currentTurn,
          numberOfPlayersAlive: bg.simContext?.numberOfPlayersAlive,
          searchBest: true,
          ...bgManualSimCtx(bg),
        });
        if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
        const reply = splitSimReply(r);
        bgResimOdds = reply.odds;
        bgResimBlockReason = reply.blockReason;
        bgResimStatus = reply.odds ? 'idle' : 'error';
        if (reply.odds?.bestMine?.length) {
          const next = applyBestMineOrder(bgResimMine, reply.odds.bestMine);
          if (next) bgResimMine = next;
        }
        host.render();
      } catch {
        if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
        bgResimOdds = null;
        bgResimBlockReason = '';
        bgResimStatus = 'error';
        host.render();
      }
    });
    tools.append(best);
    const exp = document.createElement('button');
    exp.type = 'button';
    exp.className = 'btn bg-resim-btn';
    exp.textContent = t('bg.exportBoard');
    exp.addEventListener('click', (e) => {
      e.stopPropagation();
      // B8：导出一律 v2——附魔、有效生命、异常、可用部落都带上，与主进程
      // bgBoardIo 同一份格式定义（shared/bgView）。旧版这里自拼 v1 且丢掉附魔。
      const myHealth = heroHealthForSim(bgHeroMine(bg));
      const oppHealth = heroHealthForSim(bgHeroOpp(bg));
      const named = {
        v: BG_BOARD_EXPORT_VERSION,
        mine: (bgResimMine ?? mine.cards).map((c) => bgBoardMinionToJson(c)),
        opp: (bgResimOpp ?? opp.cards).map((c) => bgBoardMinionToJson(c)),
        myHero: bgHeroMine(bg)?.heroCardId,
        oppHero: bgHeroOpp(bg)?.heroCardId,
        myTier: bgTierFromHeroes(bg, true),
        oppTier: bgTierFromHeroes(bg, false),
        ...(myHealth != null ? { myHealth } : {}),
        ...(oppHealth != null ? { oppHealth } : {}),
        ...(bg.anomaly?.cardId ? { anomaly: bg.anomaly.cardId } : {}),
        ...(bg.availableRaces?.length ? { availableRaces: bg.availableRaces.slice() } : {}),
      };
      bgBoardIoText = JSON.stringify(named);
      bgBoardIoOpen = true;
      bgBoardIoMsg = t('bg.exportOk');
      void navigator.clipboard.writeText(bgBoardIoText).catch(() => {
        /* 剪贴板失败仍保留文本框 */
      });
      host.render();
    });
    tools.append(exp);
    const imp = document.createElement('button');
    imp.type = 'button';
    imp.className = 'btn bg-resim-btn';
    imp.textContent = t('bg.importBoard');
    imp.addEventListener('click', (e) => {
      e.stopPropagation();
      bgBoardIoOpen = !bgBoardIoOpen;
      bgBoardIoMsg = '';
      host.render();
    });
    tools.append(imp);
    out.push(tools);
    out.push(...buildBoardIoPanel(bg));
  }
  return out;
}

/**
 * 盘面导入面板：全屏悬浮层 focusable:false，textarea 拿不到键盘焦点，
 * 那里只给一行「请到独立窗口操作」的提示（§6.11 ③ / B）。
 */
function buildBoardIoPanel(bg: BgVM): HTMLElement[] {
  const out: HTMLElement[] = [];
  if (bgBoardIoOpen && !host.soloPanel) {
    // 全屏悬浮层 focusable:false，textarea 拿不到键盘焦点：
    // 只给一行 .note.info 说清楚要去独立窗口（§6.11 ③ / B）
    const note = document.createElement('div');
    note.className = 'note info';
    note.append(svgIcon('i-info-f'));
    const span = document.createElement('span');
    span.textContent = t('overlay.bgIoSolo');
    note.append(span);
    out.push(note);
  } else if (bgBoardIoOpen) {
    const io = document.createElement('div');
    io.className = 'bg-board-io';
    const ta = document.createElement('textarea');
    ta.value = bgBoardIoText;
    ta.addEventListener('click', (e) => e.stopPropagation());
    ta.addEventListener('input', () => {
      bgBoardIoText = ta.value;
    });
    const apply = document.createElement('button');
    apply.type = 'button';
    apply.className = 'btn bg-resim-btn';
    apply.textContent = t('bg.importApply');
    apply.addEventListener('click', (e) => {
      e.stopPropagation();
      const parsed = parseOverlayBoardJson(bgBoardIoText || ta.value);
      if (!parsed) {
        bgBoardIoMsg = t('bg.importFail');
        host.render();
        return;
      }
      bgResimMode = true;
      bgCombatCollapsed = false;
      bgResimMine = parsed.mine;
      bgResimOpp = parsed.opp;
      bgBoardIoMsg = '';
      void rerunBgResim(bg, parsed.opp);
      host.render();
    });
    io.append(ta, apply);
    if (bgBoardIoMsg) {
      // 导入失败 vs 导出成功必须不同色（§4.1）
      const failedMsg = bgBoardIoMsg === t('bg.importFail');
      const msg = document.createElement('div');
      msg.className = `bg-sim-detail ${failedMsg ? 'err' : 'ok'}`;
      msg.append(svgIcon(failedMsg ? 'i-err-f' : 'i-ok-f', 'ic xs'));
      const span = document.createElement('span');
      span.textContent = bgBoardIoMsg;
      msg.append(span);
      io.append(msg);
    }
    out.push(io);
  }
  return out;
}

/** ⑤ 双方（Duo 四方）阵容列；重摆模式下我方列带上下移动按钮 */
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
      opts?: { reorder?: boolean },
    ) => {
      const col = document.createElement('div');
      col.className = 'bg-combat-col';
      const th = document.createElement('div');
      th.className = 'sep bg-combat-col-title';
      th.textContent = bgCombatColHasTurn(snap?.turn)
        ? `${title} · ${fmt('bg.turnLabel', { n: bgRound(snap!.turn) })}`
        : title;
      col.append(th);
      const cards = opts?.reorder && bgResimMine ? bgResimMine : snap?.cards;
      if (cards && cards.length) {
        cards.forEach((c, idx) => {
          const row = host.mkRow({
            cost: c.cost,
            name: c.name,
            right: bgCombatAtkHp(c.atk, c.health),
            cardId: c.cardId,
          });
          if (opts?.reorder && bgResimMine) {
            const moves = document.createElement('span');
            moves.className = 'bg-resim-moves';
            const up = document.createElement('button');
            up.type = 'button';
            up.append(svgIcon('i-chevron-up', 'ic sm'));
            setTip(up, t('bg.resimUp'));
            up.disabled = idx === 0;
            up.addEventListener('click', (e) => {
              e.stopPropagation();
              if (idx <= 0 || !bgResimMine) return;
              const tmp = bgResimMine[idx - 1];
              bgResimMine[idx - 1] = bgResimMine[idx];
              bgResimMine[idx] = tmp;
              void rerunBgResim(bg, opp?.cards ?? []);
              host.render();
            });
            const down = document.createElement('button');
            down.type = 'button';
            down.append(svgIcon('i-chevron-down', 'ic sm'));
            setTip(down, t('bg.resimDown'));
            down.disabled = idx >= bgResimMine.length - 1;
            down.addEventListener('click', (e) => {
              e.stopPropagation();
              if (!bgResimMine || idx >= bgResimMine.length - 1) return;
              const tmp = bgResimMine[idx + 1];
              bgResimMine[idx + 1] = bgResimMine[idx];
              bgResimMine[idx] = tmp;
              void rerunBgResim(bg, opp?.cards ?? []);
              host.render();
            });
            moves.append(up, down);
            row.append(moves);
          }
          col.append(row);
        });
      } else {
        const empty = document.createElement('div');
        empty.className = 'bg-board-names';
        empty.textContent = '—';
        col.append(empty);
      }
      return col;
    };

    cols.append(
      mkCol(t('bg.myBoard'), mine, { reorder: bgResimMode }),
      ...(bg.duoBoards?.myTeammate
        ? [
            mkCol(
              `${t('bg.myTeammateBoard')} · ${bg.duoBoards.myTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.myTeammate.board,
            ),
          ]
        : []),
      mkCol(
        opp ? `${t('bg.oppBoard')} · ${opp.label}` : t('bg.oppBoard'),
        // 与我方列同样按 bgResimMode 门控（O-05）
        bgCombatOppColumn(bgResimMode, bgResimOpp, opp),
      ),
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
  syncBgCombatSignature(bg);

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';

  const odds = bgResimMode ? bgResimOdds : bg.simResult;
  const simUi = bgSimUiEnabled(liveState()!.settings.showBgSim);
  const computing = bgResimMode && bgResimStatus === 'loading';
  const failed = bgResimMode && bgResimStatus === 'error';
  const unsupportedReason = failed
    ? bgResimBlockReason || bg.simUnsupportedReason || ''
    : bg.simUnsupportedReason || '';

  wrap.append(buildCombatHead(odds, simUi));
  if (simUi) {
    wrap.append(
      ...buildCombatOdds(odds, {
        computing,
        unsupportedReason,
        failed,
        ...(bg.simUnsupportedTrinkets?.length
          ? { unsupportedTrinkets: bg.simUnsupportedTrinkets }
          : {}),
      }),
    );
  }
  if (!bgCombatCollapsed && odds && simUi) wrap.append(...buildCombatDetails(bg, odds));
  wrap.append(...buildCombatTools(bg, mine, opp));
  wrap.append(...buildCombatColumns(bg, mine, opp));

  body.append(wrap);
}

/**
 * 战棋主区指纹切片里来自本模块的部分（折叠态 / 重摆 / 盘面 IO）。
 * 切片由 shared bgCombatFpSlice 定义并被表驱动测试锁字段：bgResimStatus 必须进指纹，
 * 否则错误路径与 loading 态切片和 idle 一致，resimError / resimLoading 永不显示（O-04）。
 */
export function combatSliceState() {
  return {
    ...bgCombatFpSlice({
      bgCombatCollapsed,
      bgResimMode,
      bgResimMine,
      bgResimOpp,
      bgResimOdds,
      bgResimStatus,
      bgBoardIoOpen,
      bgBoardIoText,
      bgBoardIoMsg,
    }),
    // 样本折叠态不进 shared 切片：src/shared/overlay.ts 正由 WP-G 拆分，本包不改它
    bgSampleOpen,
  };
}
