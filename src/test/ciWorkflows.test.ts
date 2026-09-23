/**
 * .github/ 下工作流的结构锁（WP-0B CI 热修）：这些约束在本机跑不了工作流、只能靠首跑才暴露，
 * 回退成旧写法时在这里先红。按文本检查（仓库不直接依赖 YAML 解析器），只锁关键行。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const REPO_ROOT = path.join(__dirname, '..', '..');
const read = (rel: string) => fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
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
