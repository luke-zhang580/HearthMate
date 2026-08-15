/**
 * 回放工具卡牌缓存加载：优先标准 CardsDb 缓存路径，失败则兼容旧 cards-*.json。
 * 从 replay.ts 拆出以便单测，避免 import 工具入口时执行 CLI main。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { CardsDb, type CardData } from '../cards';

/**
 * 加载回放用卡牌库：优先 CardsDb 标准路径（cards-{locale}-v6.json），
 * 失败则尝试目录下任意 cards-*.json（兼容旧缓存文件名）并用 loadFromArray 注入。
 */
export async function loadReplayCardsDb(
  db: CardsDb,
  cardsDir: string | undefined,
  locale: string,
): Promise<'v5' | 'legacy' | 'none'> {
  if (!cardsDir) return 'none';
  if (db.hasCache(locale)) {
    await db.load(locale);
    return 'v5';
  }
  let files: string[];
  try {
    files = fs.readdirSync(cardsDir).filter((f) => /^cards-.+\.json$/i.test(f));
  } catch {
    return 'none';
  }
  if (!files.length) return 'none';
  // 优先匹配 locale 子串（如 cards-zhCN.json），否则取第一个
  const preferred =
    files.find((f) => f.toLowerCase().includes(locale.toLowerCase())) ?? files[0]!;
  try {
    const raw = JSON.parse(fs.readFileSync(path.join(cardsDir, preferred), 'utf8')) as CardData[];
    if (!Array.isArray(raw)) return 'none';
    db.loadFromArray(raw);
    return 'legacy';
  } catch {
    return 'none';
  }
}
