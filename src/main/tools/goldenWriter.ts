/**
 * P0-B：金标产物的缓冲写入器。
 *
 * 先全量写进内存再一次性落盘，为的是**体积策略只能事后定**：规格要求
 * 「`fixtures/golden` 总大小 > 20 MB 才把 events.jsonl / input.log 用 gzip 存」，
 * 而总大小要等所有域都产出完才知道。缓冲还顺带保证落盘是原子的一批
 * （中途抛错不会留下半棵树）与可重复（先清空目标目录再写）。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';

/** 规格 §6：总大小超过此值就压缩大块文本产物 */
export const GZIP_TOTAL_THRESHOLD_BYTES = 20 * 1024 * 1024;
/** 压缩档位：只有大于此值的可压缩文件才真的压（小文件压完反而更大） */
const GZIP_MIN_FILE_BYTES = 4096;

interface Entry {
  data: Buffer;
  compressible: boolean;
}

export class GoldenWriter {
  private readonly entries = new Map<string, Entry>();

  constructor(private readonly root: string) {}

  /** 普通文本产物（meta.json / vm.json / 各域 JSON）：永不压缩 */
  writeText(relPath: string, text: string): void {
    this.put(relPath, Buffer.from(text, 'utf8'), false);
  }

  /** 大块文本产物（events.jsonl / input.log）：总量超阈值时改存 `<name>.gz` */
  writeCompressible(relPath: string, text: string): void {
    this.put(relPath, Buffer.from(text, 'utf8'), true);
  }

  private put(relPath: string, data: Buffer, compressible: boolean): void {
    if (this.entries.has(relPath)) throw new Error(`金标路径重复写入：${relPath}`);
    this.entries.set(relPath, { data, compressible });
  }

  /** 未压缩总字节数（用于阈值判定与报告） */
  rawBytes(): number {
    let total = 0;
    for (const e of this.entries.values()) total += e.data.length;
    return total;
  }

  /**
   * 落盘。返回是否启用了 gzip 与最终总字节数。
   * 目标目录先整棵删除，保证「再生一次」得到的树与上次逐字节一致，不留僵尸文件。
   */
  commit(): { gzipped: boolean; files: number; bytes: number } {
    const gzipped = this.rawBytes() > GZIP_TOTAL_THRESHOLD_BYTES;
    fs.rmSync(this.root, { recursive: true, force: true });
    let bytes = 0;
    let files = 0;
    for (const relPath of [...this.entries.keys()].sort()) {
      const entry = this.entries.get(relPath)!;
      const compress = gzipped && entry.compressible && entry.data.length >= GZIP_MIN_FILE_BYTES;
      const outRel = compress ? `${relPath}.gz` : relPath;
      const outFile = path.join(this.root, outRel);
      fs.mkdirSync(path.dirname(outFile), { recursive: true });
      // gzip 头里的 MTIME 字段 Node 恒写 0，同输入同档位的输出逐字节确定
      const data = compress ? zlib.gzipSync(entry.data, { level: 9 }) : entry.data;
      fs.writeFileSync(outFile, data);
      bytes += data.length;
      files++;
    }
    return { gzipped, files, bytes };
  }

  /** 按前缀统计（报告用）：`power/` → 该域的文件数与字节数 */
  statsByPrefix(prefixes: readonly string[]): Record<string, { files: number; bytes: number }> {
    const out: Record<string, { files: number; bytes: number }> = {};
    for (const p of prefixes) out[p] = { files: 0, bytes: 0 };
    for (const [relPath, entry] of this.entries) {
      const hit = prefixes.find((p) => relPath.startsWith(p));
      if (!hit) continue;
      out[hit]!.files++;
      out[hit]!.bytes += entry.data.length;
    }
    return out;
  }
}
