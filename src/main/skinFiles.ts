/**
 * 皮肤的文件面（FINAL-SPEC v1.1 §7.1-3 / §7.4 / §7.6）：底图落盘与皮肤导入导出。
 *
 * 纯逻辑与 I/O 分离：路径推导、后缀白名单、体积上限等判定都是导出的纯函数（可单测），
 * 真正的 `fs` / `dialog` 调用留在 `mainIpcHandlers.ts` 的 handler 里。
 *
 * 安全约束（与 `shared/skin.ts` 的 `validImage` / `settingsSchema.sanitizeSkinImagePath` 同口径）：
 *   · 底图一律**复制**进 `userData/skins/current/`，绝不把用户原路径写进设置
 *     （否则 `file://` 会指向任意磁盘位置，且文件被移动后皮肤就坏了）；
 *   · 后缀白名单 png / jpg / jpeg / webp，≤8MB；
 *   · 随包只读图片用 `asset:<file>` 引用，由主进程解析成包内绝对 `file://`。
 */
import * as path from 'node:path';

/** §7.1-3：图片后缀白名单 */
export const SKIN_IMAGE_EXTS = ['.png', '.jpg', '.jpeg', '.webp'] as const;
/** §7.4：单张底图上限 8MB */
export const SKIN_IMAGE_MAX_BYTES = 8 * 1024 * 1024;
/** §7.2：皮肤 JSON 上限 64KB */
export const SKIN_JSON_MAX_BYTES = 64 * 1024;
/** 随包只读图片目录（相对仓库 / 安装目录的 resources） */
export const SKIN_ASSET_DIR = 'assets/skins';

export type SkinImageExt = (typeof SKIN_IMAGE_EXTS)[number];

/** 后缀是否在白名单里（大小写不敏感） */
export function skinImageExt(fileName: string): SkinImageExt | undefined {
  const ext = path.extname(fileName).toLowerCase();
  return (SKIN_IMAGE_EXTS as readonly string[]).includes(ext) ? (ext as SkinImageExt) : undefined;
}

/** `userData/skins/current` —— 当前生效底图的落地目录 */
export function skinCurrentDir(userData: string): string {
  return path.join(userData, 'skins', 'current');
}

/** 历史固定文件名；换图请用 `skinBgUniqueDest`，提交设置后再回收旧文件。 */
export function skinBgDest(userData: string, ext: SkinImageExt): string {
  return path.join(skinCurrentDir(userData), `bg${ext}`);
}

/** 事务化换图：先落到唯一文件名，设置提交后再回收旧文件（A03）。 */
export function skinBgUniqueDest(userData: string, ext: SkinImageExt, token: string): string {
  const safe = token.replace(/[^a-zA-Z0-9]/g, '').slice(0, 16);
  return path.join(skinCurrentDir(userData), `bg-${safe || 'new'}${ext}`);
}

function listSkinCurrentFiles(
  dir: string,
  io: { readdir: (p: string) => string[] },
): string[] {
  try {
    return io.readdir(dir);
  } catch {
    return [];
  }
}

/** 删除 skins/current 下除 keepAbs 以外的文件；失败忽略。 */
export function cleanupSkinCurrentExcept(
  dir: string,
  keepAbs: string | undefined,
  io: { readdir: (p: string) => string[]; rm: (p: string) => void },
): void {
  const keep = keepAbs ? path.resolve(keepAbs) : undefined;
  for (const name of listSkinCurrentFiles(dir, io)) {
    const full = path.join(dir, name);
    if (keep && path.resolve(full) === keep) continue;
    try {
      io.rm(full);
    } catch {
      /* 残留不影响新引用 */
    }
  }
}

/**
 * 本地绝对路径 → 渲染层可用的 `file://` URL。
 * Windows 的 `D:\a\b.jpg` 要变成 `file:///D:/a/b.jpg`；路径里的空格与中文按 URI 编码。
 */
export function toFileUrl(absPath: string): string {
  const normalized = absPath.replace(/\\/g, '/');
  const withSlash = normalized.startsWith('/') ? normalized : `/${normalized}`;
  return `file://${withSlash.split('/').map(encodeURIComponent).join('/').replace('%3A', ':')}`;
}

/** `asset:<file>` → 随包绝对路径；文件名非法或越界返回 undefined */
export function resolveSkinAsset(resourcesDir: string, ref: string): string | undefined {
  const m = /^asset:([A-Za-z0-9._-]{1,64})$/.exec(ref);
  if (!m) return undefined;
  const name = m[1]!;
  if (!skinImageExt(name)) return undefined;
  const abs = path.join(resourcesDir, ...SKIN_ASSET_DIR.split('/'), name);
  // path.join 已经把 .. 归一掉了，这里再确认结果确实还在 assets/skins 下
  const root = path.join(resourcesDir, ...SKIN_ASSET_DIR.split('/'));
  return abs.startsWith(root + path.sep) ? abs : undefined;
}

export interface SkinImageCheck {
  ok: boolean;
  /** 失败原因的 i18n 键后缀（`skin.imageTooBig` / `skin.imageBadExt`） */
  reason?: 'tooBig' | 'badExt' | 'empty';
  ext?: SkinImageExt;
}

/** 选图后的准入判定（后缀 + 体积）；尺寸（最长边 ≤4096）交给渲染层探测，主进程不解码图片 */
export function checkSkinImage(fileName: string, byteLength: number): SkinImageCheck {
  if (!byteLength) return { ok: false, reason: 'empty' };
  const ext = skinImageExt(fileName);
  if (!ext) return { ok: false, reason: 'badExt' };
  if (byteLength > SKIN_IMAGE_MAX_BYTES) return { ok: false, reason: 'tooBig' };
  return { ok: true, ext };
}

/** 导出文件名：`<name>.hmskin.json`；名字里的路径分隔符与控制字符一律剔除 */
export function skinExportFileName(name: string): string {
  const safe =
    name
      .replace(/[\\/:*?"<>|\u0000-\u001f]/g, '')
      .trim()
      .slice(0, 48) || 'skin';
  return `${safe}.hmskin.json`;
}

/** 导入文件的后缀白名单 */
export function isSkinImportName(fileName: string): boolean {
  return /\.(?:hmskin\.json|json)$/i.test(fileName);
}

/** 用户槽目录名：`custom:<slug>` 里的 slug 部分 */
export function skinSlug(name: string): string {
  return (
    name
      .toLowerCase()
      .replace(/[^a-z0-9-]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 32) || 'custom'
  );
}
