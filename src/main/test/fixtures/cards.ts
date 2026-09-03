/**
 * 假卡库夹具。各测试文件的卡表本身是各自专用的输入数据（不共享）；这里只抽出
 * 10 个文件里逐字相同的外壳：临时目录上的 CardsDb + loadFromArray。
 */
import * as os from 'node:os';
import { CardsDb, CardData } from '../../cards';

/** `new CardsDb(os.tmpdir())` 并载入给定假卡 */
export function cardsDb(cards: CardData[]): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(cards);
  return db;
}
