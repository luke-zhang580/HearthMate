/**
 * 金标文件的 canonical JSON 序列化（docs/rust/00-架构与阶段.md §2.3）。
 *
 * 跨语言逐字节对拍要求同一份数据在 TS 与 Rust 两侧序列化出完全相同的字节，
 * 而 `JSON.stringify` 做不到：它按**插入序**输出对象键、把 `-0` 写成 `-0`、
 * 缩进随调用方而变。本模块固定三件事：
 *   1. 对象键按 UTF-16 码元序（即 JS 字符串默认比较序）升序输出，与插入序无关；
 *   2. `-0` 归一为 `0`（Rust 的 f64 序列化同样不区分零的符号）；
 *   3. 无任何多余空白（无缩进、无键值空格）。
 *
 * 其余取值口径与 `JSON.stringify` 一致：`toJSON()` 优先、非有限数写 `null`、
 * 数组里的 `undefined`/函数/Symbol 写 `null`、对象里这些键直接省略
 * （§2.2「缺省 = 不存在」）。根值不可序列化时抛错——金标文件必须是合法 JSON。
 */

/** 环状引用与不可序列化类型的统一错误类型 */
export class CanonicalJsonError extends TypeError {}

function isPlainSerializableObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null;
}

/** 不产出任何内容的值（对象里省略该键、数组里写 null、根值抛错） */
function isOmitted(v: unknown): boolean {
  return v === undefined || typeof v === 'function' || typeof v === 'symbol';
}

function writeString(s: string, out: string[]): void {
  // JSON.stringify 的字符串转义已是 well-formed（ES2019 起孤立代理也会转义），逐字节确定。
  out.push(JSON.stringify(s));
}

function writeNumber(n: number, out: string[]): void {
  if (!Number.isFinite(n)) {
    out.push('null');
    return;
  }
  // Object.is(-0, 0) 为 false：这是唯一需要特判的数值
  out.push(Object.is(n, -0) ? '0' : String(n));
}

function unwrap(value: unknown, key: string): unknown {
  if (isPlainSerializableObject(value)) {
    const toJson = (value as { toJSON?: unknown }).toJSON;
    if (typeof toJson === 'function') {
      return (toJson as (k: string) => unknown).call(value, key);
    }
  }
  return value;
}

function write(raw: unknown, key: string, out: string[], seen: Set<object>): void {
  const value = unwrap(raw, key);
  if (value === null) {
    out.push('null');
    return;
  }
  switch (typeof value) {
    case 'boolean':
      out.push(value ? 'true' : 'false');
      return;
    case 'number':
      writeNumber(value, out);
      return;
    case 'string':
      writeString(value, out);
      return;
    case 'bigint':
      throw new CanonicalJsonError('canonicalJson 不支持 BigInt');
    case 'undefined':
    case 'function':
    case 'symbol':
      out.push('null');
      return;
    case 'object':
      // 数组 / 普通对象：落到下面的递归分支
      break;
  }
  const obj = value as object;
  if (seen.has(obj)) throw new CanonicalJsonError('canonicalJson 遇到环状引用');
  // Map / Set 经 JSON.stringify 会静默变成 `{}`：金标里出现即是导出器的 bug，必须红出来。
  if (obj instanceof Map || obj instanceof Set) {
    throw new CanonicalJsonError('canonicalJson 不接受 Map / Set，请先转成数组或对象');
  }
  seen.add(obj);
  try {
    if (Array.isArray(obj)) {
      out.push('[');
      for (let i = 0; i < obj.length; i++) {
        if (i) out.push(',');
        write(obj[i], String(i), out, seen);
      }
      out.push(']');
      return;
    }
    const record = obj as Record<string, unknown>;
    // 只取自有可枚举键（与 JSON.stringify 同口径），按码元序排序
    const keys = Object.keys(record).sort();
    out.push('{');
    let first = true;
    for (const k of keys) {
      const v = unwrap(record[k], k);
      if (isOmitted(v)) continue;
      if (!first) out.push(',');
      first = false;
      writeString(k, out);
      out.push(':');
      write(v, k, out, seen);
    }
    out.push('}');
  } finally {
    seen.delete(obj);
  }
}

/** canonical JSON 文本（无末尾换行；落盘请用 canonicalJsonFile） */
export function canonicalJson(value: unknown): string {
  const unwrapped = unwrap(value, '');
  if (isOmitted(unwrapped)) {
    throw new CanonicalJsonError('canonicalJson 的根值必须可序列化（不得是 undefined / 函数）');
  }
  const out: string[] = [];
  write(unwrapped, '', out, new Set());
  return out.join('');
}

/** 落盘用：canonical JSON + 末尾换行（POSIX 文本文件口径，diff 不出现 "\\ No newline"） */
export function canonicalJsonFile(value: unknown): string {
  return `${canonicalJson(value)}\n`;
}

/** 落盘用 JSONL：每行一条 canonical JSON，末行也带换行；空序列产出空串 */
export function canonicalJsonLines(rows: Iterable<unknown>): string {
  let text = '';
  for (const row of rows) text += `${canonicalJson(row)}\n`;
  return text;
}
