/**
 * electron-builder 打包过滤器的等价实现（Q8）。
 *
 * 为什么自己写：packageFiles.mjs 原先 `require('app-builder-lib/out/fileMatcher')` —— 那是
 * electron-builder 的**内部**路径，不在包的导出面上（`require('app-builder-lib')` 只导出
 * Packager / Platform 等十几个符号，没有 FileMatcher），升一次大版本就可能整条断掉，而它
 * 承载的是「什么文件会进安装包」这条构建期断言。这里按 electron-builder 26.15.3 的行为
 * 1:1 复刻所需的那一小块：minimatch（dot:true）+ minimatch-all 的「正向只在未命中时测、
 * 否定只在已命中时测」+ 目录的 partial 匹配。
 *
 * 复刻范围严格限定在本仓库打包面用到的 glob 语法：`*` / `?` / `**` / `{a,b}`（含空分支
 * `{,/**\/*}`）/ 字符类 `[abc]` / 前缀 `!`。不支持 extglob（`+(a|b)`）与 `{1..3}` 数值区间——
 * electron-builder 的默认模式与 package.json build.files 都没有用到，真用到时这里会按字面量
 * 匹配而不是悄悄放行（fail-close 方向）。
 *
 * 漂移告警：buildManifest.test.ts 里有一条用例，在本机能解析到 app-builder-lib 内部模块时
 * 把两套实现放在同一份路径语料上逐条比对；解析不到就跳过。生产脚本不依赖它。
 */
import path from 'node:path';

/** `**` 段的哨兵 */
const GLOBSTAR = Symbol('globstar');

/**
 * electron-builder 26.15.3 的默认排除清单快照（app-builder-lib/out/fileMatcher.js）。
 * 升级 electron-builder 后由上面说的漂移用例负责报警。
 */
export const EXCLUDED_NAMES =
  '.git,.hg,.svn,CVS,RCS,SCCS,' +
  '__pycache__,.DS_Store,thumbs.db,.gitignore,.gitkeep,.gitattributes,.npmignore,' +
  '.idea,.vs,.flowconfig,.jshintrc,.eslintrc,.circleci,' +
  '.yarn-integrity,.yarn-metadata.json,yarn-error.log,yarn.lock,package-lock.json,npm-debug.log,pnpm-lock.yaml,bun.lock,bun.lockb,' +
  'appveyor.yml,.travis.yml,circle.yml,.nyc_output,.husky,.github,electron-builder.env';
export const EXCLUDED_EXTS =
  'iml,hprof,orig,pyc,pyo,rbc,swp,csproj,sln,suo,xproj,cc,d.ts,' + 'mk,a,o,obj,forge-meta';

/** `{a,b}` 展开（支持嵌套与空分支）；无花括号时原样返回单元素数组 */
export function expandBraces(pattern) {
  const open = pattern.indexOf('{');
  if (open === -1) return [pattern];
  let depth = 0;
  let close = -1;
  const parts = [];
  let current = '';
  for (let i = open; i < pattern.length; i++) {
    const ch = pattern[i];
    if (ch === '{') {
      depth += 1;
      if (depth === 1) continue;
    } else if (ch === '}') {
      depth -= 1;
      if (depth === 0) {
        close = i;
        parts.push(current);
        break;
      }
    } else if (ch === ',' && depth === 1) {
      parts.push(current);
      current = '';
      continue;
    }
    current += ch;
  }
  // 没有配对的 `}`：当字面量处理，不要悄悄吞掉模式
  if (close === -1) return [pattern];
  const head = pattern.slice(0, open);
  const tail = pattern.slice(close + 1);
  const out = [];
  for (const part of parts) {
    for (const expandedPart of expandBraces(part)) {
      for (const expandedTail of expandBraces(tail)) out.push(head + expandedPart + expandedTail);
    }
  }
  return out;
}

/** 单个路径段（不含 `/`）编译成正则；dot:true，所以点开头的文件不需要特殊照顾 */
function segmentToRegExp(segment) {
  let src = '';
  for (let i = 0; i < segment.length; i++) {
    const ch = segment[i];
    if (ch === '*') {
      while (segment[i + 1] === '*') i += 1; // `a**b` 退化为 `a*b`（段内的 ** 不是 globstar）
      src += '[^/]*';
    } else if (ch === '?') {
      src += '[^/]';
    } else if (ch === '[') {
      const end = segment.indexOf(']', i + 1);
      if (end === -1) {
        src += '\\[';
      } else {
        let cls = segment.slice(i + 1, end);
        if (cls.startsWith('!')) cls = `^${cls.slice(1)}`;
        src += `[${cls}]`;
        i = end;
      }
    } else {
      src += ch.replace(/[.+^${}()|[\]\\]/g, '\\$&');
    }
  }
  return new RegExp(`^${src}$`);
}

/** 模式字符串 → { negate, sets }；sets 是花括号展开后的各条段序列 */
export function parsePattern(pattern) {
  let negate = false;
  let rest = pattern;
  while (rest.startsWith('!')) {
    negate = !negate;
    rest = rest.slice(1);
  }
  const sets = expandBraces(rest).map((p) =>
    p.split('/').map((seg) => (seg === '**' ? GLOBSTAR : segmentToRegExp(seg))),
  );
  return { negate, sets, raw: pattern };
}

/**
 * 段序列匹配（minimatch matchOne 的等价实现）。
 * @param {string[]} file 待测路径的分段
 * @param {(symbol|RegExp)[]} pattern 模式分段
 * @param {boolean} partial 目录的「前缀匹配也算命中」——否则 walk 到 dist 就被剪掉，dist/** 永远走不到
 */
function matchSegments(file, pattern, partial) {
  let fi = 0;
  let pi = 0;
  for (; fi < file.length && pi < pattern.length; fi++, pi++) {
    const p = pattern[pi];
    if (p === GLOBSTAR) {
      const pr = pi + 1;
      if (pr === pattern.length) {
        // 末尾的 `**` 吞掉剩余全部段（`.` / `..` 除外，与 minimatch 一致）
        for (; fi < file.length; fi++) {
          if (file[fi] === '.' || file[fi] === '..') return false;
        }
        return true;
      }
      let fr = fi;
      while (fr < file.length) {
        if (matchSegments(file.slice(fr), pattern.slice(pr), partial)) return true;
        if (file[fr] === '.' || file[fr] === '..') break;
        fr += 1;
      }
      // 文件段先用完：部分匹配下仍可能是「还没 walk 到」的目录
      return partial && fr === file.length;
    }
    if (!p.test(file[fi])) return false;
  }
  if (fi === file.length && pi === pattern.length) return true;
  if (fi === file.length) return partial; // 文件段用完、模式还剩：目录前缀
  // 模式用完、文件还剩：只有「末尾空段」（形如 a/node_modules/）算命中
  return fi === file.length - 1 && file[fi] === '';
}

/** 一个模式（含花括号展开的多条）的**原始**命中：不含 `!` 的取反 */
export function matchPattern(relative, parsed, partial) {
  const segments = relative.split('/');
  return parsed.sets.some((set) => matchSegments(segments, set, partial));
}

/**
 * minimatch 的 `match()` 语义：命中返回 `!negate`、未命中返回 `negate`。
 * 也就是说否定模式「命中」时返回 false（该被排除），「没命中」时返回 true（可以留下）。
 * 这一步不能省：minimatch-all 把返回值直接当成新的 match 状态。
 */
export function matchWithNegate(relative, parsed, partial) {
  return matchPattern(relative, parsed, partial) ? !parsed.negate : parsed.negate;
}

/**
 * minimatch-all 语义（joshwnj/minimatch-all，electron-builder 的 util/filter.js 照搬）：
 * 已命中时只再测否定模式，未命中时只再测正向模式——所以 `!` 必须排在它要否定的正向模式之后。
 */
export function minimatchAll(relative, patterns, isDirectory) {
  let match = false;
  for (const pattern of patterns) {
    if (match !== pattern.negate) continue;
    match = matchWithNegate(relative, pattern, isDirectory && !pattern.negate);
  }
  return match;
}

/** 是否含通配（花括号展开出多条也算）——决定要不要自动追加 `<pattern>/**\/*` */
export function hasMagic(pattern) {
  return expandBraces(pattern).length > 1 || /[*?[]/.test(pattern);
}

function ensureNoEndSlash(file) {
  const normalized = file.split(path.sep === '/' ? '\\' : '/').join(path.sep);
  return normalized.endsWith(path.sep) ? normalized.slice(0, -1) : normalized;
}

/**
 * app-builder-lib 的 FileMatcher 等价物（只保留打包面断言用得到的那部分）。
 * 与原实现的差异：不做宏展开（`${arch}` 之类本仓库没用到），没有 `to` / excludePatterns。
 */
export class FileMatcher {
  constructor(from, patterns) {
    this.from = ensureNoEndSlash(from);
    this.patterns = (Array.isArray(patterns) ? patterns : patterns == null ? [] : [patterns]).map(
      (p) => FileMatcher.normalizePattern(p),
    );
    this.isSpecifiedAsEmptyArray = Array.isArray(patterns) && patterns.length === 0;
  }

  /** 去掉 `./` 前缀、反斜杠转正斜杠、posix 规范化（与 app-builder-lib 同口径） */
  static normalizePattern(pattern) {
    let p = pattern;
    if (p.startsWith('./')) p = p.slice(2);
    return path.posix.normalize(p.replaceAll('\\', '/'));
  }

  addPattern(pattern) {
    this.patterns.push(FileMatcher.normalizePattern(pattern));
  }

  prependPattern(pattern) {
    this.patterns.unshift(FileMatcher.normalizePattern(pattern));
  }

  isEmpty() {
    return this.patterns.length === 0;
  }

  containsOnlyIgnore() {
    return !this.isEmpty() && this.patterns.every((it) => it.startsWith('!'));
  }

  /** 与 computeParsedPatterns 一致：无点号且无通配的模式额外补一条 `<pattern>/**\/*` */
  parsedPatterns() {
    const out = [];
    for (const pattern of this.patterns) {
      out.push(parsePattern(pattern));
      if (!pattern.includes('.') && !hasMagic(pattern)) out.push(parsePattern(`${pattern}/**/*`));
    }
    return out;
  }

  /** @returns {(file: string, stat: { isDirectory(): boolean }) => boolean} */
  createFilter() {
    const parsed = this.parsedPatterns();
    const fromWithSlash = this.from.endsWith(path.sep) ? this.from : this.from + path.sep;
    return (file, stat) => {
      if (file === this.from) return true;
      let relative = file.slice(fromWithSlash.length);
      if (path.sep === '\\') {
        if (relative.startsWith('\\')) relative = relative.slice(1);
        relative = relative.replaceAll('\\', '/');
      }
      // 根 node_modules 整体剔除，但子目录里的 node_modules 要留给下面的模式判断
      if (relative === 'node_modules') return false;
      if (relative.endsWith('/node_modules')) relative += '/';
      return minimatchAll(relative, parsed, stat.isDirectory());
    };
  }
}
