/**
 * 假侧车（协议 v2）：按剧本往 stdout 吐 JSON 行，供 memoryReader 做端到端集成测试。
 *
 * 真侧车只能在 Windows 上跑（读进程内存 + user32），本机永远跑不了；但协议本身是
 * 「一行一个 JSON 对象」的纯文本约定，完全可以用一个 Node 脚本复刻。这样 §3 的
 * 握手 → 完整帧 → 窗口增量帧 → 心跳帧 这条真实时序就能被 MemoryReaderService 的
 * spawn / 行缓冲 / 合并逻辑整条走一遍，而不是只测 parse* 纯函数。
 *
 * 用法：`node fakeSidecar.js <剧本名>`；剧本见 SCRIPTS。stdin 收到 exit / EOF 即退出。
 */

type Line = Record<string, unknown>;

const HELLO_V2: Line = {
  hello: true,
  sidecarVersion: '2.0.0-fake',
  offsetsSchema: 'unity2019-22/v2',
  capabilities: ['scene', 'rank', 'arenaDraft', 'hsWindow'],
  impl: 'fake',
};

/** 协议 §3 的窗口块；client 与 monitor 用 2560×1440 无边框窗口那一档 */
function hsWindow(patch: Line = {}): Line {
  return {
    present: true,
    pid: 4242,
    hwnd: '0x000A0B2C',
    frame: { x: 0, y: 0, w: 2560, h: 1440 },
    client: { x: 0, y: 0, w: 2560, h: 1440 },
    monitor: {
      x: 0,
      y: 0,
      w: 2560,
      h: 1440,
      workX: 0,
      workY: 0,
      workW: 2560,
      workH: 1392,
    },
    dpi: 144,
    foreground: true,
    minimized: false,
    mode: 'borderless',
    ts: 1758268800123,
    ...patch,
  };
}

const FULL_FRAME: Line = {
  ok: true,
  attached: true,
  pid: 4242,
  scene: 10,
  rank: { standard: { league: 2, stars: 3 } },
  bgRating: 8123,
};

export const SCRIPTS: Record<string, Line[]> = {
  /** 握手 → 完整帧（带窗口）→ 只带窗口的增量帧（切后台）→ 不带窗口的心跳帧 */
  follow: [
    HELLO_V2,
    { ...FULL_FRAME, hsWindow: hsWindow() },
    { ok: true, attached: true, hsWindow: hsWindow({ foreground: false }) },
    { ...FULL_FRAME },
  ],
  /** 窗口消失：present=false 的增量帧（回落按显示器） */
  gone: [
    HELLO_V2,
    { ...FULL_FRAME, hsWindow: hsWindow() },
    { ok: true, attached: true, hsWindow: { present: false } },
  ],
  /** 非法窗口：dpi 越界 + 尺寸越界，两帧都必须整字段丢弃且不污染其余字段 */
  bad: [
    HELLO_V2,
    { ...FULL_FRAME, hsWindow: hsWindow({ dpi: 4000 }) },
    { ...FULL_FRAME, hsWindow: hsWindow({ client: { x: 0, y: 0, w: 99999, h: 1440 } }) },
  ],
  /** 独占全屏 */
  fullscreen: [HELLO_V2, { ...FULL_FRAME, hsWindow: hsWindow({ mode: 'fullscreen' }) }],
  /** 最小化 */
  minimized: [HELLO_V2, { ...FULL_FRAME, hsWindow: hsWindow({ minimized: true }) }],
};

function main(): void {
  const name = process.argv[2] ?? 'follow';
  const lines = SCRIPTS[name];
  if (!lines) {
    process.stderr.write(`fakeSidecar: unknown script ${name}\n`);
    process.exit(2);
  }
  for (const line of lines) process.stdout.write(`${JSON.stringify(line)}\n`);
  // 保持存活直到被 kill / 收到 exit，复刻真侧车的常驻行为
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', (chunk: string) => {
    if (chunk.includes('exit')) process.exit(0);
  });
  process.stdin.on('end', () => process.exit(0));
  process.stdin.resume();
}

if (require.main === module) main();
