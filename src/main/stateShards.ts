/**
 * 广播分片（M3）：把低频大块从每帧 `state` 里拆出去，无 electron 依赖。
 *
 * 此前 `state` 一帧带全量 settings（含 ≤64 KB skinAdvancedJson、≤16 KB 设置快照）、
 * metaStats 全表、cloud.archetypes、bgPool，任一字段变化就整包克隆给最多 6 个窗口，
 * 去重指纹还要把整包 `JSON.stringify` 一遍。实际每帧真正在变的只有对局态那几十个字段。
 *
 * 分片后：`state` 只含对局态（指纹也只序列化这部分），低频块走 `state-shard` 推送，
 * 且只在**引用变化**时推——这几块在 buildState 里都已按版本号/输入键记忆化，
 * 引用不变即内容不变，于是低频块彻底不再参与每帧序列化。
 */

/** 拆出去的低频块。顺序即 preload 侧合并顺序，两边必须一致（stateShards.test 锁定）。 */
export const STATE_SHARD_KEYS = [
  'settings',
  'metaStats',
  'metaStatsSources',
  'metaStatsSample',
  'cloud',
  'bgPool',
] as const;

export type StateShardKey = (typeof STATE_SHARD_KEYS)[number];

/** 主进程 → 渲染层的分片推送通道 */
export const STATE_SHARD_CHANNEL = 'state-shard';

export type StateShards = { [K in StateShardKey]?: unknown };

/**
 * 把整份 state 拆成「热帧」与「分片」。热帧是原对象去掉分片键后的浅拷贝：
 * 分片值本身不复制，仍是 buildState 记忆化后的同一引用。
 */
export function splitStateShards<T extends Record<string, unknown>>(
  state: T,
): { hot: Record<string, unknown>; shards: StateShards } {
  const hot: Record<string, unknown> = { ...state };
  const shards: StateShards = {};
  for (const key of STATE_SHARD_KEYS) {
    if (!(key in state)) continue;
    shards[key] = state[key];
    delete hot[key];
  }
  return { hot, shards };
}

/**
 * 相对某个窗口「已收到的分片」求增量。
 * `sent` 为 undefined（新窗口 / 刷新后）时返回全量，保证渲染层第一帧就拿得到 settings。
 */
export function stateShardDelta(
  sent: StateShards | undefined,
  current: StateShards,
): StateShards | null {
  let out: StateShards | null = null;
  for (const key of STATE_SHARD_KEYS) {
    if (!(key in current)) continue;
    if (sent && key in sent && sent[key] === current[key]) continue;
    (out ??= {})[key] = current[key];
  }
  return out;
}

/** 已发分片 + 本次增量 → 该窗口的新「已发」快照 */
export function mergeSentShards(sent: StateShards | undefined, delta: StateShards): StateShards {
  return { ...(sent ?? {}), ...delta };
}

/**
 * 渲染层侧的合并（preload 内联了同一份逻辑——sandbox preload 不能 require 本模块）：
 * 热帧缺哪个分片就从缓存补哪个，已自带的（get-state 的完整快照）不覆盖。
 */
export function mergeStateShards(
  hot: Record<string, unknown>,
  cache: StateShards,
): Record<string, unknown> {
  const out: Record<string, unknown> = { ...hot };
  for (const key of STATE_SHARD_KEYS) {
    if (key in out) continue;
    if (key in cache) out[key] = cache[key];
  }
  return out;
}
