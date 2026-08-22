/**
 * 从本机 Overwolf Firestone 解包 RELATED_CARDS，写入 data/firestone-pack.json。
 * 用法：npm run extract-firestone
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { extractLocalFirestonePack, findLocalFirestone } from '../firestoneExtract';

function main(): void {
  const install = findLocalFirestone();
  if (!install) {
    console.error('local Firestone Overwolf extension not found');
    process.exitCode = 1;
    return;
  }
  console.log(`extracting Firestone ${install.version}`);
  console.log(`  related: ${install.relatedJs}`);
  if (install.mainJs) console.log(`  main: ${install.mainJs}`);
  const pack = extractLocalFirestonePack();
  if (!pack) {
    console.error('extract failed');
    process.exitCode = 1;
    return;
  }
  const out = path.join(process.cwd(), 'data', 'firestone-pack.json');
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, JSON.stringify(pack));
  console.log(
    `done: ${Object.keys(pack.related).length} related sources, ${Object.keys(pack.groups).length} named groups, DARK_GIFTS=${pack.groups.DARK_GIFTS?.length ?? 0} -> ${out}`,
  );
}

void main();
