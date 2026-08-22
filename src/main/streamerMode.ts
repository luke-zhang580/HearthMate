/**
 * 主播模式对手名脱敏（纯函数，无 electron 依赖，可单测）。
 *
 * 仅在 streamerMode 开启时由 main.ts 的出口（buildState / get-matches IPC）调用，
 * 对下发副本做选择性替换，**不改动 tracker / MatchStore 的底层数据**，
 * 关闭开关后原名自然恢复。风格对齐既有的 redactedSettings() 密钥脱敏。
 */

/** 脱敏文案（由调用方从 i18n 解析后传入，保持本函数纯净） */
export interface MaskLabels {
  /** 构筑对手名替换文案（如「对手」） */
  opponent: string;
  /** 战棋玩家序号文案，如 (n) => `对手 ${n}`；缺省回退 opponent */
  opponentN?: (n: number) => string;
  /** 我自己的名字（BattleTag）：战棋玩家名脱敏时保留 */
  myName?: string;
}

export function streamerShouldMaskState(enabled: boolean): boolean {
  return !!enabled;
}

/** maskOpponentNames 需要触达的 state 结构子集（AppState 结构兼容） */
export interface MaskableState {
  opp: { name?: string };
  bg: {
    heroes: { name: string; playerName?: string }[];
    oppMmr?: { name: string; rating: number; rank?: number }[];
  } | null;
}

/**
 * BattleTag 形态（如 Player#1234）才视为玩家名。
 * 战棋面板 heroes[].name 正常为英雄卡名（不含 '#'），保留即符合规格的
 * 「直接用英雄名」档；将来若混入真实玩家名（日志携带 BattleTag）则兜底替换。
 */
export function looksLikeBattleTag(name: string): boolean {
  return /#\d+/.test(name);
}

/** 展示用昵称：剥掉 #数字 */
export function battleTagNick(name: string): string {
  return name.split('#')[0];
}

/** i18n 模板 `对手 {n}` → `对手 2` */
export function formatMaskOpponentN(template: string, n: number): string {
  return template.split('{n}').join(String(n));
}

/**
 * 广播 state 出口脱敏：
 * - 构筑对手名 opp.name（悬浮层/主窗口对手面板副标题的来源）→ labels.opponent；
 * - 战棋 bg.heroes[].name：保留「我」的名字与英雄卡名，其余 BattleTag 形态
 *   玩家名依次替换为「对手 N」。
 * 返回替换过的浅拷贝分支，入参对象不被修改。
 */
export function maskOpponentNames<T extends MaskableState>(state: T, labels: MaskLabels): T {
  let out = state;
  if (state.opp?.name) {
    out = { ...out, opp: { ...out.opp, name: labels.opponent } };
  }
  const bg = state.bg;
  const heroes = bg?.heroes;
  if (
    bg &&
    heroes?.length &&
    (bg.oppMmr?.length ||
      heroes.some((h) => h.playerName || shouldMaskBgName(h.name, labels.myName)))
  ) {
    let n = 0;
    out = {
      ...out,
      bg: {
        ...bg,
        heroes: heroes.map((h) => {
          const maskName = shouldMaskBgName(h.name, labels.myName);
          if (!maskName && !h.playerName) return h;
          const next = { ...h };
          delete next.playerName;
          if (maskName) {
            n += 1;
            next.name = labels.opponentN ? labels.opponentN(n) : labels.opponent;
          }
          return next;
        }),
        oppMmr: undefined,
      },
    };
  }
  return out;
}

function shouldMaskBgName(name: string, myName?: string): boolean {
  if (!name || !looksLikeBattleTag(name)) return false;
  return !myName || name !== myName;
}

/**
 * 战绩列表出口脱敏（get-matches IPC）：每条记录的 oppName → label；
 * myName（我自己）与其余字段（含战棋英雄名 bgHeroName，为卡名非玩家名）保持不变。
 */
export function maskMatchOpponentNames<T extends { oppName?: string }>(
  list: T[],
  label: string,
): T[] {
  return list.map((m) => (m.oppName ? { ...m, oppName: label } : m));
}

export function visibleMatchRecords<T extends { oppName?: string }>(
  records: T[],
  streamerMode: boolean,
  opponentLabel: string,
): T[] {
  return streamerMode ? maskMatchOpponentNames(records, opponentLabel) : records;
}

/** 默认档遮罩显示时长：对局开始起约 20 秒，覆盖 VS 加载画面 */
export const STREAMER_MASK_SHOW_MS = 20_000;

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
