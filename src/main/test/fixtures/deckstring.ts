/**
 * 合成卡组码的夹具：varint（LE 7-bit）与 makeCode。
 * 此前 varint 在 6 个文件逐字相同；makeCode 有三种写法，此处为 deckExtras 的超集版本：
 *  - 不传 sideboard1 时输出与 counters / drawPool / outFinder 的版本逐字节相同；
 *  - controlFlow / mulligan 的 `makeCode(x1)` 等价于 `makeCode({ heroes: [930], x1 })`。
 * deckstring.test.ts 自带的 varint 是另一种实现（用于构造畸形输入），不在此列。
 */
export function varint(n: number): number[] {
  const out: number[] = [];
  do {
    let b = n & 0x7f;
    n >>>= 7;
    if (n) b |= 0x80;
    out.push(b);
  } while (n);
  return out;
}

export function makeCode(opts: {
  heroes: number[];
  x1?: number[];
  sideboard1?: [number, number][];
}): string {
  const bytes: number[] = [
    0,
    ...varint(1), // version
    ...varint(2), // format
    ...varint(opts.heroes.length),
    ...opts.heroes.flatMap(varint),
    ...varint((opts.x1 ?? []).length),
    ...(opts.x1 ?? []).flatMap(varint),
    ...varint(0), // x2
    ...varint(0), // xN
  ];
  if (opts.sideboard1) {
    bytes.push(...varint(1), ...varint(opts.sideboard1.length));
    for (const [card, owner] of opts.sideboard1) bytes.push(...varint(card), ...varint(owner));
    bytes.push(...varint(0), ...varint(0));
  }
  return Buffer.from(bytes).toString('base64');
}
