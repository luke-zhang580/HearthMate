/**
 * 从炉石官网卡牌库 API 抓取全量衍生卡关系，生成 data/related-cards.json。
 * 用法：npm run fetch-related
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fetchRelatedFromBlizzard } from '../relatedData';

async function main(): Promise<void> {
  console.log('fetching card relations from hearthstone.blizzard.com ...');
  const data = await fetchRelatedFromBlizzard((page, total) => {
    process.stdout.write(`\r  page ${page}/${total}`);
  });
  console.log();
  const out = path.join(process.cwd(), 'data', 'related-cards.json');
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, JSON.stringify(data));
  console.log(
    `done: ${Object.keys(data.children).length} cards with children, ${Object.keys(data.parents).length} tokens with parent -> ${out}`,
  );
}

void main();
