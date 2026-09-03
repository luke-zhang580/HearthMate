/**
 * Tracker / PowerLogParser 的构造夹具。
 */
import * as os from 'node:os';
import { CardsDb } from '../../cards';
import { PowerLogParser, PowerEvent } from '../../hs/powerLog';
import { defaultSettings } from '../../settings';
import { Tracker } from '../../tracker';

/** `new Tracker(db, () => defaultSettings('zh-CN'))`；db 缺省为空的临时目录卡库 */
export function makeTracker(
  db: CardsDb = new CardsDb(os.tmpdir()),
  getSettings: ConstructorParameters<typeof Tracker>[1] = () => defaultSettings('zh-CN'),
): Tracker {
  return new Tracker(db, getSettings);
}

/** 裸解析器 + 事件收集数组（powerLog / battlegrounds 解析器用例的公共开头） */
export function newParserHarness(): { parser: PowerLogParser; events: PowerEvent[] } {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  return { parser, events };
}
