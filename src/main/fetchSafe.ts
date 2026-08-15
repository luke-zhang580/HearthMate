/** 读取 fetch 响应并在流式阶段执行硬上限；避免无 Content-Length 响应耗尽内存。 */
export async function readResponseBytesLimited(
  response: Response,
  maxBytes: number,
): Promise<Buffer> {
  const declared = Number(response.headers?.get?.('content-length'));
  if (Number.isFinite(declared) && declared > maxBytes) {
    throw new Error(`response too large (${declared} > ${maxBytes})`);
  }
  const body = response.body;
  if (!body) {
    const bytes = Buffer.from(await response.arrayBuffer());
    if (bytes.length > maxBytes) throw new Error(`response too large (${bytes.length} > ${maxBytes})`);
    return bytes;
  }
  const reader = body.getReader();
  const chunks: Buffer[] = [];
  let total = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value?.byteLength) continue;
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel('response too large');
        throw new Error(`response too large (${total} > ${maxBytes})`);
      }
      chunks.push(Buffer.from(value));
    }
  } finally {
    reader.releaseLock();
  }
  return Buffer.concat(chunks, total);
}

export async function readJsonResponseLimited(
  response: Response,
  maxBytes: number,
): Promise<unknown> {
  return JSON.parse((await readResponseBytesLimited(response, maxBytes)).toString('utf8')) as unknown;
}
