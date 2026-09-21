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
import * as fs from 'node:fs';
import * as path from 'node:path';
import { randomBytes } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import type {
  UserSkinPreset,
  UserSkinPresetList,
  UserSkinPresetSelection,
} from '../shared/skin.js';
import { writeFileAtomic } from './fsSafe';

/** §7.1-3：图片后缀白名单 */
export const SKIN_IMAGE_EXTS = ['.png', '.jpg', '.jpeg', '.webp'] as const;
/** §7.4：单张底图上限 8MB */
const SKIN_IMAGE_MAX_BYTES = 8 * 1024 * 1024;
/** §7.2：皮肤 JSON 上限 64KB */
export const SKIN_JSON_MAX_BYTES = 64 * 1024;
/** 随包只读图片目录（相对仓库 / 安装目录的 resources） */
const SKIN_ASSET_DIR = 'assets/skins';

type SkinImageExt = (typeof SKIN_IMAGE_EXTS)[number];

/** 后缀是否在白名单里（大小写不敏感） */
function skinImageExt(fileName: string): SkinImageExt | undefined {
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

function listSkinCurrentFiles(dir: string, io: { readdir: (p: string) => string[] }): string[] {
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

interface SkinImageCheck {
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

/* ═══════════════════════ 命名用户预设存储 ═══════════════════════ */

export const USER_SKIN_INDEX_VERSION = 1;
const USER_SKIN_JSON = 'skin.json';
const USER_SKIN_ID = /^[a-z0-9][a-z0-9-]{0,47}$/;

export interface LegacySkinState {
  preset: string;
  json: string;
  image: string;
}

export interface SaveUserSkinPresetInput {
  id?: string;
  name: string;
  json: string;
  image?: string;
}

/**
 * 测试可替换的最小 IO 面。生产默认值仍全部走原子写；注入面用于精确验证索引写失败时
 * JSON/底图会回滚，而不是依赖平台权限位制造偶发失败。
 */
export interface SkinPresetIo {
  exists(p: string): boolean;
  read(p: string): Buffer;
  writeAtomic(p: string, data: string | Buffer): void;
  mkdir(p: string): void;
  copy(src: string, dest: string): void;
  rename(src: string, dest: string): void;
  rm(p: string, recursive?: boolean): void;
  readdir(p: string): string[];
}

export const skinPresetFsIo: SkinPresetIo = {
  exists: (p) => fs.existsSync(p),
  read: (p) => fs.readFileSync(p),
  writeAtomic: (p, data) => writeFileAtomic(p, data, { fsync: false }),
  mkdir: (p) => fs.mkdirSync(p, { recursive: true }),
  copy: (src, dest) => fs.copyFileSync(src, dest),
  rename: (src, dest) => fs.renameSync(src, dest),
  rm: (p, recursive = false) => fs.rmSync(p, { force: true, recursive }),
  readdir: (p) => fs.readdirSync(p),
};

export function skinRootDir(userData: string): string {
  return path.join(userData, 'skins');
}

export function skinIndexPath(userData: string): string {
  return path.join(skinRootDir(userData), 'index.json');
}

export function skinSlotDir(userData: string, id: string): string {
  if (!USER_SKIN_ID.test(id)) throw new Error('invalid skin preset id');
  return path.join(skinRootDir(userData), id);
}

export function skinSlotJsonPath(userData: string, id: string): string {
  return path.join(skinSlotDir(userData, id), USER_SKIN_JSON);
}

function cleanPresetName(raw: string): string {
  const name = raw
    .replace(/[\u0000-\u001f]/g, '')
    .trim()
    .slice(0, 64);
  if (!name) throw new Error('invalid skin preset name');
  return name;
}

function cleanPresetJson(raw: string): string {
  if (Buffer.byteLength(raw, 'utf8') > SKIN_JSON_MAX_BYTES) throw new Error('skin json too big');
  const parsed = JSON.parse(raw) as unknown;
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))
    throw new Error('invalid skin json');
  return JSON.stringify(parsed, null, 2);
}

function safeLegacyId(preset: string): string {
  const raw = preset.startsWith('custom:') ? preset.slice('custom:'.length) : 'migrated';
  const slug = skinSlug(raw).slice(0, 48);
  return USER_SKIN_ID.test(slug) ? slug : 'migrated';
}

function unusedPresetId(
  userData: string,
  preferred: string,
  io: SkinPresetIo,
  salt: string,
): string {
  if (!io.exists(skinSlotDir(userData, preferred))) return preferred;
  for (let i = 0; i < 1000; i++) {
    const suffix = `-${salt}${i ? `-${i}` : ''}`;
    const base = preferred.slice(0, Math.max(1, 48 - suffix.length)).replace(/-+$/, '');
    const candidate = `${base}${suffix}`;
    if (USER_SKIN_ID.test(candidate) && !io.exists(skinSlotDir(userData, candidate)))
      return candidate;
  }
  throw new Error('could not allocate skin preset id');
}

function parseIndex(raw: Buffer): UserSkinPresetList {
  const parsed = JSON.parse(raw.toString('utf8')) as Partial<UserSkinPresetList>;
  if (parsed.schemaVersion !== USER_SKIN_INDEX_VERSION || !Array.isArray(parsed.presets))
    throw new Error('invalid skin index');
  const ids = new Set<string>();
  const presets: UserSkinPreset[] = [];
  for (const item of parsed.presets) {
    if (
      !item ||
      !USER_SKIN_ID.test(item.id) ||
      ids.has(item.id) ||
      typeof item.name !== 'string' ||
      !item.name.trim() ||
      !Number.isFinite(item.createdAt) ||
      !Number.isFinite(item.updatedAt)
    )
      throw new Error('invalid skin index entry');
    ids.add(item.id);
    presets.push({ ...item, name: cleanPresetName(item.name) });
  }
  return { schemaVersion: USER_SKIN_INDEX_VERSION, presets };
}

function writeIndex(userData: string, index: UserSkinPresetList, io: SkinPresetIo): void {
  io.mkdir(skinRootDir(userData));
  io.writeAtomic(skinIndexPath(userData), JSON.stringify(index, null, 2));
}

function filePathFromSkinUrl(url: string): string | undefined {
  if (!url.startsWith('file://')) return undefined;
  try {
    return fileURLToPath(url);
  } catch {
    return undefined;
  }
}

function imageExtFromPath(file: string): SkinImageExt | undefined {
  return skinImageExt(file);
}

function setJsonImage(json: string, image: string): string {
  const parsed = JSON.parse(json) as Record<string, unknown>;
  for (const section of ['surface', 'overlay']) {
    const group = parsed[section];
    if (!group || typeof group !== 'object' || Array.isArray(group)) continue;
    const imageNode = (group as Record<string, unknown>).image;
    if (!imageNode || typeof imageNode !== 'object' || Array.isArray(imageNode)) continue;
    (imageNode as Record<string, unknown>).src = image;
  }
  return JSON.stringify(parsed, null, 2);
}

function firstSlotImage(slot: string, io: SkinPresetIo): string | undefined {
  if (!io.exists(slot)) return undefined;
  return io
    .readdir(slot)
    .find((name) => name !== USER_SKIN_JSON && imageExtFromPath(name) !== undefined);
}

function selectionFrom(
  userData: string,
  preset: UserSkinPreset,
  io: SkinPresetIo,
): UserSkinPresetSelection {
  const slot = skinSlotDir(userData, preset.id);
  const json = io.read(path.join(slot, USER_SKIN_JSON)).toString('utf8');
  cleanPresetJson(json);
  const imageName = firstSlotImage(slot, io);
  return {
    preset,
    json,
    image: imageName ? toFileUrl(path.join(slot, imageName)) : '',
  };
}

/**
 * 首次读取时迁移旧 `custom:<slug>` / `skins/current`。迁移只复制，不删除或改名旧目录；
 * 索引最后原子提交，任一步失败都会清理新槽并保留全部旧数据供旧版本继续使用。
 */
export function ensureUserSkinIndex(
  userData: string,
  legacy?: LegacySkinState,
  io: SkinPresetIo = skinPresetFsIo,
  now = Date.now(),
): UserSkinPresetList {
  const indexPath = skinIndexPath(userData);
  if (io.exists(indexPath)) return parseIndex(io.read(indexPath));

  const index: UserSkinPresetList = { schemaVersion: USER_SKIN_INDEX_VERSION, presets: [] };
  const legacyImage = legacy ? filePathFromSkinUrl(legacy.image) : undefined;
  const shouldMigrate =
    !!legacy &&
    (legacy.preset.startsWith('custom:') ||
      (!!legacyImage &&
        path.resolve(legacyImage).startsWith(path.resolve(skinCurrentDir(userData)))));
  let createdSlot = '';
  try {
    if (shouldMigrate && legacy) {
      // 索引缺失不代表目标槽一定不存在：上次迁移可能在提交 index 前崩溃。
      // 绝不能覆盖、更不能在回滚时删除那个无索引旧槽；冲突时另开迁移槽。
      const id = unusedPresetId(userData, safeLegacyId(legacy.preset), io, now.toString(36));
      const parsedJson = cleanPresetJson(legacy.json || '{}');
      const parsed = JSON.parse(parsedJson) as { name?: unknown };
      const name =
        typeof parsed.name === 'string' && parsed.name.trim()
          ? cleanPresetName(parsed.name)
          : cleanPresetName(id);
      const slot = skinSlotDir(userData, id);
      createdSlot = slot;
      io.mkdir(slot);
      let image = '';
      if (legacyImage && io.exists(legacyImage)) {
        const ext = imageExtFromPath(legacyImage);
        if (ext) {
          const dest = path.join(slot, `background${ext}`);
          io.copy(legacyImage, dest);
          image = toFileUrl(dest);
        }
      }
      io.writeAtomic(path.join(slot, USER_SKIN_JSON), setJsonImage(parsedJson, image));
      index.presets.push({ id, name, createdAt: now, updatedAt: now });
    }
    writeIndex(userData, index, io);
    return index;
  } catch (error) {
    if (createdSlot) io.rm(createdSlot, true);
    throw error;
  }
}

export function listUserSkinPresets(
  userData: string,
  legacy?: LegacySkinState,
  io: SkinPresetIo = skinPresetFsIo,
): UserSkinPresetList {
  return ensureUserSkinIndex(userData, legacy, io);
}

export function readUserSkinPreset(
  userData: string,
  id: string,
  io: SkinPresetIo = skinPresetFsIo,
): UserSkinPresetSelection {
  const index = ensureUserSkinIndex(userData, undefined, io);
  const preset = index.presets.find((item) => item.id === id);
  if (!preset) throw new Error('skin preset not found');
  return selectionFrom(userData, preset, io);
}

/** 新增或覆盖一个槽；索引提交失败时恢复旧 JSON/底图，新槽则整体删除。 */
export function saveUserSkinPreset(
  userData: string,
  input: SaveUserSkinPresetInput,
  io: SkinPresetIo = skinPresetFsIo,
  now = Date.now(),
): UserSkinPresetSelection {
  const index = ensureUserSkinIndex(userData, undefined, io);
  const old = input.id ? index.presets.find((item) => item.id === input.id) : undefined;
  if (input.id && !old) throw new Error('skin preset not found');
  const id = old?.id ?? `user-${randomBytes(8).toString('hex')}`;
  const name = cleanPresetName(input.name);
  let json = cleanPresetJson(input.json);
  const slot = skinSlotDir(userData, id);
  const isNew = !old;
  const oldJsonPath = path.join(slot, USER_SKIN_JSON);
  const oldJson = !isNew && io.exists(oldJsonPath) ? io.read(oldJsonPath) : undefined;
  const oldImageName = !isNew ? firstSlotImage(slot, io) : undefined;
  const sourceImage = input.image ? filePathFromSkinUrl(input.image) : undefined;
  let newImageName = oldImageName;
  let copiedImage = '';
  try {
    io.mkdir(slot);
    if (sourceImage && io.exists(sourceImage)) {
      const ext = imageExtFromPath(sourceImage);
      if (!ext) throw new Error('invalid skin image');
      const sourceResolved = path.resolve(sourceImage);
      const currentDest = oldImageName ? path.resolve(path.join(slot, oldImageName)) : '';
      if (sourceResolved !== currentDest) {
        newImageName = `background-${randomBytes(4).toString('hex')}${ext}`;
        copiedImage = path.join(slot, newImageName);
        io.copy(sourceImage, copiedImage);
      }
    } else if (!input.image) {
      newImageName = undefined;
    }
    const image = newImageName ? toFileUrl(path.join(slot, newImageName)) : '';
    json = setJsonImage(json, image);
    io.writeAtomic(oldJsonPath, json);
    const nextPreset: UserSkinPreset = {
      id,
      name,
      createdAt: old?.createdAt ?? now,
      updatedAt: now,
    };
    const next: UserSkinPresetList = {
      schemaVersion: USER_SKIN_INDEX_VERSION,
      presets: old
        ? index.presets.map((item) => (item.id === id ? nextPreset : item))
        : [...index.presets, nextPreset],
    };
    writeIndex(userData, next, io);
    for (const file of io.readdir(slot)) {
      if (file !== USER_SKIN_JSON && file !== newImageName) io.rm(path.join(slot, file));
    }
    return { preset: nextPreset, json, image };
  } catch (error) {
    if (isNew) io.rm(slot, true);
    else {
      if (oldJson) io.writeAtomic(oldJsonPath, oldJson);
      if (copiedImage) io.rm(copiedImage);
    }
    throw error;
  }
}

export function renameUserSkinPreset(
  userData: string,
  id: string,
  name: string,
  io: SkinPresetIo = skinPresetFsIo,
  now = Date.now(),
): UserSkinPreset {
  const index = ensureUserSkinIndex(userData, undefined, io);
  const current = index.presets.find((item) => item.id === id);
  if (!current) throw new Error('skin preset not found');
  const renamed = { ...current, name: cleanPresetName(name), updatedAt: now };
  writeIndex(
    userData,
    {
      schemaVersion: USER_SKIN_INDEX_VERSION,
      presets: index.presets.map((item) => (item.id === id ? renamed : item)),
    },
    io,
  );
  return renamed;
}

/**
 * 删除先把槽改名成墓碑，再提交索引；索引失败即改回。成功后清墓碑失败只会留下无引用数据，
 * 不会出现索引仍指向已删除槽的破坏性半状态。
 */
export function deleteUserSkinPreset(
  userData: string,
  id: string,
  io: SkinPresetIo = skinPresetFsIo,
): void {
  const index = ensureUserSkinIndex(userData, undefined, io);
  if (!index.presets.some((item) => item.id === id)) throw new Error('skin preset not found');
  const slot = skinSlotDir(userData, id);
  const tomb = path.join(skinRootDir(userData), `.delete-${id}-${randomBytes(4).toString('hex')}`);
  let moved = false;
  try {
    if (io.exists(slot)) {
      io.rename(slot, tomb);
      moved = true;
    }
    writeIndex(
      userData,
      {
        schemaVersion: USER_SKIN_INDEX_VERSION,
        presets: index.presets.filter((item) => item.id !== id),
      },
      io,
    );
  } catch (error) {
    if (moved) io.rename(tomb, slot);
    throw error;
  }
  if (moved) io.rm(tomb, true);
}
