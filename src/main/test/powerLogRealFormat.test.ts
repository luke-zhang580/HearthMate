/**
 * 真实日志格式锚点（P3：Power.log 夹具全部是合成 DSL）。
 *
 * powerLog.test.ts 等 28 个文件都经 fixtures/powerLog.ts 的 L/P/G/fullEntity 拼行，解析器因此
 * 只被喂过「DSL 会生成的那部分形状」。本文件反向锚定：把逐字照抄的真实行文（CRLF、账号块、
 * 嵌套方括号描述符、.NET 泛型 EffectCardId、本地化实体名、META_DATA/BLOCK_END）直接喂进
 * PowerLogParser，断言它仍解析出同样的结论；并锁住 DSL 产出的行必须与真实行同构。
 *
 * 说明（诚实边界）：这只能锚定「今天已知的真实形态」，无法预知暴雪未来的格式漂移——
 * 那需要仓库里存一份真机抓取的 Power.log 样本，目前没有。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { PowerLogParser, type PowerEvent } from '../hs/powerLog';
import {
  REAL_POWER_LOG_LINES,
  REAL_POWER_LOG_TEXT,
  realPowerLogLinesAsWatcherWouldFeed,
} from './fixtures/realPowerLog';
import { fullEntity, G, L, P } from './fixtures/powerLog';

function feedReal(): PowerEvent[] {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  for (const line of realPowerLogLinesAsWatcherWouldFeed()) parser.handleLine(line);
  assert.equal(parser.parseErrorReport(), undefined, '真实格式不得触发 handleLine 的吞异常计数');
  return events;
}

test('真实格式锚点：逐字照抄的 Power.log 片段能解析出揭示 / 打出 / 结算', () => {
  const events = feedReal();

  // SHOW_ENTITY 的实体名里嵌了方括号（UNKNOWN ENTITY [cardType=INVALID]），
  // 描述符解析必须取到最内层的 id / cardId 而不是被内层括号截断
  const reveal = events.find((e) => e.type === 'reveal' && e.entityId === 23);
  assert.ok(reveal && reveal.type === 'reveal');
  assert.equal(reveal.cardId, 'CS2_029');
  assert.equal(reveal.controller, 1);
  assert.equal(reveal.zone, 'HAND');

  // BLOCK 内缩进一层的 TAG_CHANGE + .NET 泛型 EffectCardId + Target=[…] 描述符
  const played = events.find(
    (e) => e.type === 'zone' && e.entityId === 23 && e.from === 'HAND' && e.to === 'PLAY',
  );
  assert.ok(played && played.type === 'zone');
  assert.equal(played.cardId, 'CS2_029');
  assert.equal(played.controller, 1);
  assert.equal(played.cardType, 'SPELL');
  assert.equal(played.beingPlayed, true, 'BLOCK_START BlockType=PLAY 必须标记为主动打出');

  assert.deepEqual(
    events.filter((e) => e.type === 'turn').map((e) => (e.type === 'turn' ? e.turn : -1)),
    [1],
  );

  // 本地化玩家名（中文 + # 战网 ID）与 PLAYSTATE 结算
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.result, 'WON');
  assert.equal(over.myName, '我#12345');
  assert.equal(over.oppName, 'Rival#456');
});

test('真实格式锚点：CRLF 由 logWatcher 剥掉；若 \\r 混进解析器，标签值会被污染', () => {
  assert.ok(REAL_POWER_LOG_TEXT.includes('\r\n'), '夹具必须保持 CRLF 的真实磁盘形态');
  const stripped = realPowerLogLinesAsWatcherWouldFeed();
  assert.deepEqual(stripped, [...REAL_POWER_LOG_LINES]);
  for (const line of stripped) assert.equal(line.includes('\r'), false);

  // 反向证明这道剥离不是可有可无的：带 \r 直接喂解析器，PLAYSTATE 值变成 'LOST\r'，结算丢失
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  for (const line of REAL_POWER_LOG_TEXT.split('\n').filter((l) => l.length > 0)) {
    parser.handleLine(line);
  }
  assert.equal(
    events.some((e) => e.type === 'gameOver'),
    false,
    '未剥 \\r 时不应还能正常结算——否则这条锚点没有意义',
  );
});

/** FULL_ENTITY / SHOW_ENTITY 之下的标签行（4 空格缩进）；GameEntity/Player 之下是 8 空格，另算 */
const l4 = (line: string): boolean => /\(\) - {5}tag=/.test(line);

test('DSL 夹具与真实行文同构：L/P/G 与 fullEntity 产出的每一行都符合真实行首格式', () => {
  // 真实行首：`D HH:MM:SS.fffffff <Logger>() - `（解析器的 RE_LINE / RE_POWER 就按这个切）
  const REAL_PREFIX = /^[DWEI] \d{2}:\d{2}:\d{2}\.\d{7} GameState\.DebugPrint(?:Power|Game)\(\) - /;
  for (const line of REAL_POWER_LOG_LINES) {
    if (line.startsWith('D ') && line.includes('DebugPrint')) {
      assert.match(line, REAL_PREFIX, `真实夹具行首漂移: ${line}`);
    }
  }
  const dsl = [
    L('GameState.DebugPrintPower() - CREATE_GAME'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    G('GameType=GT_RANKED'),
    ...fullEntity(23, 'CS2_029', 'HAND', 1, 'SPELL'),
  ];
  for (const line of dsl) assert.match(line, REAL_PREFIX, `DSL 产出的行与真实行首不同构: ${line}`);
  // fullEntity 的标签块必须是真实日志里的 4 空格缩进 `    tag=K value=V`
  //（行首 `() - ` 自带一个空格，所以整体是 dash + 5 空格）
  const TAG_INDENT = /\(\) - {5}tag=\w+ value=\S*$/;
  for (const line of fullEntity(23, 'CS2_029', 'HAND', 1, 'SPELL').slice(1)) {
    assert.match(line, TAG_INDENT, line);
  }
  // 真实片段里的标签行同构（同一缩进口径，DSL 与真实日志不得各走各的）
  for (const line of REAL_POWER_LOG_LINES.filter((l) => /\btag=\w+ value=/.test(l))) {
    if (l4(line)) assert.match(line, TAG_INDENT, line);
  }
});
