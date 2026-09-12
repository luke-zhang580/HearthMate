/**
 * 卡组库重载的在途去重 / 序号判定（渲染层 appDeckLib.reloadDeckLib 用；纯逻辑，主进程 node:test 可 import）。
 *
 * - 默认：有在途请求就复用其 Promise（tab 切换、重试按钮、只读加载不必重复打 IPC）；
 * - force：变更后重载（新增 / 删除 / 编辑保存 / 组卡器保存）不能拿到「变更前就发出的」旧回包，
 *   直接推进序号发起新请求；旧请求晚回时因序号不匹配被整体忽略（X-06）。
 */

export interface DeckLibReloadCtl {
  /** 单调递增的请求序号；回包只在 seq 仍是最新时生效 */
  seq: number;
  /** 当前在途请求（最新序号那一次）；结束后置空 */
  inflight: Promise<void> | null;
}

export interface DeckLibReloadHooks<T> {
  fetch: () => Promise<T>;
  /** 新请求发出前（置 loading、清失败记忆等） */
  onStart: () => void;
  /** 最新序号的请求成功回包 */
  onList: (list: T) => void;
  /** 最新序号的请求失败 */
  onError: () => void;
  /** 每次请求结束（无论新旧成败）：补一次渲染 */
  onSettle: () => void;
}

export interface DeckLibReloadOpts {
  /** true = 不复用在途请求，强制发起新请求（变更后重载） */
  force?: boolean;
}

export function newDeckLibReloadCtl(): DeckLibReloadCtl {
  return { seq: 0, inflight: null };
}

/** 是否应复用在途请求：非 force 且确有在途 */
export function deckLibReloadReusesInflight(
  ctl: DeckLibReloadCtl,
  opts?: DeckLibReloadOpts,
): boolean {
  return !!ctl.inflight && !opts?.force;
}

/** 回包所属序号是否仍是最新（旧请求晚回 → false，整体忽略） */
export function deckLibReloadIsCurrent(ctl: DeckLibReloadCtl, seq: number): boolean {
  return seq === ctl.seq;
}

export function runDeckLibReload<T>(
  ctl: DeckLibReloadCtl,
  hooks: DeckLibReloadHooks<T>,
  opts?: DeckLibReloadOpts,
): Promise<void> {
  if (deckLibReloadReusesInflight(ctl, opts)) return ctl.inflight!;
  hooks.onStart();
  const seq = ++ctl.seq;
  const req = (async () => {
    try {
      const list = await hooks.fetch();
      if (!deckLibReloadIsCurrent(ctl, seq)) return;
      hooks.onList(list);
    } catch {
      if (!deckLibReloadIsCurrent(ctl, seq)) return;
      hooks.onError();
    } finally {
      // 只有最新请求结束才清在途位：被 force 顶掉的旧请求不能把新请求的在途位清掉
      if (deckLibReloadIsCurrent(ctl, seq)) ctl.inflight = null;
      hooks.onSettle();
    }
  })();
  ctl.inflight = req;
  return req;
}
