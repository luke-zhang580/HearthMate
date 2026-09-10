/**
 * 真实格式的 Power.log 片段（P3：夹具全是合成 DSL，真实日志格式漂移测不出来）。
 *
 * 与 ./powerLog.ts 的区别：那份是**合成 DSL**——用 L/P/G 拼前缀、用 fullEntity() 拼标签块，
 * 好处是可读，代价是「解析器只被喂过 DSL 会生成的那部分形状」。本模块反过来：每一行都是
 * 逐字照抄的真实行文，包含 DSL 从不产出的形态：
 *   - Windows 换行（真实 Power.log 是 CRLF；\r 由 logWatcher 剥掉，见 hs/logWatcher.ts:83 等 4 处）；
 *   - `Player EntityID=2 PlayerID=1 GameAccountId=[hi=… lo=…]` 的账号块；
 *   - 缩进层级：GameEntity / Player 是 4 空格，其下的 tag 是 8 空格，BLOCK 内的行也多缩进一层；
 *   - 方括号实体描述符里嵌方括号：`entityName=UNKNOWN ENTITY [cardType=INVALID] id=23 …`；
 *   - EffectCardId 的 .NET 泛型串 ``System.Collections.Generic.List`1[System.String]``；
 *   - Target=[…] 也是一个完整描述符（不是数字）；
 *   - 本地化（中文）实体名与带 # 的战网 ID；
 *   - META_DATA / BLOCK_END 这类不产生事件、但必须被安全忽略的行。
 *
 * 约束：本模块不得含任何 assert —— 断言只属于测试文件。
 */

/** 一局最小但格式真实的对局：我方 CS2_029 揭示 → 打出 → 对手 LOST。逐行照抄，勿"顺手整理"缩进。 */
export const REAL_POWER_LOG_LINES: readonly string[] = [
  'D 03:14:15.1234567 GameState.DebugPrintPower() - CREATE_GAME',
  'D 03:14:15.1234567 GameState.DebugPrintPower() -     GameEntity EntityID=1',
  'D 03:14:15.1234567 GameState.DebugPrintPower() -         tag=STEP value=BEGIN_FIRST',
  'D 03:14:15.1234567 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=144115193835963207 lo=42424242]',
  'D 03:14:15.1234567 GameState.DebugPrintPower() -         tag=PLAYSTATE value=PLAYING',
  'D 03:14:15.1234567 GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=144115193835963207 lo=13371337]',
  'D 03:14:15.1234567 GameState.DebugPrintGame() - BuildNumber=210000',
  'D 03:14:15.1234567 GameState.DebugPrintGame() - GameType=GT_RANKED',
  'D 03:14:15.1234567 GameState.DebugPrintGame() - FormatType=FT_STANDARD',
  'D 03:14:15.1234567 GameState.DebugPrintGame() - PlayerID=1, PlayerName=我#12345',
  'D 03:14:15.1234567 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Rival#456',
  'D 03:14:16.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=23 CardID=',
  'D 03:14:16.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND',
  'D 03:14:16.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1',
  'D 03:14:16.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=INVALID',
  'D 03:14:16.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=23 zone=HAND zonePos=2 cardId= player=1] CardID=CS2_029',
  'D 03:14:16.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL',
  'D 03:14:17.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=1',
  'D 03:14:17.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=[entityName=火球术 id=23 zone=HAND zonePos=2 cardId=CS2_029 player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=[entityName=Rival id=3 zone=PLAY zonePos=0 cardId= player=2] SubOption=-1',
  'D 03:14:17.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=[entityName=火球术 id=23 zone=HAND zonePos=2 cardId=CS2_029 player=1] tag=ZONE value=PLAY',
  'D 03:14:17.0000000 GameState.DebugPrintPower() -     META_DATA - Meta=TARGET Data=0 InfoCount=1',
  'D 03:14:17.0000000 GameState.DebugPrintPower() - BLOCK_END',
  'D 03:14:18.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=Rival#456 tag=PLAYSTATE value=LOST',
  'D 03:14:18.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
];

/** 真实磁盘形态：CRLF 结尾、末尾带换行 */
export const REAL_POWER_LOG_TEXT = REAL_POWER_LOG_LINES.join('\r\n') + '\r\n';

/** 按 logWatcher 的口径切分并剥掉 \r（hs/logWatcher.ts:83 / 554 / 1049 / 1243 同一处理） */
export function realPowerLogLinesAsWatcherWouldFeed(text = REAL_POWER_LOG_TEXT): string[] {
  return text
    .split('\n')
    .filter((l) => l.length > 0)
    .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l));
}
