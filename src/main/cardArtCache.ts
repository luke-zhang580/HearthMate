/**
 * 卡图磁盘缓存（userData/cards/art）+ `card-art://` 协议的数据层。
 *
 * 职责边界与 skinFiles.ts 一致：路径/校验/淘汰这些纯逻辑放这里并单测，
 * Electron 的 protocol.handle 注册留在 main.ts（只做最小接线）。
 *
 * 语义：命中磁盘直接回本地文件（离线也有图）；未命中才按 cardArtUpstreamUrls 依次回源，
 * 第一张拿到的就落盘。回源全失败不写任何占位文件——下次还要重试，不能把一次断网
 * 变成永久空图。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fetchBytesLimited, HEARTHMATE_USER_AGENT } from './fetchSafe';
import {
  cardArtCacheKey,
  cardArtFileName,
  cardArtUpstreamUrls,
  parseCardArtKey,
  type NormalizedCardArt,
} from '../shared/cardArt.js';

/** 单张卡图体积上限：实测 512px 整卡渲染约 300–600 KB，2 MB 足够且挡得住异常响应 */
export const CARD_ART_MAX_BYTES = 2 * 1024 * 1024;
/** 缓存文件数上限；超出按 mtime 最旧淘汰。1200 张约 300–500 MB 上限内的常见规模 */
export const CARD_ART_MAX_FILES = 1200;
/** 每次落盘后按 1/32 概率做一次淘汰扫描，避免每张图都 readdir */
export const CARD_ART_SWEEP_EVERY = 32;
/** 只接受 PNG/JPEG/WebP：上游全是 PNG，收窄类型免得把 HTML 错误页当图存下来 */
export const CARD_ART_CONTENT_TYPES = ['image/png', 'image/jpeg', 'image/webp'] as const;

export function cardArtDir(userData: string): string {
  return path.join(userData, 'cards', 'art');
}

/**
 * 缓存文件绝对路径。文件名只由 cardArtCacheKey 生成（白名单字符），
 * 这里仍做一次「必须落在 root 之下」的复核，杜绝任何拼接意外造成的越界读写。
 */
export function cardArtFilePath(root: string, art: NormalizedCardArt): string | undefined {
  const file = path.join(root, cardArtFileName(cardArtCacheKey(art)));
  const abs = path.resolve(file);
  const base = path.resolve(root);
  if (abs !== base && !abs.startsWith(base + path.sep)) return undefined;
  return abs;
}

/** 响应头是否可接受（类型在白名单、体积未超限） */
export function cardArtResponseAcceptable(
  contentType: string | null | undefined,
  byteLength: number,
): boolean {
  if (byteLength <= 0 || byteLength > CARD_ART_MAX_BYTES) return false;
  const type = String(contentType ?? '')
    .split(';')[0]!
    .trim()
    .toLowerCase();
  return (CARD_ART_CONTENT_TYPES as readonly string[]).includes(type);
}

/** 超出上限时该删哪些文件（按 mtime 最旧优先）；纯函数，便于单测 */
export function cardArtEvictions(
  entries: readonly { name: string; mtimeMs: number }[],
  max = CARD_ART_MAX_FILES,
): string[] {
  if (entries.length <= max) return [];
  return [...entries]
    .sort((a, b) => a.mtimeMs - b.mtimeMs)
    .slice(0, entries.length - max)
    .map((e) => e.name);
}

export interface CardArtCacheOpts {
  fetchTimeoutMs?: number;
  maxFiles?: number;
  /** 测试注入：默认走全局 fetch */
  fetchFn?: (url: string, init?: RequestInit) => Promise<Response>;
}

export interface CardArtHit {
  file: string;
  bytes: Buffer;
}

export class CardArtCache {
  private readonly root: string;
  private readonly fetchTimeoutMs: number;
  private readonly maxFiles: number;
  private readonly fetchFn: CardArtCacheOpts['fetchFn'];
  /** 同一张图并发请求共用一次回源（悬停 + 列表同时要同一张卡） */
  private inflight = new Map<string, Promise<CardArtHit | null>>();
  private writes = 0;
  /** 最近一次回源失败原因（状态页 / 排障） */
  lastError: string | undefined;

  constructor(userData: string, opts?: CardArtCacheOpts) {
    this.root = cardArtDir(userData);
    this.fetchTimeoutMs = opts?.fetchTimeoutMs ?? 10_000;
    this.maxFiles = opts?.maxFiles ?? CARD_ART_MAX_FILES;
    this.fetchFn = opts?.fetchFn;
  }

  dir(): string {
    return this.root;
  }

  /** 协议处理器入口：`card-art://<key>.png` 的路径 → 字节。非法路径返回 null。 */
  async resolvePath(pathname: string): Promise<CardArtHit | null> {
    const art = parseCardArtKey(pathname);
    if (!art) return null;
    return this.get(art);
  }

  async get(art: NormalizedCardArt): Promise<CardArtHit | null> {
    const file = cardArtFilePath(this.root, art);
    if (!file) return null;
    try {
      const bytes = await fs.promises.readFile(file);
      if (bytes.length > 0) return { file, bytes };
    } catch {
      /* 未命中：回源 */
    }
    const key = cardArtCacheKey(art);
    const pending = this.inflight.get(key);
    if (pending) return pending;
    const run = this.fetchAndStore(art, file).finally(() => {
      if (this.inflight.get(key) === run) this.inflight.delete(key);
    });
    this.inflight.set(key, run);
    return run;
  }

  private async fetchAndStore(art: NormalizedCardArt, file: string): Promise<CardArtHit | null> {
    for (const url of cardArtUpstreamUrls(art)) {
      try {
        const bytes = await fetchBytesLimited(url, {
          maxBytes: CARD_ART_MAX_BYTES,
          timeoutMs: this.fetchTimeoutMs,
          userAgent: HEARTHMATE_USER_AGENT,
          maxAttempts: 1,
          ...(this.fetchFn ? { fetchFn: this.fetchFn } : {}),
        });
        if (!looksLikeImage(bytes)) continue;
        await this.store(file, bytes);
        this.lastError = undefined;
        return { file, bytes };
      } catch (err) {
        // 逐个候选往下试（品质图缺失时回退普图是正常路径，不该当故障）
        this.lastError = err instanceof Error ? err.message : String(err);
      }
    }
    // 全部候选失败：不写占位文件，下次仍会重试，一次断网不该变成永久空图
    return null;
  }

  private async store(file: string, bytes: Buffer): Promise<void> {
    try {
      await fs.promises.mkdir(path.dirname(file), { recursive: true });
      await fs.promises.writeFile(file, bytes);
      if (++this.writes % CARD_ART_SWEEP_EVERY === 0) await this.sweep();
    } catch (err) {
      // 写盘失败不影响本次显示（字节已在内存里返回给渲染层）
      this.lastError = err instanceof Error ? err.message : String(err);
    }
  }

  /** 按文件数上限淘汰最旧的缓存文件 */
  async sweep(): Promise<number> {
    let names: string[];
    try {
      names = await fs.promises.readdir(this.root);
    } catch {
      return 0;
    }
    const entries: { name: string; mtimeMs: number }[] = [];
    for (const name of names) {
      if (!name.endsWith('.png')) continue;
      try {
        entries.push({
          name,
          mtimeMs: (await fs.promises.stat(path.join(this.root, name))).mtimeMs,
        });
      } catch {
        /* 竞态删除：忽略 */
      }
    }
    const doomed = cardArtEvictions(entries, this.maxFiles);
    for (const name of doomed) {
      try {
        await fs.promises.rm(path.join(this.root, name), { force: true });
      } catch {
        /* 删不掉下轮再试 */
      }
    }
    return doomed.length;
  }
}

/** PNG / JPEG / WebP 魔数：挡住把 HTML 错误页或空响应当图片存下来 */
export function looksLikeImage(bytes: Buffer): boolean {
  if (bytes.length < 12) return false;
  if (bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) return true;
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return true;
  return (
    bytes.subarray(0, 4).toString('ascii') === 'RIFF' &&
    bytes.subarray(8, 12).toString('ascii') === 'WEBP'
  );
}
