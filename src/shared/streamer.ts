/** 主播模式：对局开始时对手名遮罩动作判定（主进程 streamerMode 与渲染层 overlayHud 共用）。 */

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
