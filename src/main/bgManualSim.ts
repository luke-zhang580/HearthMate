/**
 * 手动战棋模拟（悬浮层「重摆」/「最佳站位」/ 导入盘面）的主进程内核。
 * 从 simulate-bg-battle IPC handler 抽出为纯依赖注入函数，便于不起 electron 也能测：
 * - B-13：IPC 层自行 fail-close——名单外异常 / Duo / 饰品 / Dark Gift / 异常+超级风怒
 *   显式拒绝并返回 `unsupported:<reason>`，不再依赖渲染层按钮守卫。
 * - B-02：英雄技能 / 任务奖励 / 手牌 / 血宝石随请求走 pro（渲染层显式传入优先，
 *   否则按 tracker 当前快照补齐），不再让手动模拟顶着 engine:'pro' 却丢掉这些输入。
 * - B-01：basic 回退跑满 FULL_BASIC_ITERS（以前因 payload 无 iterations 被占位档砍到 500），
 *   并以 proFallback 标注；B-08 以 damageCapUnknown 标注未封顶。
 * - B-09 / B-16：最佳站位由 basic 低迭代异步搜出 top-3 候选，再由 pro 逐一复评定胜负。
 */
import {
  FULL_BASIC_ITERS,
  getBgDamageCap,
  simulateBattle,
  summarizeSimResult,
  type SimMinion,
  type SimResult,
  type SimSummary,
} from './bgSim';
import { bgPosScore, lineupSourceOrder, searchBestBgLineupAsync } from './bgBestPos';
import type { SimProContext, SimSideExtras } from './bgSimPro';
import {
  simBasicFallbackAllowed,
  simBlockError,
  simBoardHasMegaWindfury,
  simDamageCapKnown,
  simKnownHealth,
  simManualBlockReason,
  simProAllowed,
  simProResultReady,
  type SanitizedSimBattle,
  type SimBlockReason,
} from './bgSimSanitize';

/** 站位搜索的 basic 迭代数（低迭代快筛，胜负由 pro 复评定） */
export const BG_MANUAL_SEARCH_ITERS = 80;
/** pro 复评的候选数（B-09） */
export const BG_MANUAL_RECHECK_TOP_K = 3;

export interface BgManualSimDeps {
  /** 当前对局的 fail-close 原因（tracker.bgOps.bgLiveSimBlockReason） */
  liveBlockReason(): SimBlockReason | undefined;
  /** 按 tracker 快照补齐增强输入（tracker.bgOps.bgManualSimExtras） */
  liveExtras(
    myHero: string | undefined,
    oppHero: string | undefined,
  ): { myExtras?: SimSideExtras; oppExtras?: SimSideExtras };
  /** 官方引擎（带交互超时的 simulateBattleProRaced）；失败 / 超时 → null */
  pro(
    mine: SimMinion[],
    opp: SimMinion[],
    ctx: SimProContext,
    iterations: number | undefined,
  ): Promise<SimResult | null>;
  /** 简化引擎；缺省 bgSim.simulateBattle（测试注入以观察回退迭代数） */
  basic?: typeof simulateBattle;
}

export type BgManualSimReply =
  | (SimSummary & { bestMine?: number[]; bestMineHeuristic?: boolean })
  | { ok: false; error: string }
  | null;

export async function runBgManualSim(
  parsed: SanitizedSimBattle,
  deps: BgManualSimDeps,
): Promise<BgManualSimReply> {
  const { mine, opp, myTier, oppTier, iterations, myHealth, oppHealth } = parsed;
  const { currentTurn, numberOfPlayersAlive } = parsed;
  const blocked = simManualBlockReason({
    rejectedAnomalies: parsed.rejectedAnomalies,
    anomalies: parsed.anomalies,
    megaWindfury: simBoardHasMegaWindfury(mine, opp),
    live: deps.liveBlockReason(),
  });
  if (blocked) return { ok: false, error: simBlockError(blocked) };
  const live = deps.liveExtras(parsed.myHero, parsed.oppHero);
  const myExtras = parsed.myExtras ?? live.myExtras;
  const oppExtras = parsed.oppExtras ?? live.oppExtras;
  // Duo 已在上方 fail-close：这里恒为 solo 口径
  const damageCap = getBgDamageCap(currentTurn, numberOfPlayersAlive, false);
  const damageCapKnown = simDamageCapKnown(damageCap);
  const knownHealth = simKnownHealth({ damageCapKnown, myHealth, oppHealth });
  const healthCtx = { myHealth, oppHealth, damageCapKnown, damageCap };
  const proCtx: SimProContext = {
    myHero: parsed.myHero,
    oppHero: parsed.oppHero,
    myTier,
    oppTier,
    myHealth,
    oppHealth,
    currentTurn,
    numberOfPlayersAlive,
    damageCapKnown,
    anomalies: parsed.anomalies,
    validTribes: parsed.validTribes,
    ...(myExtras ? { myExtras } : {}),
    ...(oppExtras ? { oppExtras } : {}),
  };
  const toBestMine = (board: readonly SimMinion[]) => lineupSourceOrder(board);
  const proFor = async (board: SimMinion[]): Promise<SimResult | null> => {
    if (!simProAllowed(board, opp)) return null;
    try {
      return await deps.pro(board, opp, proCtx, iterations);
    } catch (e) {
      console.warn('[simulate-bg-battle] pro failed', e);
      return null;
    }
  };
  const basic = deps.basic ?? simulateBattle;
  const basicFor = (board: SimMinion[]): SimResult =>
    basic(board, opp, myTier, oppTier, iterations ?? FULL_BASIC_ITERS, undefined, healthCtx);

  if (parsed.searchBest) {
    // 搜索与结算同口径：低迭代 basic 也按同一伤害上限 / 生命上下文打分
    const found = await searchBestBgLineupAsync(
      mine,
      opp,
      (m, o) => {
        const r = basic(m, o, myTier, oppTier, BG_MANUAL_SEARCH_ITERS, undefined, healthCtx);
        return { win: r.win, tie: r.tie, loss: r.loss };
      },
      { topK: BG_MANUAL_RECHECK_TOP_K },
    );
    if (!found) return null;
    // pro 复评 top-3（B-09）：胜者诅咒下 80 次迭代的榜首常是噪声，由官方引擎定胜负；
    // 首次超时即停止复评，避免用户等待叠加到 3 × 2.5s
    let winner: { board: SimMinion[]; pro: SimResult } | null = null;
    for (const candidate of found.candidates) {
      const pro = await proFor(candidate);
      if (!simProResultReady(pro)) break;
      if (!winner || bgPosScore(pro) > bgPosScore(winner.pro)) winner = { board: candidate, pro };
    }
    // B3：候选是简化引擎低迭代筛出来的（它不懂亡语召唤 / 光环 / 开战，而站位价值
    // 主要就来自这些机制），官方引擎只复评前 BG_MANUAL_RECHECK_TOP_K 名。
    // 把整盘搬进 worker 用 pro 逐候选打分的成本（~121 候选 × 多次单场战斗）放不进
    // 2.5 s 的交互预算，因此维持启发式，但必须如实标注，见 bestMineHeuristic。
    if (winner) {
      return {
        ...summarizeSimResult(winner.pro, knownHealth, { damageCapKnown }),
        bestMine: toBestMine(winner.board),
        bestMineHeuristic: true,
      };
    }
    if (!simBasicFallbackAllowed(parsed.anomalies)) return null;
    return {
      ...summarizeSimResult(basicFor(found.mine), knownHealth, {
        damageCapKnown,
        proFallback: true,
      }),
      bestMine: toBestMine(found.mine),
      bestMineHeuristic: true,
    };
  }

  const pro = await proFor(mine);
  if (simProResultReady(pro)) return summarizeSimResult(pro, knownHealth, { damageCapKnown });
  // 异常局禁止回退 basic（P0-2）：basic 不建模异常，回退即系统性错报，宁可无结果
  if (!simBasicFallbackAllowed(parsed.anomalies)) return null;
  return summarizeSimResult(basicFor(mine), knownHealth, { damageCapKnown, proFallback: true });
}
