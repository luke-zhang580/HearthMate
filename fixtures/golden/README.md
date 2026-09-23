# fixtures/golden —— Rust 回归快照（初版由 TypeScript 实现导出）

Rust 重构（docs/rust/00-架构与阶段.md §2.3）的逐字段对拍基准：`crates/hm-golden` 读这里的每个
case，跑 hm-core / hm-data，与这里的 JSON 逐字节比对。

**口径（ROADMAP R7）**：TS 主进程与导出器（原 `npm run dump-golden`）已归档到分支
`archive/electron-ts`，这些文件不再是「另一份实现的产出」，而是 **Rust 自己的回归快照**。
没有第二个实现可以重跑，契约变动只能把当前 Rust 产出写回，再逐路径核对只动了该动的地方。
下文「Power case 是怎么收集来的」「已消除的非确定性」「本次导出」描述的是初版 TS 导出，
保留作来源说明。

## 重写（bless）流程

```text
HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm   # 1. 把当前 Rust 产出写回 power/<case>/vm.json
node scripts/golden-diff-check.mjs '[kinds:]path' …           # 2. 与 HEAD 逐路径求差，只放行允许清单
cargo test -p hm-golden --test tracker_vm                     # 3. 不带开关重跑，必须全绿
```

- 写回用 `hm_golden::canonical_json_file`，与初版导出器的 canonical JSON 逐字节同口径；
- `golden-diff-check` 的规则写法、`added` / `removed` / `changed` 的含义见脚本头注释；
  改口径（而不是加字段）的轮次必须显式写出 `changed`（缺省值的键不出现，常要连带 `removed`）；
- bless 不是门禁的一部分：它跳过比对直接写工作区，由人看 `git diff` 与核对结论决定收不收，
  提交信息里写明允许清单与理由；
- 其它 kind（deckstring / rules / matches / arena / cloud / time / counters）目前没有 bless 开关，
  改动需手工编辑并在提交信息里逐条说明。

### CI 审计：`BLESS.allow`（EN-13c；A3-01 起逐提交）

`.github/workflows/rust.yml` 的 `golden-audit` 作业在每次 push / PR 上跑

```text
node scripts/golden-diff-check.mjs --audit --pr-base <PR base> --push-before <push before> --branch <分支>
```

- **范围**：PR 是 base 之后的提交；push 是 before 之后的提交；新分支首推（before 全 0）或强推后
  before 已不在历史里时，是「远端其它分支上都还没有的提交」——不退到默认分支的 merge-base
  （wp/* 从 feat/rust-rewrite 分出，与 master 的 merge-base 会把整段重构历史卷进来）。
- **逐提交**：范围里每个改了 `fixtures/golden/**` 的提交 C，都用 **C 自己的** `BLESS.allow` 核对
  **C 自己的**改动（`C^..C`）。清单每轮覆盖重写、只写本轮规则，所以一次推送跨多轮 bless 时每轮各带
  各的清单都能过；原先拿最新一轮的清单审整段 base..HEAD，跨多轮必红（62bf5df 那次推送 14 处越界）。
  - C **没有金标变动**（`BLESS.allow` 与本 README 不算）→ 跳过；
  - **有变动** → C 里必须同时改了 [`BLESS.allow`](BLESS.allow)（上一轮留下的清单不能自动放行这一轮；
    规则与上一轮相同时写一行 `# 本轮：<条目号>`，让清单确实随本提交改过），且每一处变动都要被清单
    覆盖，否则红：
    - `power/<case>/vm.json` 与其它子目录下的 `.json` 按清单规则逐路径求差（同上面的手工核对）；
      某个子目录变了、清单里却没有它的规则 → 越界（**不会**退回「只允许 `deck.hand`」的缺省）；
    - JSON 比对管不到的文件（`input.log` / `events.jsonl` / `meta.json` / `Arena.log`、新增或删除的
      case）必须显式写 `raw <glob>` 放行；
  - **删掉** `BLESS.allow` → 越界（只能覆盖重写）；
  - **清单引入之前的历史 bless**：树里还没有 `BLESS.allow`、且是清单最早引入提交（`42edf2a`）祖先的
    提交——CR-11 `643b751`、CR-47 `c7061e2`、CR-36 `05d1184` 等，当时没有清单可写——按历史 bless
    跳过并打印；清单引入之后另起旧基线、不带清单的金标改动照样越界。
- **合并提交**：合并带进来的改动由原提交审计（原提交也在范围里，或早在推送基线时审过），合并本身只看
  「与每个父提交都不同」的金标文件（解决冲突、重新 bless、夹带）。有这类文件时，合并提交里的
  `BLESS.allow` 要能放行「相对**某一个**父提交」的这些差异，且清单相对那个父提交改过。两边都 bless 过
  同一份单行 JSON 而冲突时：合并后重新 bless，清单写两边规则的并集。只有清单冲突、金标文件各取一侧时，
  清单按任一侧解决都行（合并本身没有金标改动）。
- 清单语法（每行一条，`#` 之后是注释）：

  ```text
  added:deck.hand                              # 缺省作用于 power/<case>/vm.json
  deckstring changed:vectors[*].reencoded      # <子目录> <规则>
  raw power/*/events.jsonl                     # glob 相对 fixtures/golden/，* 不跨目录、** 跨
  ```

- 每一轮 bless **覆盖重写**整份 `BLESS.allow`，只写这一轮的规则；历史看 `git log -p BLESS.allow`
  与提交信息。本地推送前可先跑 `node scripts/golden-diff-check.mjs --audit --base origin/<目标分支>`：
  逐个核对 `origin/<目标分支>..HEAD` 的提交，工作区里未提交的金标改动按「下一个提交」一并核对。

## 目录

```
fixtures/golden/
  MANIFEST.json                 本次导出的统计与卡库快照 build 号
  BLESS.allow                   本轮金标变动的允许清单（CI 审计用，见上）
  power/<case>/input.log        输入行（CRLF；按 meta.chunks 切回 feedPower 的批次）
  power/<case>/events.jsonl     PowerLogParser 逐事件输出（每行一条 canonical JSON）
  power/<case>/vm.json          喂完全部行后的 VM 快照（11 个键，见下）
  power/<case>/cards.json       该 case 注入的假卡库种子（cardsDb=fake 时才有）
  power/<case>/meta.json        来源测试 / 卡库口径 / 批次切分 / 输入 sha256 / 额外输入清单
  power/<case>/{decks.log,arena.log}
                                该 case 还喂了这两份日志时才有（见 meta.inputs）
  cards/snapshot-zhCN-sample.json  随包卡库快照的 50 张确定性抽样（按 sha256(id) 升序）
  deckstring/{vectors,random-valid,invalid}.json
  rules/secrets.json            每条 DSL 条件 × ctx 矩阵的判定表 + 触发表派生查询
  rules/pools.json              poolRules / drawPool / genPool / specialCounters 判定
  cloud/<endpoint>/{input.json,parsed.json}
  matches/<case>/{snapshot.json,wal.jsonl,archive.jsonl?,expected.json}
  arena/<case>/{Arena.log,Decks.log?,runs.json}
                                Arena.log 由生产 ArenaLogParser 解析（EN-13a；另有 UTC+8 变体断言）
  time/vectors.json
  counters/vectors.json
```

## 格式

- 所有 `.json` / `.jsonl` 都是 **canonical JSON**：对象键按 UTF-16 码元序、`-0` 写作 `0`、
  无任何多余空白、文件末尾一个换行。Rust 实现是 `hm_golden::canonical_json_file`
  （初版 TS 实现 `src/main/tools/canonicalJson.ts` 在 `archive/electron-ts`）。
- `vm.json` 的键固定为
  `game / deck / opp / secrets / grave / board / counters / effects / discover / bg / bgPool`，
  取自 `Tracker` 的同名 VM getter。值为 `null` 表示该 getter 返回 null（不是「字段缺省」）。
- TS 侧 `undefined` 的可选字段在 JSON 里**不出现**；Rust 侧用
  `Option<T> + skip_serializing_if`，比对按「缺省 = 不存在」。
- 总大小未超过 20 MiB，`events.jsonl` 与 `input.log` 以明文存放（超阈值时导出器会自动改存 `*.gz`）。

## Power case 是怎么收集来的

既有约 1.5 万行引擎测试用 `src/main/test/fixtures/powerLog.ts` 的 DSL 就地拼行，
`feedPower(` 有近 700 处调用点，没有任何集中的 case 表。因此用**录制钩子**而不是手抄：

1. `src/main/tools/goldenRecord.ts` 被 `node --import` 预载进 `node --test` 的每个子进程；
2. 它包装 `Tracker.prototype.feedPower` 与 `PowerLogParser.prototype.handleLine`，
   把行序列（连同 `catchup` / `catchupFinal` 标志）按实例累积；
   用 `node:test` 的**根级 beforeEach/afterEach** 取当前用例名与文件；
   同时包装 `CardsDb` 的注入方法，录下该用例的假卡表；
3. `dumpGolden` 按 `sha256(canonical(行序列 + 批次标志 + 假卡表))` 去重——
   同一序列多次出现只留一份，全部来源测试名记在 `meta.testNames`；
4. 每个 case 用**干净的** `Tracker` 重放，因此 `vm.json` 描述的是
   「空状态 + 这串行 → 这个 VM」，与原测试里可能存在的其他前置无关。

**一行既有测试都没有改动。**

## 卡库

- `meta.cardsDb = "fake"`：该用例注入过假卡表，重放用它（`cards.json` 就是种子操作序列）；
- `meta.cardsDb = "snapshot"`：该用例没注入卡库，重放用随包 `data/cards-snapshot-zhCN.json.gz`
  （不联网），build 号记在 `meta.cardsSnapshotBuild` 与 `MANIFEST.json`；
- `meta.cardsDb = "unavailable"`：注入依赖磁盘 / 网络、无法序列化 —— 只出 `events.jsonl`，
  不出 `vm.json`（`meta.hasVm = false`）。

## 已消除的非确定性

金标必须「同一份源码跑两次字节相同」。以下来源逐条处理：

| 来源 | 处置 |
| --- | --- |
| `Date.now()`（`turnStartedAt` / `matchStartedAt` / 思考时长 / 重连快照 TTL） | `Tracker` 新增可注入的 `now` 字段（默认 `Date.now`，生产行为不变），导出与自检注入固定 `GOLDEN_NOW_MS = 2026-09-19T12:00:00Z` |
| 本地时区（`hs/logTime` 的自然日折叠按本地时区算） | 进程钉到 `TZ=UTC`（`goldenClock.useGoldenTimezone`） |
| 日志文件 mtime（`ArenaLogParser.reset(sessionDir)` 拿 `Arena.log` 的 mtime 当锚点） | 金标一律 `reset()` 不传目录 + 实时口径喂行，锚点即注入的固定时钟 |
| `MatchStore.issues()` / `ArenaStore.issues()` 的 `ts` 与 `.corrupt-<ts>` 备份文件名 | 落盘前剥 `ts`，`backup` 归一为 `hasBackup: true` |
| `ArenaStore` 的轮次 id（`Date.now().toString(36) + Math.random()`） | 按时间序归一为 `run-0/1/2…`，整棵 JSON 里的同串引用一起换（Rust 侧会生成自己的一套主键，这个字段本就不可比） |
| 对象键插入序 | canonical JSON 按码元序排序 |
| 随机卡组码 | 固定 seed 的 mulberry32 |
| 临时目录名 | 不进金标（仅用于构造 MatchStore / ArenaStore 的磁盘状态） |
| gzip 头 MTIME | Node `zlib.gzipSync` 恒写 0，同输入同档位输出逐字节确定 |

交叉校验见 `src/main/test/goldenSelfCheck.test.ts`：随机抽 20 个 power case 重放并断言与
落盘一致，且同一 case 连续重放两次字节相同。

## 初版导出（TS，2026-09-19）

- power：421 个 case（真实日志 1 个），事件 24208 条，
  合并重复输入 45 条，超长跳过 1 条，无 vm 的 0 个。
- cards：50 个 case。
- deckstring：226 个 case。
- rules/secrets：1362 个 case。
- rules/pools：580 个 case。
- cloud：7 个 case。
- matches：7 个 case。
- arena：5 个 case。
- time：14 个 case。
- counters：1 个 case。

## TS 侧已知偏差

初版导出时的约定：发现 TS 有 bug 时不得在导出器里绕过，在对应 `meta.json` 写 `knownDivergence`。
初版没有登记任何 `knownDivergence`。此后的口径修正（如 CR-11、CR-47）走上面的 bless 流程，
理由记在提交信息与 docs/改进计划 的状态表里。
