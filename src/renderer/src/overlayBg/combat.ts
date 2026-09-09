/**
 * 「上次战斗」区块：双方快照、胜率估算、手动重摆 / 最佳站位 / 盘面导入导出；本模块持有重摆与 IO 状态。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt } from '../shared/i18n.js';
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
  collapseChevron,
  simUnsupportedI18nKey,
  trinketsUnknownShouldShow,
  pickOppCombatBoard as sharedPickOppCombatBoard,
} from '../../../shared/overlay.js';
import { host } from './state.js';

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

/** overlay 侧盘面 JSON（主进程 simulate-bg-battle 仍会再 sanitize） */
function parseOverlayBoardJson(
  text: string,
): { mine: BgBoardCardVM[]; opp: BgBoardCardVM[] } | null {
  const t = text.trim();
  if (!t || t[0] !== '{') return null;
  let src: unknown;
  try {
    src = JSON.parse(t) as unknown;
  } catch {
    return null;
  }
  if (!src || typeof src !== 'object' || Array.isArray(src)) return null;
  const obj = src as Record<string, unknown>;
  const mapBoard = (raw: unknown): BgBoardCardVM[] => {
    if (!Array.isArray(raw)) return [];
    const out: BgBoardCardVM[] = [];
    for (const item of raw) {
      if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
      const row = item as Record<string, unknown>;
      if (typeof row.cardId !== 'string' || !row.cardId) continue;
      const atk = Number(row.atk);
      const health = Number(row.health);
      out.push({
        cardId: row.cardId.slice(0, 80),
        name: typeof row.name === 'string' && row.name ? row.name.slice(0, 200) : row.cardId,
        cost: Number.isFinite(Number(row.cost)) ? Number(row.cost) : 0,
        atk: Number.isFinite(atk) ? atk : 0,
        health: Number.isFinite(health) ? health : 0,
        taunt: row.taunt === true,
        divineShield: row.divineShield === true,
        poisonous: row.poisonous === true,
        venomous: row.venomous === true,
        windfury: row.windfury === true,
        reborn: row.reborn === true,
        techLevel: Number.isFinite(Number(row.techLevel)) ? Number(row.techLevel) : undefined,
        cleave: row.cleave === true,
        megaWindfury: row.megaWindfury === true,
      });
      if (out.length >= 7) break;
    }
    return out;
  };
  const mine = mapBoard(obj.mine);
  const opp = mapBoard(obj.opp);
  if (!mine.length && !opp.length) return null;
  return { mine, opp };
}

/** 与 bgSimSanitize.boardToSimPayload 同口径（主进程仍会再 sanitize） */
function toSimPayload(cards: BgBoardCardVM[]) {
  return cards.map((c) => ({
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
    cost: c.cost,
    taunt: c.taunt,
    divineShield: c.divineShield,
    poisonous: c.poisonous,
    venomous: c.venomous,
    windfury: c.windfury,
    reborn: c.reborn,
    // 与自动模拟同一契约：真实酒馆等级与顺劈/超级风怒不丢失（重摆精度对齐）
    techLevel: c.techLevel,
    cleave: c.cleave,
    megaWindfury: c.megaWindfury,
    enchantCardIds: c.enchantCardIds,
  }));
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
      mine: toSimPayload(mineCards),
      opp: toSimPayload(bgResimOpp ?? oppCards),
      myTier: bgTierFromHeroes(bg, true),
      oppTier: bgTierFromHeroes(bg, false),
      // 英雄上下文：pro 引擎可用英雄技能/特性提高重摆精度
      myHero: mine?.heroCardId,
      oppHero: opponent?.heroCardId,
      myHealth: bgHeroEffectiveHealth(mine),
      oppHealth: bgHeroEffectiveHealth(opponent),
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

/** 可折叠「上次战斗」：我方 myCombatBoard + 对手最新 boards + 胜率估算 / 重摆 */
export function renderBgLastCombatSection(body: HTMLElement): void {
  const bg = liveState()?.bg;
  if (!bg) return;
  const mine = bg.myCombatBoard;
  const opp = pickOppCombatBoard(bg);
  if (!bgLastCombatShouldShow(mine, opp)) return;
  syncBgCombatSignature(bg);

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';

  const head = document.createElement('div');
  head.className = 'sep bg-combat-head';
  head.style.cursor = 'pointer';
  const odds = bgResimMode ? bgResimOdds : bg.simResult;
  const simUi = bgSimUiEnabled(liveState()!.settings.showBgSim);
  let headText = `${collapseChevron(bgCombatCollapsed)} ${t('bg.lastCombat')}`;
  if (odds && simUi) {
    const simKey = odds.engine === 'pro' ? 'bg.simPro' : 'bg.simEstimate';
    headText += ' · ' + fmt(simKey, { w: odds.win, t: odds.tie, l: odds.loss });
    if (odds.unknown) headText += ` · ${fmt('bg.simUnknown', { n: odds.unknown })}`;
    if (trinketsUnknownShouldShow(liveState()!.settings.showBgSim, odds)) {
      headText += ` · ${t('bg.simTrinketsUnknown')}`;
    }
    // B-01 / B-08 标注：pro 回退 basic、伤害未封顶
    if (odds.proFallback) headText += ` · ${t('bg.simProFallback')}`;
    if (odds.damageCapUnknown) headText += ` · ${t('bg.simDamageCapUnknown')}`;
  } else if (bg.simUnsupportedReason && simUi) {
    headText += ` · ${t(`bg.simUnsupported.${bg.simUnsupportedReason}`)}`;
  }
  if (bgResimMode && bgResimStatus === 'loading') headText += ` · ${t('bg.resimLoading')}`;
  else if (bgResimMode && bgResimStatus === 'error') {
    // B-13：主进程显式拒绝时展示其原因，而非笼统的「计算失败」
    headText += ` · ${bgResimBlockReason ? t(`bg.simUnsupported.${bgResimBlockReason}`) : t('bg.resimError')}`;
  }
  head.textContent = headText;
  head.title = bg.simUnsupportedReason
    ? t(simUnsupportedI18nKey(bg.simUnsupportedReason))
    : odds?.trinketsUnknown
      ? t('bg.simTrinketsUnknown')
      : t(odds?.engine === 'pro' ? 'bg.simNotePro' : 'bg.simNoteBasic');
  host.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgCombatCollapsed = !bgCombatCollapsed;
    host.render();
  });
  wrap.append(head);

  if (!bgCombatCollapsed && odds && simUi) {
    const parts: string[] = [];
    if (odds.unknown) parts.push(fmt('bg.simUnknown', { n: odds.unknown }));
    if (odds.avgDamageDealt != null) {
      const key =
        odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageDealtPctl' : 'bg.simDamageDealt';
      parts.push(
        fmt(key, {
          avg: odds.avgDamageDealt,
          min: odds.minDamageDealt ?? odds.avgDamageDealt,
          max: odds.maxDamageDealt ?? odds.avgDamageDealt,
        }),
      );
    }
    if (odds.lethalFor != null) parts.push(fmt('bg.simLethalFor', { n: odds.lethalFor }));
    if (odds.avgDamageTaken != null) {
      const key =
        odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageTakenPctl' : 'bg.simDamageTaken';
      parts.push(
        fmt(key, {
          avg: odds.avgDamageTaken,
          min: odds.minDamageTaken ?? odds.avgDamageTaken,
          max: odds.maxDamageTaken ?? odds.avgDamageTaken,
        }),
      );
    }
    if (odds.lethalAgainst != null) {
      parts.push(fmt('bg.simLethalAgainst', { n: odds.lethalAgainst }));
    }
    if (parts.length) {
      const detail = document.createElement('div');
      detail.className = 'bg-sim-detail';
      detail.textContent = parts.join(' · ');
      wrap.append(detail);
    }
  }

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
    btn.className = 'bg-resim-btn';
    btn.textContent = bgResimMode ? t('bg.resimDone') : t('bg.resim');
    btn.title = t('bg.simNoteBasic');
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
    best.className = 'bg-resim-btn';
    best.textContent = t('bg.bestPos');
    best.addEventListener('click', async (e) => {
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
          mine: toSimPayload(bgResimMine),
          opp: toSimPayload(bgResimOpp ?? opp.cards),
          myTier: bgTierFromHeroes(bg, true),
          oppTier: bgTierFromHeroes(bg, false),
          myHero: bgHeroMine(bg)?.heroCardId,
          oppHero: bgHeroOpp(bg)?.heroCardId,
          myHealth: bgHeroEffectiveHealth(bgHeroMine(bg)),
          oppHealth: bgHeroEffectiveHealth(bgHeroOpp(bg)),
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
          const unused = bgResimMine.slice();
          bgResimMine = reply.odds.bestMine.map((m) => {
            const idx = unused.findIndex((c) => c.cardId === m.cardId);
            const prev = idx >= 0 ? unused.splice(idx, 1)[0] : undefined;
            return prev
              ? { ...prev, atk: m.atk, health: m.health }
              : {
                  cardId: m.cardId,
                  name: m.cardId,
                  cost: 0,
                  atk: m.atk,
                  health: m.health,
                };
          });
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
    exp.className = 'bg-resim-btn';
    exp.textContent = t('bg.exportBoard');
    exp.addEventListener('click', (e) => {
      e.stopPropagation();
      const named = {
        v: 1,
        mine: (bgResimMine ?? mine.cards).map((c) => ({ ...toSimPayload([c])[0], name: c.name })),
        opp: (bgResimOpp ?? opp.cards).map((c) => ({ ...toSimPayload([c])[0], name: c.name })),
        myHero: bgHeroMine(bg)?.heroCardId,
        oppHero: bgHeroOpp(bg)?.heroCardId,
        myTier: bgTierFromHeroes(bg, true),
        oppTier: bgTierFromHeroes(bg, false),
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
    imp.className = 'bg-resim-btn';
    imp.textContent = t('bg.importBoard');
    imp.addEventListener('click', (e) => {
      e.stopPropagation();
      bgBoardIoOpen = !bgBoardIoOpen;
      bgBoardIoMsg = '';
      host.render();
    });
    tools.append(imp);
    wrap.append(tools);
    if (bgBoardIoOpen) {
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
      apply.className = 'bg-resim-btn';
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
        const msg = document.createElement('div');
        msg.className = 'bg-sim-detail';
        msg.textContent = bgBoardIoMsg;
        io.append(msg);
      }
      wrap.append(io);
    }
  }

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
            up.textContent = '▲';
            up.title = t('bg.resimUp');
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
            down.textContent = '▼';
            down.title = t('bg.resimDown');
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
    wrap.append(cols);
  }

  body.append(wrap);
}

/**
 * 战棋主区指纹切片里来自本模块的部分（折叠态 / 重摆 / 盘面 IO）。
 * 切片由 shared bgCombatFpSlice 定义并被表驱动测试锁字段：bgResimStatus 必须进指纹，
 * 否则错误路径与 loading 态切片和 idle 一致，resimError / resimLoading 永不显示（O-04）。
 */
export function combatSliceState() {
  return bgCombatFpSlice({
    bgCombatCollapsed,
    bgResimMode,
    bgResimMine,
    bgResimOpp,
    bgResimOdds,
    bgResimStatus,
    bgBoardIoOpen,
    bgBoardIoText,
    bgBoardIoMsg,
  });
}
