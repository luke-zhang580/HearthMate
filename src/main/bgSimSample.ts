/**
 * 官方引擎 outcomeSamples → 一局样本回放摘要。
 *
 * 引擎的 GameSample 每个动作都挂着双方完整盘面快照（BoardEntity 数组），整份丢给渲染层
 * 是几百 KB 量级、而且每帧广播都要 stringify。这里在 worker 内就压成「谁打谁、掉多少血、
 * 谁死了」的扁平步骤表，实体 id 当场解析成 cardId（离开 worker 后就没有盘面可查了）。
 *
 * 纯函数，只按结构取值，不 import 引擎运行时。
 */

/** 单步：一次攻击 / 一次伤害 / 一次阵亡 */
export interface BgSimSampleStep {
  /** 引擎动作类型（attack / damage / minion-death / spawn / start-of-combat …） */
  type: string;
  /** 动作发起方 cardId；解析不到即缺省 */
  source?: string;
  /** 动作目标 cardId */
  target?: string;
  /** 本步造成的伤害合计 */
  damage?: number;
  /** 本步阵亡的随从 cardId */
  deaths?: string[];
}

export interface BgSimSample {
  outcome: 'won' | 'lost' | 'tied';
  steps: BgSimSampleStep[];
  /** 步骤被截断（原始动作数超过上限） */
  truncated?: boolean;
}

/** 单条样本最多保留的步骤数：够看懂一局走向，又不会把广播帧撑大 */
export const BG_SIM_SAMPLE_STEPS_MAX = 40;

interface RawEntity {
  entityId?: number;
  cardId?: string;
}

interface RawAction {
  type?: string;
  playerBoard?: readonly RawEntity[];
  opponentBoard?: readonly RawEntity[];
  sourceEntityId?: number;
  targetEntityId?: number;
  damages?: readonly { targetEntityId?: number; damage?: number }[];
  deaths?: readonly RawEntity[];
}

interface RawOutcomeSamples {
  won?: readonly { actions?: readonly RawAction[] }[];
  lost?: readonly { actions?: readonly RawAction[] }[];
  tied?: readonly { actions?: readonly RawAction[] }[];
}

function nameIndex(action: RawAction): Map<number, string> {
  const index = new Map<number, string>();
  for (const side of [action.playerBoard, action.opponentBoard]) {
    for (const entity of side ?? []) {
      if (entity?.entityId != null && entity.cardId) index.set(entity.entityId, entity.cardId);
    }
  }
  return index;
}

function summarizeActions(actions: readonly RawAction[]): {
  steps: BgSimSampleStep[];
  truncated: boolean;
} {
  const steps: BgSimSampleStep[] = [];
  for (const action of actions) {
    if (steps.length >= BG_SIM_SAMPLE_STEPS_MAX) return { steps, truncated: true };
    const index = nameIndex(action);
    const step: BgSimSampleStep = { type: String(action.type ?? '') };
    const source = action.sourceEntityId != null ? index.get(action.sourceEntityId) : undefined;
    const target = action.targetEntityId != null ? index.get(action.targetEntityId) : undefined;
    if (source) step.source = source;
    if (target) step.target = target;
    const damage = (action.damages ?? []).reduce((sum, d) => sum + Math.max(0, d.damage ?? 0), 0);
    if (damage > 0) step.damage = damage;
    const deaths = (action.deaths ?? [])
      .map((d) => d?.cardId)
      .filter((id): id is string => !!id)
      .slice(0, 8);
    if (deaths.length) step.deaths = deaths;
    // 没有任何可读信息的动作（纯状态推进）不占步骤位
    if (!step.source && !step.target && !step.damage && !step.deaths) continue;
    steps.push(step);
  }
  return { steps, truncated: false };
}

/**
 * 取一条最有代表性的样本：按 won/lost/tied 的实际次数挑占比最高的那一侧。
 * 引擎只在 includeOutcomeSamples 时填 outcomeSamples；没有样本返回 undefined。
 */
export function summarizeOutcomeSamples(
  raw: unknown,
  counts: { won: number; lost: number; tied: number },
): BgSimSample | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const samples = raw as RawOutcomeSamples;
  const ranked: { outcome: BgSimSample['outcome']; n: number }[] = [
    { outcome: 'won', n: counts.won },
    { outcome: 'lost', n: counts.lost },
    { outcome: 'tied', n: counts.tied },
  ].sort((a, b) => b.n - a.n) as { outcome: BgSimSample['outcome']; n: number }[];
  for (const { outcome, n } of ranked) {
    if (n <= 0) continue;
    const actions = samples[outcome]?.[0]?.actions;
    if (!actions?.length) continue;
    const { steps, truncated } = summarizeActions(actions);
    if (!steps.length) continue;
    return { outcome, steps, ...(truncated ? { truncated: true } : {}) };
  }
  return undefined;
}
