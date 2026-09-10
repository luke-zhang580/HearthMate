/** 主播模式：对手名遮罩的起点动作 / 窗口期 / 显隐 / 定时器口径（主进程 streamerMode 与渲染层 overlayHud 共用）。 */

export type StreamerMaskStartAction = 'set' | 'reset' | 'clear' | 'keep';

/** inGame / streamerMode 沿：无起点则记、中途开开关则重置、离局则清 */
export function streamerMaskGameStartAction(
  inGame: boolean,
  hasStart: boolean,
  streamerModeOn: boolean,
  lastStreamerModeOn: boolean | null,
): StreamerMaskStartAction {
  if (!inGame) return 'clear';
  if (!hasStart) return 'set';
  if (streamerModeOn && lastStreamerModeOn === false) return 'reset';
  return 'keep';
}

/** 默认档遮罩显示时长：对局开始起约 20 秒，覆盖 VS 加载画面 */
export const STREAMER_MASK_SHOW_MS = 20_000;

export function streamerMaskWithinWindow(
  startTs: number,
  now: number,
  windowMs = STREAMER_MASK_SHOW_MS,
): boolean {
  return startTs > 0 && now - startTs < windowMs;
}

export function streamerMaskMainVisible(opts: {
  enabled: boolean;
  preview: boolean;
  inGame: boolean;
  always: boolean;
  withinWindow: boolean;
}): boolean {
  return opts.enabled && (opts.preview || (opts.inGame && (opts.always || opts.withinWindow)));
}

export function streamerMaskBgVisible(opts: {
  enabled: boolean;
  preview: boolean;
  inGame: boolean;
  hasBg: boolean;
}): boolean {
  return opts.enabled && (opts.preview || (opts.inGame && opts.hasBg));
}

export function streamerMaskTimerDelay(
  startTs: number,
  now: number,
  windowMs = STREAMER_MASK_SHOW_MS,
  pad = 250,
): number {
  return Math.max(pad, startTs + windowMs - now + pad);
}
