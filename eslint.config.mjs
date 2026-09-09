// ESLint flat config。
// 基线原则：务实宽松 —— 现有代码零 error；有价值但存量尚未清零的规则降为 warn 作为还债清单。
// 门禁：`npm run lint`（0 error）+ `npm run lint:baseline`（warn 数逐规则不得高于下方账本；
// 本地 pre-push 钩子与 .github/workflows/ci.yml 都跑这两步）。收紧任何规则前先跑 `npm run lint` 确认不引入新 error。
// 旧注释引用的 P2-18 与 docs/REVIEW-2026-08.md 在仓库里已不存在（docs/ 目录 8ce6488 起重建），现行台账是 docs/REVIEW.md（E-06）。
//
// TypeScript 双版本布局（typescript-eslint 尚不支持 TS 7 API，官方过渡方案）：
//   devDependencies["typescript"] = npm:@typescript/typescript6 —— 仅供 typescript-eslint 取 TS6 API（另含 tsc6 可执行）；
//   devDependencies["@typescript/native"] = npm:typescript@^7 —— 提供构建用的 tsc 7，`tsc -p` 行为不变。
// typescript-eslint 支持 TS ≥7.1 后（跟踪 issue #10940）可撤销别名恢复单包（REVIEW §7 Q9）。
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
      // 账本由 scripts/lint-baseline.mjs 机器生成 / 比对（含下面类型感知块的 warn）：
      //   npm run lint:baseline         逐规则比对，高于账本即失败
      //   npm run lint:baseline:write   实测下降后刷新账本
      // 勿手改标记块内的数字。prefer-const / no-useless-assignment 清零后升回 error（第二波）。
      // LINT_BASELINE_BEGIN 2026-09-09
      //   @typescript-eslint/no-misused-promises: 22
      //   @typescript-eslint/no-unused-expressions: 2
      //   @typescript-eslint/switch-exhaustiveness-check: 3
      //   no-useless-assignment: 8
      //   prefer-const: 12
      // LINT_BASELINE_END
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
    // TS 源码（main + renderer + shared）：启用类型感知规则。
    // 全部设 warn：这些规则对本库价值高（fail-close 哲学 + 大量 async 边界），
    // 但存量代码尚未清零，先记账不阻断。
    // 注意：src 下每个 .ts 必须归属于下列某个 tsconfig，否则此处会报
    // "not found in any of the provided project(s)"——这是特性：孤儿文件意味着它未被任何工程编译。
    files: ['src/**/*.ts'],
    languageOptions: {
      parserOptions: {
        project: ['./tsconfig.shared.json', './tsconfig.main.json', './tsconfig.renderer.json'],
        tsconfigRootDir: import.meta.dirname,
      },
    },
    rules: {
      '@typescript-eslint/no-floating-promises': 'warn',
      '@typescript-eslint/no-misused-promises': 'warn',
      '@typescript-eslint/await-thenable': 'warn',
      '@typescript-eslint/switch-exhaustiveness-check': 'warn',
    },
  },
  {
    // node:test 的顶层 test()/describe() 调用返回 Promise 是框架惯用写法，不是泄漏（负责人 2026-08-29 审阅同此结论）；须排在上面类型感知块之后才能覆盖其 warn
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
