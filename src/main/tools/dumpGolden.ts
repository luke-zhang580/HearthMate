/**
 * `npm run dump-golden` 的入口壳。
 *
 * 只做一件事：在加载任何会算日期的模块**之前**把进程钉到 UTC，然后动态载入实现。
 * （ESM 的 import 会提升，写在同一个文件里的 `useGoldenTimezone()` 挡不住实现模块的
 * 顶层日期计算；分成两个文件是最省事的保证。）
 */
import * as path from 'node:path';
import { useGoldenTimezone } from './goldenClock';

async function main(): Promise<void> {
  if (!useGoldenTimezone()) {
    console.error('[dump-golden] 无法把进程时区设为 UTC，金标会随机器时区漂移；中止。');
    process.exit(1);
  }
  const { dumpGolden } = await import('./dumpGoldenMain.js');
  const args = process.argv.slice(2);
  const flag = (name: string): string | undefined => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : undefined;
  };
  // dist/main/tools/dumpGolden.js → 仓库根
  const repoRoot = path.resolve(__dirname, '../../..');
  const out = flag('--out');
  dumpGolden({
    repoRoot,
    ...(out ? { outDir: path.resolve(repoRoot, out) } : {}),
    ...(flag('--record-dir') ? { recordDir: path.resolve(repoRoot, flag('--record-dir')!) } : {}),
    skipRecord: args.includes('--skip-record'),
  });
}

void main();
