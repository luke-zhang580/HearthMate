/**
 * 状态页指纹的「侧栏摘要」子集（docs/12 §3 U6）。
 *
 * renderStatus 每帧都跑——侧栏健康胶囊、就绪进度与更新横幅都由它汇总，而胶囊的
 * err / warn 计数是从状态页各行的 `.kv` 类名统计出来的，所以那些行必须先画对。
 * 代价是：指纹里含整份 `state.hs`，侧车每秒上报一次场景号 / 段位分 / A-01 帧计数，
 * 哪怕人在别的页签，也会把二十多行重写一遍。
 *
 * 这里给出一份「只保留结论」的切片：侧栏在非状态页时按它判重建。
 * 取**减法**而不是列白名单是有意的——将来新增状态行时忘了同步这份口径，结果只是多刷
 * 一次（退回改动前的行为）；白名单漏一项则会让侧栏胶囊停在旧结论上，那才是真 bug。
 */

/** 切掉的高频字段：改不动任何一行的 ok / warn / err 判定 */
interface StatusHsLike {
  /** 当前场景（只写进 `#st-scene` 的正文，无状态色） */
  scene?: string;
  /** 冷启动追赶进度（只写 info 行 `#st-catchup`） */
  catchup?: unknown;
  memReader?: {
    attached: boolean;
    error?: string;
    offsetsSuspect?: boolean;
    accessDenied?: boolean;
    arenaMiss?: string;
    /** 以下都是每秒抖动的展示值 */
    scene?: number;
    rank?: string;
    bgRating?: number;
    arenaDeckFrameStats?: Record<string, { frames: number }>;
  };
}

export function sidebarStatusHsSlice<T extends StatusHsLike>(hs: T): unknown {
  // catchup：追赶期每几百毫秒一跳的字节进度，只写 info 行（C2-08），不改任何结论
  const { scene: _scene, catchup: _catchup, memReader, ...rest } = hs;
  return {
    ...rest,
    // 侧车的 attached / error / offsetsSuspect 决定 `#st-mem` 的 ok / warn / err；
    // 场景号、段位、战棋分与帧计数只是同一行的正文。
    memReader: memReader
      ? {
          attached: memReader.attached,
          error: memReader.error,
          offsetsSuspect: memReader.offsetsSuspect,
          // F2-10：这两项也决定 `#st-mem` 的 warn
          accessDenied: memReader.accessDenied,
          arenaMiss: !!memReader.arenaMiss,
        }
      : null,
  };
}
