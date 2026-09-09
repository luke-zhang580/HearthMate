/**
 * 合成 Power.log 行的共享 DSL（测试夹具抽取批）。
 *
 * 此前 28 个测试文件各自复制一份 L/P/G + fullEntity + 开局前奏；本模块的每个无参预设都是
 * 原复制块的逐字搬迁，带参数的版本（gameHeader / bgGameHeader / rankedGameInfo）按各站点
 * 实参展开后与原文逐行相同（迁移时以运行期喂入行的全量追踪逐字节比对过）。
 *
 * 约束：本模块不得含任何 assert —— 断言只属于测试文件。
 */
import type { Tracker } from '../../tracker';

/** 夹具缺省时间戳；需要思考时长 / 对局时长 / sourceKey 覆盖的用例传第二参 `HH:MM:SS.fffffff` */
export const FIXTURE_TIME = '10:00:00.0000000';
export const L = (s: string, time: string = FIXTURE_TIME) => `D ${time} ${s}`;
export const P = (s: string, time?: string) => L(`GameState.DebugPrintPower() - ${s}`, time);
export const G = (s: string, time?: string) => L(`GameState.DebugPrintGame() - ${s}`, time);

/**
 * FULL_ENTITY 四行块。extraTags 兼容两种历史写法：
 *  - Record<string, string | number> → 逐项 `tag=K value=V`（战棋文件）
 *  - string[] → 原样 `tag=... value=...` 行（creator / oppSummoned / secretSource）
 */
export function fullEntity(
  id: number,
  cardId: string,
  zone: string,
  controller: number,
  cardType: string,
  extraTags: Record<string, string | number> | string[] = {},
): string[] {
  const lines = [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
  if (Array.isArray(extraTags)) {
    for (const t of extraTags) lines.push(P(`    ${t}`));
  } else {
    for (const [k, v] of Object.entries(extraTags)) lines.push(P(`    tag=${k} value=${v}`));
  }
  return lines;
}

/** 盖下的隐藏奥秘实体（CardID 为空；默认对手 controller=2 的实体 50） */
export function secretEntity(id = 50, controller = 2): string[] {
  return fullEntity(id, '', 'SECRET', controller, 'SPELL');
}

/**
 * 构筑开局：CREATE_GAME + GameEntity(+ZONE=PLAY) + 双方 Player（CONTROLLER / CARDTYPE / +HERO_ENTITY 10、11）。
 * 缺省即 12 行完整版；zonePlay=false 去掉 GameEntity 的 ZONE 行，heroEntity=false 去掉两行 HERO_ENTITY。
 */
export function gameHeader(opts: { zonePlay?: boolean; heroEntity?: boolean } = {}): string[] {
  const { zonePlay = true, heroEntity = true } = opts;
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    ...(zonePlay ? [P('        tag=ZONE value=PLAY')] : []),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...(heroEntity ? [P('        tag=HERO_ENTITY value=10')] : []),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...(heroEntity ? [P('        tag=HERO_ENTITY value=11')] : []),
  ];
}

/** 最简开局：GameEntity 与双方 Player 都只带 CARDTYPE */
export function minimalGameHeader(): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
  ];
}

/**
 * 战棋开局：CREATE_GAME + GameEntity(+ZONE=PLAY) + N 名 Player（CONTROLLER / CARDTYPE / PLAYER_ID）。
 * 第 n 名玩家：EntityID=n+1、PlayerID=n、GameAccountId=[hi=1 lo=n+1]。
 */
export function bgGameHeader(opts: { zonePlay?: boolean; players?: number } = {}): string[] {
  const { zonePlay = true, players = 2 } = opts;
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    ...(zonePlay ? [P('        tag=ZONE value=PLAY')] : []),
  ];
  for (let n = 1; n <= players; n++) {
    lines.push(
      P(`    Player EntityID=${n + 1} PlayerID=${n} GameAccountId=[hi=1 lo=${n + 1}]`),
      P(`        tag=CONTROLLER value=${n}`),
      P('        tag=CARDTYPE value=PLAYER'),
      P(`        tag=PLAYER_ID value=${n}`),
    );
  }
  return lines;
}

/** 标准天梯对局信息块：BuildNumber / GameType / FormatType / ScenarioID + 双方玩家名 */
export function rankedGameInfo(opts: { formatType?: string; oppName?: string } = {}): string[] {
  const { formatType = 'FT_STANDARD', oppName = 'UNKNOWN HUMAN PLAYER' } = opts;
  return [
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G(`FormatType=${formatType}`),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G(`PlayerID=2, PlayerName=${oppName}`),
  ];
}

/** 调度 → MAIN_READY → TURN=1 → 我方为当前玩家 */
export function mulliganToTurn1(): string[] {
  return [
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

/** `tracker.feedPower(lines, false)` 的简写 */
export function feed(tracker: Tracker, lines: string[]): void {
  tracker.feedPower(lines, false);
}
