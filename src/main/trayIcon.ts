/**
 * 托盘图标（真图标，不是那块纯色方块）。
 *
 * 为什么是程序化绘制而不是从 `src/renderer/icons.svg` 直接取：
 * nativeImage 只认 PNG/JPEG，主进程里没有 SVG 光栅化器，而仓库不允许为一个托盘图标
 * 引第三方依赖。这里自带一个极小的 PNG 编码器（zlib + CRC32，Node 自带），把应用标记
 * 按 4× 超采样画出来——16/32 px 下边缘干净，且随包零资源文件。
 *
 * 图形与 icons.svg 的 `i-deck` 同一语义：一张带顶部色带的卡牌轮廓。
 */
import { deflateSync } from 'node:zlib';

export interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

/** 深色底板（与 skinBgColor 默认值同色系），保证浅色任务栏上也看得见 */
export const TRAY_BG: Rgba = { r: 21, g: 21, b: 23, a: 255 };
/** 卡面 */
export const TRAY_CARD: Rgba = { r: 232, g: 232, b: 236, a: 255 };
/** 顶部色带（琥珀，取自应用强调色） */
export const TRAY_BAND: Rgba = { r: 214, g: 158, b: 46, a: 255 };

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

export function crc32(buf: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, data: Uint8Array): Buffer {
  const out = Buffer.alloc(data.length + 12);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, 'ascii');
  Buffer.from(data).copy(out, 8);
  const crcSrc = out.subarray(4, 8 + data.length);
  out.writeUInt32BE(crc32(crcSrc), 8 + data.length);
  return out;
}

/** RGBA 位图 → PNG（8 位真彩 + alpha，逐行 filter 0） */
export function encodePng(width: number, height: number, rgba: Uint8Array): Buffer {
  if (rgba.length !== width * height * 4) throw new Error('rgba length mismatch');
  const raw = Buffer.alloc(height * (width * 4 + 1));
  for (let y = 0; y < height; y++) {
    const dst = y * (width * 4 + 1);
    raw[dst] = 0; // filter: None
    Buffer.from(rgba.buffer, rgba.byteOffset + y * width * 4, width * 4).copy(raw, dst + 1);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // color type: RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', new Uint8Array(0)),
  ]);
}

/** 超采样画布：先在 scale 倍分辨率上画硬边，再降采样出抗锯齿 */
class Canvas {
  readonly pixels: Uint8Array;

  constructor(
    readonly width: number,
    readonly height: number,
  ) {
    this.pixels = new Uint8Array(width * height * 4);
  }

  /** 圆角矩形（坐标为像素，半径 0 即直角）；越界部分自动裁掉 */
  fillRoundRect(x: number, y: number, w: number, h: number, r: number, color: Rgba): void {
    const radius = Math.max(0, Math.min(r, Math.min(w, h) / 2));
    for (let py = Math.max(0, Math.floor(y)); py < Math.min(this.height, Math.ceil(y + h)); py++) {
      for (let px = Math.max(0, Math.floor(x)); px < Math.min(this.width, Math.ceil(x + w)); px++) {
        const cx = px + 0.5;
        const cy = py + 0.5;
        if (cx < x || cx > x + w || cy < y || cy > y + h) continue;
        if (radius > 0 && !insideRoundRect(cx, cy, x, y, w, h, radius)) continue;
        const i = (py * this.width + px) * 4;
        this.pixels[i] = color.r;
        this.pixels[i + 1] = color.g;
        this.pixels[i + 2] = color.b;
        this.pixels[i + 3] = color.a;
      }
    }
  }
}

function insideRoundRect(
  cx: number,
  cy: number,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): boolean {
  const nx = Math.min(Math.max(cx, x + r), x + w - r);
  const ny = Math.min(Math.max(cy, y + r), y + h - r);
  const dx = cx - nx;
  const dy = cy - ny;
  return dx * dx + dy * dy <= r * r;
}

/** scale 倍画布 → 目标尺寸（盒式降采样，等价 scale² 次超采样） */
function downsample(src: Canvas, size: number, scale: number): Uint8Array {
  const out = new Uint8Array(size * size * 4);
  const n = scale * scale;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let sy = 0; sy < scale; sy++) {
        for (let sx = 0; sx < scale; sx++) {
          const i = ((y * scale + sy) * src.width + (x * scale + sx)) * 4;
          const alpha = src.pixels[i + 3];
          // 预乘后再平均，否则透明像素的黑色会把边缘拖脏
          r += src.pixels[i] * alpha;
          g += src.pixels[i + 1] * alpha;
          b += src.pixels[i + 2] * alpha;
          a += alpha;
        }
      }
      const o = (y * size + x) * 4;
      out[o] = a ? Math.round(r / a) : 0;
      out[o + 1] = a ? Math.round(g / a) : 0;
      out[o + 2] = a ? Math.round(b / a) : 0;
      out[o + 3] = Math.round(a / n);
    }
  }
  return out;
}

export const TRAY_SUPERSAMPLE = 4;

/** 画一张 size×size 的托盘图标位图（RGBA） */
export function drawTrayIconBitmap(size: number, scale = TRAY_SUPERSAMPLE): Uint8Array {
  const s = size * scale;
  const c = new Canvas(s, s);
  const u = s / 16; // 以 16 格为设计栅格
  // 底板：圆角方块，四周留 0.5 格透明边，避免贴着任务栏边缘
  c.fillRoundRect(0.5 * u, 0.5 * u, 15 * u, 15 * u, 3.5 * u, TRAY_BG);
  // 卡面
  c.fillRoundRect(4 * u, 3 * u, 8 * u, 10 * u, 1.5 * u, TRAY_CARD);
  // 顶部色带（卡牌费用条）
  c.fillRoundRect(4 * u, 3 * u, 8 * u, 3 * u, 1.5 * u, TRAY_BAND);
  c.fillRoundRect(4 * u, 4.5 * u, 8 * u, 1.5 * u, 0, TRAY_BAND);
  // 卡面上的两条文本线，16px 下也还看得出是"牌"
  c.fillRoundRect(5.5 * u, 7.5 * u, 5 * u, 1 * u, 0.5 * u, TRAY_BG);
  c.fillRoundRect(5.5 * u, 9.5 * u, 3.5 * u, 1 * u, 0.5 * u, TRAY_BG);
  return downsample(c, size, scale);
}

/** 托盘图标的 PNG dataURL；nativeImage.createFromDataURL 直接吃 */
export function trayIconDataUrl(size = 32): string {
  return `data:image/png;base64,${encodePng(size, size, drawTrayIconBitmap(size)).toString('base64')}`;
}
