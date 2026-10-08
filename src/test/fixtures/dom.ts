/**
 * 渲染层 DOM 用例的运行环境（docs/12 §5.2 Q3）。
 *
 * 渲染层源码（src/renderer/src/**）由 tsconfig.renderer.test.json 编译成可执行 ESM 落到
 * `.test-dist/renderer/js/`，与生产 `dist/renderer/js` 同构：`.js` 说明符原样保留，
 * `../../shared/x.js` 指向 `.test-dist/shared/x.js`。用例用 importRenderer() 动态 import 这棵
 * 产物树，在 happy-dom 提供的文档里调用真函数、断言真 DOM 结果，取代对源码文本做正则匹配的旧写法。
 *
 * 全局注册口径：渲染层代码引用的是裸全局（document / HTMLElement / IntersectionObserver /
 * CSS.escape / navigator.clipboard / localStorage / requestAnimationFrame …），Node 里只能由
 * globalThis 提供。withDom() 因此把 happy-dom 窗口实例的自有属性整体搬到 globalThis 上
 * ——不是白名单：渲染层用到的 DOM 构造器有几十个（各类 HTMLxxxElement 的 instanceof 判定），
 * 白名单会在下一次新增用法时静默漏装。不搬的只有 Node 宿主自己的名字（KEPT_NODE_GLOBALS）
 * 与值本来就相同的内建对象。退出时按进入前的属性描述符逐个还原，并关掉窗口（定时器 / 观察器随之作废）。
 *
 * 窗口类必须是 GlobalWindow 而不是 Window：Window 自带一份独立 realm 的内建对象
 * （`new Window().Object !== Object`），整体搬运会把 globalThis.Object / Function 换成异 realm 的同名
 * 构造器——Node 26 会当场在 node::GetPerContextExports 断言失败硬崩，跨 realm 的 instanceof 也全失效。
 * GlobalWindow 复用当前 realm 的内建对象，这些键值相同、自动跳过，只剩真正的 DOM 面会被搬。
 *
 * happy-dom 不提供 alert / confirm / prompt。渲染层曾只调 window.confirm 一处
 * （ui/modal.ts 在缺少 #hm-modal 时的回退，r15 随 TS 主窗删除），这里补一个可编排返回值的桩并记录调用；
 * 将来渲染层真用到其它对话框，再在此处补桩，别在用例里各写一份。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { GlobalWindow } from 'happy-dom';
import type { Element, HTMLElement } from 'happy-dom';

/** `.test-dist/test/fixtures` → `.test-dist` */
const TEST_DIST_ROOT = path.resolve(__dirname, '../..');
/** 仓库根（`.test-dist` 的上一层），用于读 src/renderer 下的宿主 HTML */
const REPO_ROOT = path.resolve(TEST_DIST_ROOT, '..');
/** 渲染层测试产物根，与生产 dist/renderer/js 同构 */
const RENDERER_OUT = path.join(TEST_DIST_ROOT, 'renderer', 'js');

/** 搬运全局时跳过的 Node 宿主名字：被 happy-dom 的同名属性覆盖会当场弄坏测试进程 */
const KEPT_NODE_GLOBALS: ReadonlySet<string> = new Set([
  'global',
  'globalThis',
  'process',
  'Buffer',
  'console',
  'require',
  'module',
  'exports',
  '__dirname',
  '__filename',
  // happy-dom 自己的控制面，只经 DomContext.window 暴露，不进全局
  'happyDOM',
]);

/** alert / confirm / prompt 类调用的文案记录 */
export interface DialogLog {
  /** window.confirm 收到的文案，按调用顺序 */
  readonly confirms: string[];
}

export interface DomContext {
  /** happy-dom 窗口实例（需要 happyDOM.setViewport / waitUntilComplete 时用） */
  readonly window: GlobalWindow;
  readonly document: GlobalWindow['document'];
  readonly dialogs: DialogLog;
  /** 设定后续 window.confirm 的返回值；默认 false（破坏性动作不会因为没编排就被放行） */
  answerConfirm(value: boolean): void;
  /** 按 id 取节点并收窄类型；不存在直接抛，不让用例对着 null 静默空跑 */
  byId<T extends Element = HTMLElement>(id: string): T;
  /** 按选择器取节点并收窄类型；不存在直接抛。判「不存在」请直接用 document.querySelector */
  query<T extends Element = HTMLElement>(selector: string): T;
}

/** 一次 withDom 里被改写的全局：记下进入前的描述符，退出时原样还原 */
interface GlobalPatch {
  key: string;
  before: PropertyDescriptor | undefined;
}

function installGlobals(win: GlobalWindow): GlobalPatch[] {
  const patches: GlobalPatch[] = [];
  const target = globalThis as unknown as Record<string, unknown>;
  for (const key of Object.getOwnPropertyNames(win)) {
    if (KEPT_NODE_GLOBALS.has(key)) continue;
    let value: unknown;
    try {
      value = (win as unknown as Record<string, unknown>)[key];
    } catch {
      // 取值即抛的属性（需要真实浏览器上下文）不搬
      continue;
    }
    const before = Object.getOwnPropertyDescriptor(target, key);
    if (before && !before.configurable) continue; // 不可重定义的宿主全局（undefined / NaN 之流）
    // 同一个内建对象（Object / Promise / …），搬了也是原样。只比数据属性：Node 的
    // globalThis.localStorage 之流是访问器，取值会打 ExperimentalWarning 污染门禁日志。
    if (before && 'value' in before && before.value === value) continue;
    patches.push({ key, before });
    Object.defineProperty(target, key, {
      value,
      configurable: true,
      writable: true,
      enumerable: false,
    });
  }
  return patches;
}

function restoreGlobals(patches: GlobalPatch[]): void {
  const target = globalThis as unknown as Record<string, unknown>;
  // 逆序还原：同一个 key 只会被记录一次，顺序无关，逆序只是为了与安装顺序对称
  for (let i = patches.length - 1; i >= 0; i -= 1) {
    const { key, before } = patches[i]!;
    if (before) Object.defineProperty(target, key, before);
    else delete target[key];
  }
}

/**
 * 在一次性的 happy-dom 文档里跑 fn。
 *
 * @param html 写进 `document.body` 的片段（宿主 HTML 的 body 用 hostBodyHtml() 取）
 * @returns fn 的返回值；fn 抛错时全局照样还原、窗口照样关闭
 */
export async function withDom<T>(
  html: string,
  fn: (ctx: DomContext) => T | Promise<T>,
): Promise<T> {
  const win = new GlobalWindow({ url: 'http://localhost/' });
  const confirms: string[] = [];
  let confirmAnswer = false;
  Object.defineProperty(win, 'confirm', {
    value: (message?: string): boolean => {
      confirms.push(String(message ?? ''));
      return confirmAnswer;
    },
    configurable: true,
    writable: true,
  });

  const patches = installGlobals(win);
  try {
    win.document.body.innerHTML = html;
    const ctx: DomContext = {
      window: win,
      document: win.document,
      dialogs: { confirms },
      answerConfirm(value: boolean): void {
        confirmAnswer = value;
      },
      byId<T extends Element = HTMLElement>(id: string): T {
        const el = win.document.getElementById(id);
        if (!el) throw new Error(`文档里没有 #${id}`);
        return el as unknown as T;
      },
      query<T extends Element = HTMLElement>(selector: string): T {
        const el = win.document.querySelector(selector);
        if (!el) throw new Error(`文档里没有匹配 ${selector} 的节点`);
        return el as unknown as T;
      },
    };
    return await fn(ctx);
  } finally {
    restoreGlobals(patches);
    await win.happyDOM.close();
  }
}

/**
 * 仍是 TS 的宿主窗口 HTML。r15 起只有悬浮层 / 独立面板窗的 `overlay.html`：TS 主窗页 `index.html` 随 TS 主窗删除，
 * 主窗 DOM 由 hm-ui 现场产出（没有静态 body 可取），收窄类型让遗留的 `hostBodyHtml('index')` 在编译期就红。
 */
export type RendererHost = 'overlay';

/**
 * 取宿主 HTML 的 `<body>` 片段。
 * `<script>` 整段剔除：脚本产物由用例自己 importRenderer()，不能让 happy-dom 去抓文件；
 * 片段为空即判失败，避免 HTML 结构变了之后用例对着空文档「全绿」。
 */
export function hostBodyHtml(host: RendererHost): string {
  const file = path.join(REPO_ROOT, 'src', 'renderer', `${host}.html`);
  const html = fs.readFileSync(file, 'utf8');
  const body = /<body[^>]*>([\s\S]*)<\/body>/i.exec(html)?.[1];
  if (!body) throw new Error(`${host}.html 里找不到 <body>`);
  const fragment = body.replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, '').trim();
  if (!fragment) throw new Error(`${host}.html 的 <body> 片段为空`);
  return fragment;
}

let freshCounter = 0;

/**
 * 动态 import 渲染层测试产物。
 *
 * @param relativePath 相对 `.test-dist/renderer/js` 的产物路径，例如 `shared/dom.js`、`ui/tip.js`
 * @param opts.fresh 旁路 ESM 模块缓存，拿一份模块级状态干净的实例
 *   （ui/tip.ts 的 bound、各处的单例守卫都是模块级的，跨用例会残留）
 */
export async function importRenderer<T>(
  relativePath: string,
  opts: { fresh?: boolean } = {},
): Promise<T> {
  const file = path.join(RENDERER_OUT, relativePath);
  if (!fs.existsSync(file)) {
    throw new Error(
      `渲染层测试产物不存在：${path.relative(REPO_ROOT, file)}——先跑 npm run build:test（tsconfig.renderer.test.json 负责这棵树）`,
    );
  }
  const url = pathToFileURL(file);
  if (opts.fresh) {
    freshCounter += 1;
    url.search = `fresh=${freshCounter}`;
  }
  return (await import(url.href)) as T;
}
