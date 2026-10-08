/**
 * 安装包体积预算（E1-11 / EN-17 的另一半）：CI 出包之后断言 msi / nsis 都不超过上限。
 *
 * 为什么是 40 MiB：随包资源约 2 MB（卡库快照两份各有 3 MB 上限、规则表、locales），
 * release + LTO 的 hearthmate.exe 在 NSIS（LZMA）/ MSI（CAB）压缩后预计十几 MB，
 * `webviewInstallMode = embedBootstrapper`（D-17）再加约 1.8 MB。40 MiB 留出一倍余量，
 * 同时能拦住「误切成 offlineInstaller（+127 MB）」「把大文件打进 resources」这类失控。
 * 首批真机 / CI 出包实测后按实际体积收紧（CI 日志逐个打印体积）。
 *
 * 收紧（IR2-H-16）：`scripts/installer-size-baseline.json` 登记最近一次实测（按安装包种类 `msi` / `nsis`），
 * 有登记时该种类的上限 = 实测 × (1 + headroom)（缺省 20%），且不超过 40 MiB 总闸；日志逐个打印与基线的差值。
 * 没有登记（首批实测之前）时仍按 40 MiB，并提示回填基线。
 *
 * 主窗切到 WASM（r13 w3-switch）后的估计：frontendDist 多出 hm-ui 主窗包——wasm 原始约 2.8 MB（gzip -9 -n 上限 1 130 000 B，
 * 见 crates/hm-ui/size-budget.json）、胶水 JS 约 66 KB、styles/ 约 0.3 MB、icons.svg 36 KB、内置纹理 13 KB。tauri-codegen 把 frontendDist
 * 以 brotli 压进 exe（wasm 的 brotli 约为 gzip 的 0.75–0.85 倍），NSIS LZMA / MSI CAB 对已压缩数据几乎再压不动，
 * 所以每个安装包预计 **+0.9～1.2 MB**；fixtures / samples / locales 不装配（stage 的 HM_UI_SKIP）。离 40 MiB 总闸仍有一倍
 * 以上余量，上限与基线规则不变；首批 WASM 主窗出包后照常把实测回填 installer-size-baseline.json。
 *
 * r14-ovl-trial：hm-ui 悬浮层页 `overlay.html` 与悬浮层包（`hm-ui-overlay_bg.wasm` + 胶水 JS）也随包（当时供隐藏设置键
 * `overlayEngine = "wasm"` 的真机试用；样式表 / 图标 / 纹理与主窗共用，不重复）。悬浮层包 gz 上限 580 000 B（批 4 + 5 估算
 * 约 477～572 KB，fix14-compile 实测约 823 KB，上调待 U2，见 crates/hm-ui/size-budget.json），brotli 内嵌后约
 * 0.75–0.85 倍，胶水 JS 与页面再加约 0.02 MB → 每个安装包再 **+0.4～0.7 MB**（合计较 r12 约 +1.3～1.9 MB）。
 * r15（U1 一步到位）删 TS 悬浮层：`renderer/overlay.html`（约 73 KB，含内联 sprite）、悬浮层专用 29 个 TS 模块的 JS
 * 产物（源码约 0.42 MB，tsc 产物同量级）与 TS 树里的悬浮层两张样式表（约 110 KB）不再随包，原始体积约 −0.6 MB、brotli
 * 后约 −0.1～0.15 MB（粗估，以出包实测为准）；常量与基线规则不变。
 *
 * r15 删 TS 主窗：TS 树少了主窗页与 52 个模块（源码约 0.88 MB，gzip 约 0.26 MB，tsc 产物去类型后更小）与主窗两张样式表
 * 的副本（约 0.12 MB），安装包相对 r14 估计再少约 0.2～0.3 MB；上限与基线规则不变。
 *
 * 用法：node scripts/check-installer-size.mjs [bundle 目录，缺省 target/release/bundle]
 * 找不到任何安装包也算失败（出包步骤悄悄没产物时不能静默放行）。
 */
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** 单个安装包的体积上限（字节）：总闸，登记了实测基线时再按基线收紧（见模块头）。 */
export const INSTALLER_MAX_BYTES = 40 * 1024 * 1024;

/** 实测基线文件（相对仓库根）。 */
export const BASELINE_FILE = 'scripts/installer-size-baseline.json';

/** 基线之上允许的增长比例（缺省 20%）。 */
export const DEFAULT_HEADROOM = 0.2;

/** 安装包文件名 → 种类（`msi` / `nsis`）；认不出返回 null。 */
export function installerKind(file) {
  const name = path.basename(String(file)).toLowerCase();
  if (name.endsWith('.msi')) return 'msi';
  if (name.endsWith('-setup.exe')) return 'nsis';
  return null;
}

/**
 * 解析基线 JSON（`{ "installers": { "msi": 字节, "nsis": 字节 }, "headroom"?: 0.2, "measuredAt"?: "…" }`）。
 * 形状不对返回 null（按没有基线处理，不让一份坏文件把闸放宽或卡死）。
 */
export function parseBaseline(text) {
  let raw;
  try {
    raw = JSON.parse(text);
  } catch {
    return null;
  }
  const installers = raw?.installers;
  if (!installers || typeof installers !== 'object') return null;
  const out = {};
  for (const kind of ['msi', 'nsis']) {
    const bytes = installers[kind];
    if (bytes === undefined) continue;
    if (!Number.isSafeInteger(bytes) || bytes <= 0) return null;
    out[kind] = bytes;
  }
  if (Object.keys(out).length === 0) return null;
  const headroom = raw.headroom ?? DEFAULT_HEADROOM;
  if (typeof headroom !== 'number' || !(headroom >= 0 && headroom <= 1)) return null;
  return { installers: out, headroom, measuredAt: raw.measuredAt ?? null };
}

/** 某个安装包的上限：有该种类的基线时 = 基线 × (1 + headroom)（向下取整），且不超过总闸。 */
export function installerLimit(file, baseline) {
  const kind = installerKind(file);
  const base = kind && baseline?.installers?.[kind];
  if (!base) return INSTALLER_MAX_BYTES;
  return Math.min(INSTALLER_MAX_BYTES, Math.floor(base * (1 + baseline.headroom)));
}

/** bundle 目录下认作安装包的文件：`msi/*.msi` 与 `nsis/*-setup.exe`（与 release.yml 收集口径一致）。 */
export function listInstallers(bundleDir) {
  const out = [];
  for (const [sub, test] of [
    ['msi', (n) => n.toLowerCase().endsWith('.msi')],
    ['nsis', (n) => n.toLowerCase().endsWith('-setup.exe')],
  ]) {
    const dir = path.join(bundleDir, sub);
    if (!existsSync(dir)) continue;
    for (const name of readdirSync(dir)) {
      if (!test(name)) continue;
      const file = path.join(dir, name);
      out.push({ file, bytes: statSync(file).size });
    }
  }
  return out;
}

/**
 * 超预算的安装包（纯函数，便于单测）。第二个参数给数字 = 统一上限；给基线对象（{@link parseBaseline}）
 * = 按种类取上限（{@link installerLimit}）；缺省 = 总闸。
 */
export function oversizedInstallers(installers, limit = INSTALLER_MAX_BYTES) {
  const limitOf = (i) =>
    typeof limit === 'number' ? limit : installerLimit(i.file, limit ?? null);
  return installers.filter((i) => i.bytes > limitOf(i));
}

/** 读仓库里的基线文件；缺失 / 形状不对返回 null。 */
function readBaseline() {
  const file = path.join(fileURLToPath(new URL('..', import.meta.url)), BASELINE_FILE);
  if (!existsSync(file)) return null;
  return parseBaseline(readFileSync(file, 'utf8'));
}

const mib = (bytes) => `${(bytes / 1024 / 1024).toFixed(1)} MiB`;

function main(argv) {
  const bundleDir = path.resolve(argv[0] ?? path.join('target', 'release', 'bundle'));
  const installers = listInstallers(bundleDir);
  if (installers.length === 0) {
    console.error(`[installer-size] ${bundleDir} 下没有 msi / nsis 安装包`);
    return 1;
  }
  const baseline = readBaseline();
  if (!baseline) {
    console.log(
      `[installer-size] 未登记实测基线（${BASELINE_FILE}）：按总闸 ${mib(INSTALLER_MAX_BYTES)}；` +
        '首批出包后把下面的字节数回填进基线即可收紧到「实测 + 20%」',
    );
  }
  for (const i of installers) {
    const kind = installerKind(i.file);
    const base = kind ? baseline?.installers?.[kind] : undefined;
    const delta = base
      ? `，较基线 ${i.bytes >= base ? '+' : '-'}${mib(Math.abs(i.bytes - base))}` +
        `（${(((i.bytes - base) / base) * 100).toFixed(1)}%）`
      : '';
    console.log(
      `[installer-size] ${path.basename(i.file)}：${mib(i.bytes)}（${i.bytes} 字节；上限 ` +
        `${mib(installerLimit(i.file, baseline))}${delta}）`,
    );
  }
  const over = oversizedInstallers(installers, baseline);
  if (over.length > 0) {
    console.error(
      `[installer-size] 超出体积预算：${over.map((i) => `${path.basename(i.file)} ${mib(i.bytes)}`).join('，')}`,
    );
    return 1;
  }
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
