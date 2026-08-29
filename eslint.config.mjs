// ESLint flat config（P2-18）。
// 基线原则：务实宽松 —— 现有代码零 error 通过 CI 门禁；
// 有价值但现状尚不满足的规则降为 warn 作为还债清单（见 docs/REVIEW-2026-08.md P2-18 / 6.1-3）。
// 收紧任何规则前先跑 `npm run lint` 确认不引入新 error。
//
// TypeScript 双版本布局（typescript-eslint 尚不支持 TS 7 API，官方过渡方案）：
//   devDependencies["typescript"] = npm:@typescript/typescript6 —— 仅供 typescript-eslint 取 TS6 API（另含 tsc6 可执行）；
//   devDependencies["@typescript/native"] = npm:typescript@^7 —— 提供构建用的 tsc 7，`tsc -p` 行为不变。
// typescript-eslint 支持 TS ≥7.1 后（跟踪 issue #10940）可撤销别名恢复单包。
import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default tseslint.config(
  {
    // 构建产物 / 三方 / 本地缓存 / 数据快照一律不 lint
    ignores: [
      'node_modules/**',
      'dist/**',
      '.test-dist/**',
      'release/**',
      'release-audit-*/**',
      'build/**',
      '.cache/**',
      'data/**',
      'locales/**',
      'sidecar/**',
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    linterOptions: {
      // 失效的 eslint-disable 注释只提示不阻断
      reportUnusedDisableDirectives: 'warn',
    },
    rules: {
      // ---- 存量降级（真实债务，先记账不阻断；清零后应升回 error）----
      // 2026-08-15 首跑基线：no-useless-assignment 6 处、prefer-const 3 处、
      // no-unused-vars 4 处（另 ^_ 前缀按惯例忽略）、no-unused-expressions 2 处（tracker 逗号表达式）。
      'no-useless-assignment': 'warn',
      'prefer-const': 'warn',
      '@typescript-eslint/no-unused-vars': [
        'warn',
        { argsIgnorePattern: '^_', varsIgnorePattern: '^_', caughtErrorsIgnorePattern: '^_' },
      ],
      '@typescript-eslint/no-unused-expressions': 'warn',
      // ---- 领域豁免（按设计如此，不是债务）----
      // 日志解析 / IRC 出站净化 / CSV·WAL 清洗按设计匹配 \x00-\x1f 控制字符
      'no-control-regex': 'off',
      // zh 界面模板串里的全角空格（U+3000）是有意排版；代码区仍禁止
      'no-irregular-whitespace': ['error', { skipStrings: true, skipTemplates: true }],
    },
  },
  {
    // 测试按设计用 require() 在用例内动态加载产物/隔离实例（9 处）；生产代码维持 error
    files: ['src/main/test/**/*.ts'],
    rules: {
      '@typescript-eslint/no-require-imports': 'off',
    },
  },
  {
    // 类型契约工程按设计用三斜线引用拉入全局声明文件（types.d.ts 非模块，无法 import）
    files: ['src/renderer/typecheck/**/*.ts'],
    rules: {
      '@typescript-eslint/triple-slash-reference': 'off',
    },
  },
  {
    // TS 源码（main + renderer + 渲染层类型契约工程）：启用类型感知规则。
    // no-floating-promises / no-misused-promises 已清零并升回 error（生产代码 0 处：
    // 前者存量全在 node:test 惯用调用，已在测试块豁免；后者的渲染层 async 事件回调
    // 统一经 shared/dom.ts onAsync 收敛为 void + rejection 兜底）。
    // await-thenable / switch-exhaustiveness-check 仍为 warn（存量未清零的还债清单）。
    // 注意：src 下每个 .ts 必须归属于下列某个 tsconfig，否则此处会报
    // "not found in any of the provided project(s)"——这是特性：孤儿文件意味着它未被任何工程编译。
    files: ['src/**/*.ts'],
    languageOptions: {
      parserOptions: {
        project: [
          './tsconfig.main.json',
          './tsconfig.renderer.json',
          './tsconfig.renderer.typecheck.json',
        ],
        tsconfigRootDir: import.meta.dirname,
      },
    },
    rules: {
      '@typescript-eslint/no-floating-promises': 'error',
      '@typescript-eslint/no-misused-promises': 'error',
      '@typescript-eslint/await-thenable': 'warn',
      '@typescript-eslint/switch-exhaustiveness-check': 'warn',
    },
  },
  {
    // node:test 顶层 test()/describe() 返回 promise 不 await 是官方惯用法。
    // 必须置于上方类型感知块之后：flat config 后匹配块覆盖前者，否则 src/**/*.ts
    // 会把测试文件的该规则重新拉回 error。生产代码（非 test）维持 error。
    files: ['src/main/test/**/*.ts'],
    rules: {
      '@typescript-eslint/no-floating-promises': 'off',
    },
  },
  {
    // Node ESM 脚本与本配置文件
    files: ['scripts/**/*.mjs', 'eslint.config.mjs'],
    languageOptions: {
      globals: { ...globals.node },
    },
  },
);
