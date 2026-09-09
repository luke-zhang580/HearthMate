/**
 * buildState 的记忆化小件（无 electron 依赖，可单测）：
 * - MemoCell：按字符串 key 缓存上一次计算结果（key 相同直接复用同一引用，
 *   序列化去重与 IPC 结构化克隆都能少一份工作）；
 * - dayKeyOf：本地日历日 key，供「今日会话」「赛季窗口」这类按天变化的派生值做 key。
 */

export class MemoCell<T> {
  private key: string | undefined;
  private value: T | undefined;

  /** key 不变返回缓存值；否则重算并缓存。compute 抛错时不更新缓存。 */
  get(key: string, compute: () => T): T {
    if (this.key === key) return this.value as T;
    const next = compute();
    this.key = key;
    this.value = next;
    return next;
  }

  /** 当前缓存 key（无缓存时 undefined）；调试 / 测试用 */
  get currentKey(): string | undefined {
    return this.key;
  }

  clear(): void {
    this.key = undefined;
    this.value = undefined;
  }
}

/** 本地日历日 key（YYYY-M-D），跨午夜自然失效 */
export function dayKeyOf(nowMs: number): string {
  const d = new Date(nowMs);
  return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`;
}

/** 多个版本号 / 标识拼成 memo key；`\0` 分隔避免 "1"+"12" 与 "11"+"2" 撞车 */
export function memoKey(
  ...parts: readonly (string | number | boolean | undefined | null)[]
): string {
  return parts.map((p) => (p == null ? '' : String(p))).join('\0');
}
