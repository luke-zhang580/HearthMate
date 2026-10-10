/**
 * .github/ 下工作流的结构锁（WP-0B CI 热修）：这些约束在本机跑不了工作流、只能靠首跑才暴露，
 * 回退成旧写法时在这里先红。按文本检查（仓库不直接依赖 YAML 解析器），只锁关键行。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const REPO_ROOT = path.join(__dirname, '..', '..');
// windows-verify 在 Windows 上也跑这些用例：.gitattributes 已钉 LF，这里再归一一次免得切块失准
const read = (rel: string) =>
  fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
const workflowFiles = () =>
  fs
    .readdirSync(path.join(REPO_ROOT, '.github', 'workflows'))
    .filter((f) => /\.ya?ml$/.test(f))
    .map((f) => `.github/workflows/${f}`);

test('E1-02：工作流里每个 uses: 都钉 40 位 commit SHA，行尾注释写版本', () => {
  const files = workflowFiles();
  assert.ok(files.length >= 4, files.join(', '));
  let seen = 0;
  for (const rel of files) {
    read(rel)
      .split(/\r?\n/)
      .forEach((line, i) => {
        const m = /^\s*(?:-\s+)?uses:\s*(\S+)(.*)$/.exec(line);
        if (!m) return;
        seen++;
        const [, ref, rest] = m;
        if (ref!.startsWith('./')) return; // 仓库内的本地 action 不用钉
        assert.match(
          ref!,
          /^[\w.-]+\/[\w.-]+(\/[\w./-]+)?@[0-9a-f]{40}$/,
          `${rel}:${i + 1} 没钉 commit SHA：${ref}`,
        );
        assert.match(
          rest!,
          /^\s+#\s*\S/,
          `${rel}:${i + 1} 行尾缺版本注释（Dependabot 靠它识别版本）`,
        );
      });
  }
  assert.ok(seen >= 20, `只找到 ${seen} 处 uses:，解析口径可能坏了`);
});

test('E1-02：dependabot 每周检查 github-actions 升级', () => {
  const text = read('.github/dependabot.yml');
  assert.match(text, /^version:\s*2\s*$/m);
  assert.match(text, /package-ecosystem:\s*github-actions/);
  assert.match(text, /interval:\s*weekly/);
});

/** 按作业里的步骤切块（本仓库工作流的步骤一律缩进 6 格：`      - `）。 */
const stepBlocks = (text: string) => text.split(/\r?\n(?= {6}- )/);

test('A3-06：每个 upload-artifact 步骤都允许覆盖同名产物（重跑失败作业不撞 409）', () => {
  let uploads = 0;
  for (const rel of workflowFiles()) {
    for (const block of stepBlocks(read(rel))) {
      if (!/uses:\s*actions\/upload-artifact@/.test(block)) continue;
      uploads++;
      const name = /name:\s*(.+)/.exec(block)?.[1] ?? '?';
      assert.match(block, /\n\s+overwrite:\s*true\b/, `${rel} 的「${name}」缺 overwrite: true`);
    }
  }
  assert.ok(uploads >= 5, `只找到 ${uploads} 个 upload-artifact 步骤`);
});

test('A3-02：windows 装包不传 /D=，安装目录读安装器写的注册表，smoke / replay / 卸载同源', () => {
  const steps = stepBlocks(read('.github/workflows/rust.yml'));
  const install = steps.find((b) => /name:\s*Install NSIS package/.test(b));
  assert.ok(install, '找不到装包步骤');
  // installMode=both：Tauri 模板无条件 MULTIUSER_INIT，/D= 被 MultiUser.nsh 的 CURRENTUSER 分支覆盖
  assert.doesNotMatch(install, /\/D=/);
  assert.match(install, /CurrentVersion\\Uninstall\\\$product/);
  assert.match(install, /InstallLocation/);
  assert.ok(
    install.indexOf('"dir=$dir"') < install.indexOf('Test-Path -LiteralPath $exe'),
    'dir 要先写出：exe 核对失败时卸载步骤照样能清场',
  );
  // 诊断用的递归列目录不能在目录不存在（或边删边列）时抛异常把步骤打挂
  for (const b of steps) {
    for (const m of b.matchAll(/Get-ChildItem[^\n|]*-Recurse[^\n|]*/g)) {
      assert.match(m[0], /-ErrorAction SilentlyContinue/, m[0]);
    }
  }
  for (const name of [
    'Smoke (installed build)',
    'Replay golden (installed build)',
    'Uninstall (silent) and verify clean',
  ]) {
    const b = steps.find((x) => x.includes(`name: ${name}`));
    assert.ok(b, name);
    assert.match(b, /\$\{\{ steps\.install\.outputs\.(exe|dir) \}\}/, `${name} 要取装包步骤的输出`);
    assert.doesNotMatch(b.slice(b.indexOf('run: |')), /\$\{\{/, `${name} 的脚本里不直接内插表达式`);
  }
});

test('E1-05：cfg(windows) 代码进 lint 门禁（ubuntu 交叉 clippy x86_64-pc-windows-gnu，-D warnings）', () => {
  const rust = read('.github/workflows/rust.yml');
  assert.match(
    rust,
    /run: cargo clippy --locked --target x86_64-pc-windows-gnu --workspace --all-targets --all-features -- -D warnings/,
  );
  assert.match(rust, /targets:\s*x86_64-pc-windows-gnu/);
  assert.match(rust, /apt-get install[^\n]*gcc-mingw-w64-x86-64/);
});

/** `jobs:` 下按作业切块（作业 id 缩进 2 格）。 */
const jobBlocks = (text: string) => {
  const jobs = new Map<string, string>();
  const body = text.slice(text.indexOf('\njobs:\n') + 7);
  const parts = body.split(/\r?\n(?= {2}[\w-]+:\s*$)/m);
  for (const part of parts) {
    const id = /^ {2}([\w-]+):/.exec(part)?.[1];
    if (id) jobs.set(id, part);
  }
  return jobs;
};

test('E1-01：release 拆成只读的 build 与只管发布的 publish，写权限不和构建代码同作业', () => {
  // 去掉注释行再看（头注释里会提到 contents: write）
  const text = read('.github/workflows/release.yml')
    .split(/\r?\n/)
    .filter((line) => !/^\s*#/.test(line))
    .join('\n');
  // 工作流级只读，contents: write 只出现一次且在 publish 作业里
  assert.match(text, /\npermissions:\n\s+contents: read\n/);
  assert.equal(text.match(/contents:\s*write/g)?.length, 1);
  const jobs = jobBlocks(text);
  const build = jobs.get('build');
  const publish = jobs.get('publish');
  assert.ok(build && publish, [...jobs.keys()].join(', '));
  assert.match(build, /contents:\s*read/);
  assert.match(build, /persist-credentials:\s*false/);
  assert.doesNotMatch(build, /rust-cache|cache:\s*npm|actions\/cache@/, 'build 作业不读写缓存');
  assert.match(publish, /needs:\s*build/);
  assert.match(publish, /contents:\s*write/);
  assert.doesNotMatch(publish, /actions\/checkout@|npm |cargo /, 'publish 不检出、不跑构建');
  assert.match(publish, /actions\/download-artifact@/);
  assert.match(publish, /sha256sum -c SHA256SUMS/);
  assert.match(publish, /gh release create "\$TAG" --draft --verify-tag/);
  // tag 名经 env 进脚本（E1-02）：run: 块里不直接内插 github.ref_name
  for (const step of stepBlocks(text)) {
    const run = step.indexOf('run:');
    if (run >= 0) assert.doesNotMatch(step.slice(run), /\$\{\{\s*github\.ref_name/, step);
  }
});

test('跑 cargo 的作业都先显式装 rust-toolchain.toml 钉的工具链（windows-verify 原先靠 rustup 自动安装）', () => {
  let jobsWithCargo = 0;
  for (const rel of workflowFiles()) {
    for (const [id, job] of jobBlocks(read(rel))) {
      const steps = stepBlocks(job);
      // build:ui（r13 w3-switch）经 trunk 调 cargo 编 hm-ui，与 build:sidecar 同样算「跑 cargo」
      const firstCargo = steps.findIndex((b) =>
        /run:[^\n]*(\bcargo |build:sidecar|build:ui)/.test(b),
      );
      if (firstCargo < 0) continue;
      jobsWithCargo++;
      const readChannel = steps.findIndex((b) => b.includes("sed -n 's/^channel"));
      const install = steps.findIndex(
        (b) =>
          /uses:\s*dtolnay\/rust-toolchain@/.test(b) &&
          /toolchain:\s*\$\{\{ steps\.toolchain\.outputs\.channel \}\}/.test(b),
      );
      assert.ok(
        readChannel >= 0 && install > readChannel,
        `${rel} ${id}：没按 rust-toolchain.toml 装工具链`,
      );
      assert.ok(install < firstCargo, `${rel} ${id}：cargo 跑在装工具链之前`);
    }
  }
  // rust.yml 的 linux / windows-clippy / windows / package（r15 外审 C1：出包从 windows 拆出）、release 的 build、
  // windows-verify 的 test、bench 的 bench（IR2-H-08），
  // ci.yml 的 check 与 cascade-smoke 的 cascade-smoke（r13 w3-switch：先出 hm-ui 产物），
  // windows-verify 的 deps-audit（r15 U6：cargo deny 替代 npm audit），
  // rust.yml 的 golden-audit（r15-ci-steps：并跑 xtask golden-diff）与 cascade-smoke-rs 的 cascade-smoke-rs（r15 U3：hm-browser），
  // cascade-smoke-rs 的 hm-browser（外部审阅 R3：hm-browser 的 fmt / clippy / test 门禁）
  assert.equal(jobsWithCargo, 13);
});

test('r13 w3-switch：先装配 dist/tauri 的作业都装 wasm32 目标与钉版 trunk，并先出 hm-ui 产物', () => {
  // trunk 版本钉 Trunk.toml 的 trunk-version 下限（>=0.21.14 的实际所用版本）
  const pinned = /^trunk-version\s*=\s*">=([\d.]+)"/m.exec(read('crates/hm-ui/Trunk.toml'))?.[1];
  assert.ok(pinned, 'crates/hm-ui/Trunk.toml 缺 trunk-version');
  // `npm run build` 末段的 verify / stage 要 hm-ui 产物；cargo tauri build 由 beforeBuildCommand 自己跑 build:ui
  const needsUi = /run:[^\n]*(npm run build(?![:\w-])|stage:tauri|cargo tauri build)/;
  let jobs = 0;
  for (const rel of workflowFiles()) {
    for (const [id, job] of jobBlocks(read(rel))) {
      const steps = stepBlocks(job);
      const first = steps.findIndex((b) => needsUi.test(b));
      if (first < 0) continue;
      jobs++;
      const before = steps.slice(0, first);
      assert.ok(
        before.some(
          (b) =>
            /uses:\s*dtolnay\/rust-toolchain@/.test(b) &&
            /targets:[^\n]*\bwasm32-unknown-unknown\b/.test(b),
        ),
        `${rel} ${id}：装配前没装 wasm32-unknown-unknown 目标`,
      );
      assert.ok(
        before.some((b) => b.includes(`cargo install trunk --version ${pinned} --locked`)),
        `${rel} ${id}：装配前没按 Trunk.toml 钉的 ${pinned} 装 trunk`,
      );
      if (!/cargo tauri build/.test(steps[first]!)) {
        assert.ok(
          before.some((b) => /run:[^\n]*npm run build:ui\b/.test(b)),
          `${rel} ${id}：npm run build / stage:tauri 之前没跑 npm run build:ui`,
        );
      }
    }
  }
  // ci.yml check、rust.yml linux / windows-clippy / windows / package、release build、windows-verify test、cascade-smoke、
  // cascade-smoke-rs（r15 U3：hm-browser 版冒烟，与 JS 版同一套前端构建）
  assert.equal(jobs, 9);
  // 出包的 beforeBuildCommand 第一步就是 build:ui（主窗为 TS 时脚本自己跳过）
  const conf = JSON.parse(read('crates/hm-app/tauri.conf.json')) as {
    build: { beforeBuildCommand: string; beforeDevCommand: { script: string } };
  };
  assert.match(
    conf.build.beforeBuildCommand,
    /^npm run build:ui && npm run build && npm run stage:tauri$/,
  );
  assert.match(
    conf.build.beforeDevCommand.script,
    /^npm run build:ui -- --dev && npm run build && npm run stage:tauri$/,
  );
});

test('R12-X1：rust.yml 的 package 作业在 release 档 build:ui 之后跑 hm-ui 体积门禁（Git Bash 的 GNU gzip）', () => {
  // r15 外审 C1：release 档 hm-ui、体积门禁与出包从 windows（测试）作业拆到 package 作业
  const steps = stepBlocks(jobBlocks(read('.github/workflows/rust.yml')).get('package') ?? '');
  // release 档：`npm run build:ui` 后面不带 `-- --dev`（debug 档不代表体积）
  const build = steps.findIndex((b) => /\n\s+run: npm run build:ui[ \t]*(\n|$)/.test(b));
  const size = steps.findIndex((b) => /\n\s+- name: hm-ui size budget\n/.test(`\n${b}`));
  assert.ok(build >= 0, 'package 作业没有 release 档的 npm run build:ui');
  assert.ok(size > build, 'hm-ui 体积门禁要跑在 release 档 build:ui 之后');
  assert.match(
    steps[size]!,
    /\n\s+node scripts\/check-ui-size\.mjs |out=\$\(node scripts\/check-ui-size\.mjs /,
  );
  assert.match(
    steps[size]!,
    /\n\s+shell: bash\n/,
    '量法是 GNU gzip -9 -n：Windows runner 上走 Git Bash',
  );
});

test('R13-X7：package 作业的体积门禁带 --base <上一放行头>（推放行分支取 before，其余取与放行分支的 merge-base）', () => {
  const job = jobBlocks(read('.github/workflows/rust.yml')).get('package') ?? '';
  const steps = stepBlocks(job);
  // merge-base 与 git show 基线提交里的预算文件都要完整历史
  const checkout = steps.find((b) => /uses:\s*actions\/checkout@/.test(b));
  assert.ok(checkout, 'package 作业没有 checkout');
  assert.match(
    checkout,
    /\n\s+fetch-depth:\s*0\n/,
    'package 作业要 fetch-depth: 0（--base 要历史）',
  );
  const resolve = steps.findIndex((b) => /\n\s+id: sizebase\n/.test(b));
  const size = steps.findIndex((b) => /- name: hm-ui size budget\n/.test(b));
  assert.ok(resolve >= 0 && size > resolve, '先算上一放行头，再跑体积门禁');
  const r = steps[resolve]!;
  assert.match(r, /PUSH_BEFORE: \$\{\{ github\.event\.before \}\}/);
  assert.match(r, /rel=feat\/rust-rewrite\n/);
  assert.match(r, /\[ "\$BRANCH" = "\$rel" \]/, '只有推放行分支本身才取 before');
  assert.match(r, /git merge-base HEAD "refs\/remotes\/origin\/\$rel"/);
  assert.match(r, /echo "base=\$base" >> "\$GITHUB_OUTPUT"/);
  assert.match(r, /::warning title=hm-ui size budget::算不出上一放行头/);
  const sz = steps[size]!;
  assert.match(sz, /SIZE_BASE: \$\{\{ steps\.sizebase\.outputs\.base \}\}/);
  assert.match(sz, /args=\(--base "\$SIZE_BASE"\)/);
  assert.match(sz, /node scripts\/check-ui-size\.mjs "\$\{args\[@\]\}"/);
  // 预警（含「基线无预算文件、--base 没有生效」）进注解；退出码照脚本的
  assert.match(sz, /grep -F '预警：'/);
  assert.match(sz, /::warning title=hm-ui size budget::/);
  assert.match(sz, /\n\s+exit "\$rc"\n?/);
  // 事件字段只经 env 传，脚本里不直接内插表达式（分支名可被推送者控制）
  for (const b of [r, sz]) assert.doesNotMatch(b.slice(b.indexOf('run: |')), /\$\{\{/);
  // 不在预算文件里记 releasedAt（被检的改动能顺手改掉自己的基线）
  assert.doesNotMatch(read('crates/hm-ui/size-budget.json'), /releasedAt/);
});

// ci-gate 必需项来自这几份工作流的全部作业。cascade-smoke-rs.yml：2026-10-10 用户裁定 Rust 版真层叠冒烟转必过，
// 连同同文件的 hm-browser 门禁一起进清单（NEW-GW-01）
const CI_GATE_WORKFLOWS = [
  '.github/workflows/ci.yml',
  '.github/workflows/rust.yml',
  '.github/workflows/cascade-smoke-rs.yml',
];

test('E1-04：发版先断言 tag 指向的提交上 ci.yml / rust.yml / cascade-smoke-rs.yml 全部作业已绿，清单与作业名同步', () => {
  const release = read('.github/workflows/release.yml');
  const jobs = jobBlocks(release);
  const gate = jobs.get('ci-gate');
  assert.ok(gate, [...jobs.keys()].join(', '));
  assert.match(gate, /checks:\s*read/);
  assert.match(gate, /gh api --paginate "repos\/\$GH_REPO\/commits\/\$sha\/check-runs/);
  assert.doesNotMatch(gate, /actions\/checkout@|npm |cargo /, 'ci-gate 只读 API，不跑门禁');
  assert.match(
    jobs.get('build') ?? '',
    /\n\s+needs:\s*\[ci-gate, golden-audit\]\n/,
    'CI 不绿就不开 windows 出包',
  );
  // 必需项清单 = CI_GATE_WORKFLOWS 全部作业的 check-run 名（有 name: 取 name，否则取作业 id）
  const listed = /done <<'EOF'\n([\s\S]*?)\n\s*EOF\n/.exec(gate)?.[1];
  assert.ok(listed, '找不到必需项清单');
  const required = listed
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)
    .sort();
  const expected: string[] = [];
  for (const rel of CI_GATE_WORKFLOWS) {
    for (const [id, job] of jobBlocks(read(rel))) {
      expected.push(/^ {4}name:\s*(.+?)\s*$/m.exec(job)?.[1] ?? id);
    }
  }
  assert.deepEqual(
    required,
    expected.sort(),
    '作业改名 / 增删后要同步 release.yml 的 ci-gate 清单',
  );
  // 两个冒烟相关的 check-run 名写死在这里：改名要同步 GitHub 分支保护的必需检查
  assert.ok(required.includes('cascade smoke (hm-browser)'), required.join(' | '));
  assert.ok(required.includes('hm-browser (fmt + clippy + test)'), required.join(' | '));
  // 必需作业不许作业级 continue-on-error（否则「必需」形同虚设）；cascade-smoke-rs.yml 连步骤级也不许
  // （转必过前 Run / Summarize / schema 三步各自 continue-on-error，断言红了不拦）。rust.yml linux 作业的覆盖率
  // 那一步是有意的步骤级例外（测试已由 min-tests 判过）
  for (const rel of CI_GATE_WORKFLOWS) {
    for (const [id, job] of jobBlocks(read(rel))) {
      const live = job
        .split('\n')
        .filter((line) => !/^\s*#/.test(line))
        .join('\n');
      assert.doesNotMatch(
        live,
        rel.endsWith('/cascade-smoke-rs.yml') ? /continue-on-error/ : /^ {4}continue-on-error:/m,
        `${rel} ${id}：必需作业不许 continue-on-error`,
      );
      assert.doesNotMatch(
        live,
        /^ {4}name:.*\boptional\b/m,
        `${rel} ${id}：必需作业名不该带 optional`,
      );
    }
  }
});

test('NEW-GW-01：Rust 版真层叠冒烟必过——钉 Chrome for Testing（sha256 校验），红了照样出摘要与 artifact', () => {
  const job =
    jobBlocks(read('.github/workflows/cascade-smoke-rs.yml')).get('cascade-smoke-rs') ?? '';
  assert.match(job, /^ {4}name: cascade smoke \(hm-browser\)$/m);
  const steps = stepBlocks(job);
  const find = (name: string) => {
    const i = steps.findIndex((b) => b.includes(`- name: ${name}\n`));
    assert.ok(i >= 0, `找不到步骤「${name}」`);
    return i;
  };
  // 钉版 CfT：版本、地址、sha256 写死，地址里的版本与 CFT_VERSION 一致；先 sha256sum -c 再解包，再设 HM_CHROMIUM
  const cftAt = find('Install Chrome for Testing (pinned, sha256-verified)');
  const cft = steps[cftAt]!;
  const version = /\n\s+CFT_VERSION: (\d+\.\d+\.\d+\.\d+)\n/.exec(cft)?.[1];
  assert.ok(version, '缺 CFT_VERSION');
  assert.ok(
    cft.includes(
      `CFT_URL: https://storage.googleapis.com/chrome-for-testing-public/${version}/linux64/chrome-linux64.zip\n`,
    ),
    'CFT_URL 要是 CfT 官方 linux64 包，且与 CFT_VERSION 同版本',
  );
  assert.match(cft, /\n\s+CFT_SHA256: [0-9a-f]{64}\n/);
  const verify = cft.indexOf('sha256sum -c');
  const unzip = cft.indexOf('unzip ');
  const env = cft.indexOf('HM_CHROMIUM=$chrome');
  assert.ok(verify > 0 && unzip > verify && env > unzip, '先校验 sha256，再解包，再设 HM_CHROMIUM');
  assert.match(cft, />> "\$GITHUB_STEP_SUMMARY"/, 'Chrome 版本写进作业摘要');
  // 不再用 runner 镜像自带的 Google Chrome stable（版本随镜像漂移）
  assert.doesNotMatch(job, /google-chrome|dl\.google\.com\/linux/);
  // 字体与运行库在 CfT 之前装；整套都在冒烟之前
  const libs = find('Install fonts and Chrome runtime libs');
  assert.match(steps[libs]!, /fonts-wqy-zenhei/);
  assert.match(steps[libs]!, /libnss3/);
  const run = find('Run cascade smoke (hm-browser)');
  assert.ok(libs < cftAt && cftAt < run);
  // schema 导出红时冒烟照跑（其余各条照出结果），但作业照红（不设 continue-on-error，见上一用例）
  assert.match(
    steps[run]!,
    /\n\s+if: \$\{\{ success\(\) \|\| \(!cancelled\(\) && steps\.schema\.outcome == 'failure'\) \}\}\n/,
  );
  // 红了照样出摘要、传 summary.json
  assert.match(
    steps[find('Summarize cascade smoke (job summary + annotations)')]!,
    /\n\s+if: \$\{\{ always\(\)/,
  );
  assert.match(steps[find('Upload smoke output (summary.json)')]!, /\n\s+if: always\(\)\n/);
});

test('IR2-B-01：发版前独立按全部历史重跑金标审计（不信历史检查结论），build 等它；push 审计要完整历史', () => {
  const release = read('.github/workflows/release.yml');
  const jobs = jobBlocks(release);
  const audit = jobs.get('golden-audit');
  assert.ok(audit, [...jobs.keys()].join(', '));
  assert.match(audit, /fetch-depth:\s*0/);
  assert.match(audit, /persist-credentials:\s*false/);
  assert.match(audit, /^\s+run: node scripts\/golden-diff-check\.mjs --audit --full\s*$/m);
  assert.doesNotMatch(audit, /contents:\s*write|\bcargo |\bnpm /, '只要 Node + git 历史');
  // ci-gate 只认 tag 提交上最新一次检查，洗绿过的越界 bless 拦不住；出包必须同时等这一作业
  assert.match(jobs.get('build') ?? '', /\n\s+needs:\s*\[ci-gate, golden-audit\]\n/);
  const push = jobBlocks(read('.github/workflows/rust.yml')).get('golden-audit') ?? '';
  assert.match(push, /fetch-depth:\s*0/);
  assert.match(push, /run: node scripts\/golden-diff-check\.mjs --audit --pr-base "\$PR_BASE"/);
});

test('IR2-H-08：#[ignore] 的性能基准有工作流跑（手动 / 每周），且不进 push 门禁与发版 ci-gate', () => {
  const bench = read('.github/workflows/bench.yml');
  assert.match(bench, /\n {2}workflow_dispatch:/);
  assert.match(bench, /\n {2}schedule:\n\s+- cron: /);
  assert.doesNotMatch(bench, /\n {2}(push|pull_request):/, '基准不在 push / PR 上跑');
  for (const target of [
    '-p hm-data --test matches_volume -- --ignored',
    '-p hm-golden --test power_events -- --ignored real_log_parse_benchmark',
    '-p hm-golden --test tracker_vm -- --ignored tracker_end_to_end_benchmark',
  ]) {
    assert.ok(bench.includes(`cargo test --locked --release ${target}`), target);
  }
  // matches_volume 按渲染层单页 200 条量（此前 50 条，与生产差 4 倍）
  const volume = read('crates/hm-data/tests/matches_volume.rs');
  assert.match(volume, /^const PAGE: i64 = 200;$/m);
  for (const probe of [
    'store.summary(Some(&filter), true)',
    'store.archetype_matrix(',
    'store.deck_stats(',
  ]) {
    assert.ok(volume.includes(probe), `matches_volume 基准缺 ${probe}`);
  }
});
