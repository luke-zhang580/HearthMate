# fixtures/golden —— Rust 回归快照（初版由 TypeScript 实现导出）

Rust 重构（docs/rust/00-架构与阶段.md §2.3）的逐字段对拍基准：`crates/hm-golden` 读这里的每个
case，跑 hm-core / hm-data，与这里的 JSON 逐字节比对。

**口径（ROADMAP R7）**：TS 主进程与导出器（原 `npm run dump-golden`）已删除，历史在
`dab45be` 及之前的提交里（`git show <提交>:<路径>` 可取），这些文件不再是「另一份实现的产出」，而是 **Rust 自己的回归快照**。
没有第二个实现可以重跑，契约变动只能把当前 Rust 产出写回，再逐路径核对只动了该动的地方。
下文「Power case 是怎么收集来的」「已消除的非确定性」「初版导出」描述的是初版 TS 导出，
保留作来源说明。

## 先审阅失败实际值

设置 `HM_GOLDEN_ACTUALS_DIR` 为绝对输出路径后，`tracker_vm_matches_golden` 会把不符 case 的实际 VM 和战绩写到该目录；`power_events_match_golden` 同样导出不符的 `events.jsonl`。
测试仍按原金标判失败，不修改 `fixtures/golden`。适合先做逐路径审查，再决定修代码或按下文流程更新预期。

```powershell
$env:HM_GOLDEN_ACTUALS_DIR = Join-Path (Get-Location) 'target/golden-actuals'
cargo test --locked -p hm-golden --test tracker_vm tracker_vm_matches_golden
Remove-Item Env:HM_GOLDEN_ACTUALS_DIR
```

## 重写（bless）流程

```text
HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm   # 1. 把当前 Rust 产出写回 power/<case>/vm.json（meta.records 的 case 连带 records.json）
HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test power_events # 1'. 解析器事件口径变了时写回 events.jsonl（raw 放行）
cargo xtask golden-diff '[kinds:]path' …                      # 2. 与 HEAD 逐路径求差，只放行允许清单
cargo test -p hm-golden --test tracker_vm                     # 3. 不带开关重跑，必须全绿
```

- 写回用 `hm_golden::canonical_json_file`，与初版导出器的 canonical JSON 逐字节同口径；
- `cargo xtask golden-diff` 的规则写法、`added` / `removed` / `changed` / `reordered` 的含义见 `xtask/src/tasks/golden_diff.rs` 头注释；
  改口径（而不是加字段）的轮次必须显式写出 `changed`（缺省值的键不出现，常要连带 `removed`）；
- **只换序的数组写 `reordered:<数组路径>`**（r13-xtask ⑤）：路径精确指向数组本身（可带 `[*]`，如
  `reordered:rows[*].cards`，不命中子树），改前改后长度相同、元素的多重集合相同（逐元素判等，对象
  键序无关）、只是排列不同时，该数组下标子树里逐下标比出来的变动一并放行；任何一个元素的内容变了
  （加字段、改值、长度变化）就不算重排，照常交给别的规则判——同一轮既加字段又换序时拆成两次 bless，
  或照旧显式写规则。此前换序只能写 `added+removed+changed:<数组>`，等于整棵子树任意改都放行（r10b
  的 `secrets.candidates`）。`reordered` 是新种类、不改变既有三种的口径，历史提交按各自提交里的清单
  审计结论不变，无需 `AUDIT.waive`；
  - 实现只剩 `cargo xtask golden-diff`（JS 版 `scripts/golden-diff-check.mjs` 已随 r15 去 npm 删除，删前两版同口径对拍）；
- bless 不是门禁的一部分：它跳过比对直接写工作区，由人看 `git diff` 与核对结论决定收不收，
  提交信息里写明允许清单与理由；
- deckstring 也有同一个开关（`HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test deckstring`），只重写编码产物（`vectors.json` 的
  `reencoded` 与 `random-valid.json` 的 `code`），解码、指纹与错误消息照常比对；
- 其它 kind（rules / matches / arena / cloud / time / counters）目前没有 bless 开关，
  改动需手工编辑并在提交信息里逐条说明。

### CI 审计：`BLESS.allow`（EN-13c；A3-01 起逐提交）

`.github/workflows/rust.yml` 的 `golden-audit` 作业在每次 push / PR 上跑（只改文档的推送与 PR 按 `paths-ignore` 不触发这份工作流）

```text
cargo xtask golden-diff --audit --pr-base <PR base> --push-before <push before> --branch <分支>
```

发版时 `.github/workflows/release.yml` 的 `golden-audit` 作业再独立跑一遍全部历史
（`cargo xtask golden-diff --audit --full`），`build` 等它通过才出包（IR2-B-01）。

- **范围**：PR 是 base 之后的提交（快速反馈）；push（含首推）是**全部历史**——不看 `before`、
  不排除任何分支。清单引入之前的提交按历史 bless 跳过，合并提交只审自己产生的改动，所以整段
  重构历史不会被当成越界（2026-09-24 引入时实测：91 个改金标的提交约 4 秒）。
  - IR-G2-02：此前普通推送按 `before` 取范围，不粘滞——`before` 那次推送若因 `cancel-in-progress`
    被取消、或还没跑完就有了下一次推送，中间引入的越界提交此后任何一次推送都排除它，永远审不到。
  - IR2-B-01：IR-G2-02 之后 push 改成排除「远端其它分支已有的提交」，只堵了一半——越界提交先推到
    分支 X（红），再合进分支 Y 推送：Y 的范围排除 `origin/X` 已有的提交，合并提交的金标又等于父
    提交（merge-inherited），Y 判绿；快进合并、或任何别的远端分支也含它时同样洗绿，发版 `ci-gate`
    只看 tag 提交上最新一次检查。现在越界提交在任何分支、任何一次推送里都红（粘滞）。
  - **豁免**：已推送的越界提交改不了历史，只能在 `fixtures/golden/AUDIT.waive` 逐行登记
    `<完整提交号> <理由>`（评审签字；不认简写，写错本身判失败）。豁免的提交照样打印越界明细，
    判 `waived`、不计失败。豁免清单与 `BLESS.allow` / 本 README 一样不算金标变动。
- **逐提交**：范围里每个改了 `fixtures/golden/**` 的提交 C，都用 **C 自己的** `BLESS.allow` 核对
  **C 自己的**改动（`C^..C`）。清单每轮覆盖重写、只写本轮规则，所以一次推送跨多轮 bless 时每轮各带
  各的清单都能过；原先拿最新一轮的清单审整段 base..HEAD，跨多轮必红（62bf5df 那次推送 14 处越界）。
  - C **没有金标变动**（`BLESS.allow` 与本 README 不算）→ 跳过；
  - **有变动** → C 里必须同时改了 [`BLESS.allow`](BLESS.allow)（上一轮留下的清单不能自动放行这一轮；
    规则与上一轮相同时写一行 `# 本轮：<条目号>`，让清单确实随本提交改过），且每一处变动都要被清单
    覆盖，否则红：
    - `power/<case>/vm.json`、`power/<case>/records.json` 与其它子目录下的 `.json` 按清单规则
      逐路径求差（同上面的手工核对）；某个子目录变了、清单里却没有它的规则 → 越界（**不会**退回
      「只允许 `deck.hand`」的缺省）；
    - JSON 比对管不到的文件（`input.log` / `events.jsonl` / `meta.json` / `Arena.log`、新增或删除的
      case）必须显式写 `raw <glob>` 放行——`raw` **不能**放行「修改」（status `M`）过的可比对 JSON
      （即上一条能逐路径求差的那些文件），那种改动字段级审计管得到，写 `raw` 等于整个绕过它。
      027c7f2 一类只用 `raw power/real-bg-*/**` 整目录放行 vm.json / records.json 修改的写法（IR-G-01）
      从此不再是合法用法；这条新口径只对引入它之后的提交生效，见下一条；
  - **删掉** `BLESS.allow` → 越界（只能覆盖重写）；
  - **清单引入之前的历史 bless**：树里还没有 `BLESS.allow`、且是清单最早引入提交（`42edf2a`）祖先的
    提交——CR-11 `643b751`、CR-47 `c7061e2`、CR-36 `05d1184` 等，当时没有清单可写——按历史 bless
    跳过并打印；清单引入之后另起旧基线、不带清单的金标改动照样越界；
  - **`raw` 不放行「修改」这条口径引入之前的历史 bless**（IR-G-01）：与上面「清单引入之前」是两码
    事——那几轮提交（027c7f2、d1296ae、dd76458、22d42b2、4de56c5、fa28792 等）当时树里已经有
    `BLESS.allow`，只是 `raw` 的口径更宽松，靠它整目录放行过 real-bg-\* 的改动并且真的通过了当时
    的 CI。追溯性判它们越界既改不了历史又没有意义，所以按引入这条新口径的提交（`xtask/src/tasks/golden_diff.rs` 里的
    `marker_since_commit(…, RAW_STRICT_MARKER)`）分界：之前的提交继续按旧口径审（`raw` 命中即放行、`records.json` 不算
    可比对文件），自那次提交起（含）的提交一律按新口径。**不需要改这些历史提交或迁移
    `BLESS.allow`**——只对新提交生效。「之后」按**后代或提交时间晚于分界提交**算（IR2-B-01）：
    从分界之前的旧基线分出的分支上、之后才写的 bless 同样走新口径。IR2-B-08 的「数组长度变化逐下标
    求差 + 路径为空的规则判语法错误」按同一办法以 `DIFF_STRICT_MARKER` 分界（后代或提交时间晚于它）。
- **合并提交**：合并带进来的改动由原提交审计（原提交也在范围里，或早在推送基线时审过），合并本身只看
  「与每个父提交都不同」的金标文件（解决冲突、重新 bless、夹带）。有这类文件时，合并提交里的
  `BLESS.allow` 要能放行「相对**某一个**父提交」的这些差异，且清单相对那个父提交改过。两边都 bless 过
  同一份单行 JSON 而冲突时：合并后重新 bless，清单写两边规则的并集。只有清单冲突、金标文件各取一侧时，
  清单按任一侧解决都行（合并本身没有金标改动）。
- 清单语法（每行一条，`#` 之后是注释）：

  ```text
  added:deck.hand                              # 缺省作用于 power/<case>/vm.json（命中自身及整棵子树）
  changed:=deck                                # 路径前加 `=` 只匹配节点本身，不放行其子键或数组下标子树
  deckstring changed:vectors[*].reencoded      # <子目录> <规则>
  reordered:secrets.candidates                 # 只放行该数组的纯重排（元素多重集合不变）
  raw power/*/events.jsonl                     # glob 相对 fixtures/golden/，* 不跨目录、** 跨；
                                                # 不放行「修改」过的 vm.json / records.json 等
                                                # 可比对 JSON（IR-G-01），只放行比对管不到的
                                                # 文件、或新增 / 删除整份 case
  ```

- 每一轮 bless **覆盖重写**整份 `BLESS.allow`，只写这一轮的规则；历史看 `git log -p BLESS.allow`
  与提交信息。本地推送前可先跑 `cargo xtask golden-diff --audit --base origin/<目标分支>`：
  逐个核对 `origin/<目标分支>..HEAD` 的提交，工作区里未提交的金标改动按「下一个提交」一并核对。

## 目录

```
fixtures/golden/
  MANIFEST.json                 可核对的计数（power / 目录型域的 case 数、真实日志数）、墙钟 / 时区 / gzip 阈值
                                （tests/golden.rs::manifest_counts_match_tree 核对，IR2-B-06）；cardsSnapshot 钉
                                固定历史快照的 build / 卡数 / locale / SHA-256
                                （tests/cards_snapshot.rs::replay_snapshot_build_matches_manifest 核对）
  BLESS.allow                   本轮金标变动的允许清单（CI 审计用，见上）
  power/<case>/input.log        输入行（CRLF；按 meta.chunks 切回 feedPower 的批次）
  power/<case>/events.jsonl     PowerLogParser 逐事件输出（每行一条 canonical JSON）
  power/<case>/vm.json          喂完全部行后的 VM 快照（16 个键，见下）
  power/<case>/cards.json       该 case 注入的假卡库种子（cardsDb=fake 时才有）
  power/<case>/meta.json        来源测试 / 卡库口径 / 批次切分 / 输入 sha256 / 额外输入清单
  power/<case>/{decks.log,arena.log}
                                该 case 还喂了这两份日志时才有（见 meta.inputs）
  power/<case>/records.json     meta.records = true 时才有：on_match 投出的战绩（真实战棋局，B3-18）
  power/<case>/*.gz             单个文件超过 MANIFEST.gzipThresholdBytes（1 MiB，IR2-B-05）时改存 gzip（MTIME 0）
  cards/cards-snapshot-255026.json.gz
                                snapshot case 重放用的固定历史卡库快照（zhCN，build 255026；与当时的随包快照
                                逐字节相同，不随补丁更新）
  cards/snapshot-zhCN-sample.json  上面那份快照的 50 张确定性抽样（按 sha256(id) 升序）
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
  （初版 TS 实现 `src/main/tools/canonicalJson.ts`，`git show dab45be:src/main/tools/canonicalJson.ts` 可取）。
- `vm.json` 的键固定为
  `game / deck / opp / secrets / grave / board / counters / effects / discover / bg / bgPool`（取自 `Tracker` 的同名
  VM getter）加上 r10 起由宿主口径现算的 `overlay / counterBadges / oppPanel / deckPanel / bgPanel` 共 16 个
  （生产里由帧装配叠上，金标按出厂设置 + 无 meta / 云统计 / 今日会话的固定口径算，见 `hm-golden/tests/tracker_vm.rs`
  的 `golden_overlay` / `golden_badge_settings` / `golden_opp_panel` / `golden_deck_panel_settings` / `golden_bg_panel`）。
  值为 `null` 表示该 getter 返回 null（不是「字段缺省」）。
- TS 侧 `undefined` 的可选字段在 JSON 里**不出现**；Rust 侧用
  `Option<T> + skip_serializing_if`，比对按「缺省 = 不存在」。
- 单个文件超过 1 MiB（`hm_golden::GZIP_THRESHOLD_BYTES`，与 `MANIFEST.gzipThresholdBytes` 同值）的
  `input.log` / `events.jsonl` 以 `gzip -9n` 存 `*.gz`（IR2-B-05：原阈值 20 MiB，约 33 MB 明文入库）；
  读取端 `read_case_text` 明文优先、否则读 `.gz`，bless 的 `write_case_text` 沿用已有形态。唯一例外是
  `power/real-arena-underground-2026-09-10/input.log`（1.4 MB）：CI 的 Replay 步骤与 hm-app / hm-data 的
  端到端用例按明文路径复制 / 读取它。`tests/golden.rs` 的 `oversize_golden_files_are_gzipped` 锁住这一口径。
- 合成 `input.log` 照真实日志的形态写，解析器按真实日志读：新开局的完整定义（Player / `FULL_ENTITY` /
  `SHOW_ENTITY` / `CHANGE_ENTITY` 带卡号）里，非 0 的 `ATK` / `COST` / `ARMOR` / `RESOURCES` 等数值标签要印出来，
  不印即 0；「受到伤害」只认 `META_DATA - Meta=DAMAGE`，生命 `DAMAGE` 增量本身不算；合计法伤写在玩家实体的
  `CURRENT_SPELLPOWER_BASE` 上。改了 `input.log` 要同步 `meta.json` 的 `chunks` / `lineCount` / `inputSha256`
  （case 目录名不改）。

## 真实战棋日志（B3-18，2026-09-23）

初版 421 个 power case 里只有 1 个真实日志（地下竞技场）；`battlegrounds-*` / `bg*` 全部是合成 DSL，
模拟的是一个不存在的日志形态（每个大厅玩家一个 Player 实体、英雄 CONTROLLER = 大厅 id、`TEAM_ID` =
队伍、`BACON_SUBSET_*` 挂在 GameEntity、没有占位英雄、攻击块带 Target）。下面这些 case 取自真实日志：

| case | 来源 | 说明 |
| --- | --- | --- |
| `real-bg-139963-pick` | `hslog-tests/139963_battlegrounds_perfect_game.power.log` 前 280 行 | 2022 单人，英雄三选一阶段 |
| `real-bg-139963-combat` | 同上，前 4100 行 | 第 4 回合（GameEntity TURN 4）战斗中途，首攻之后 |
| `real-bg-139963-shop` | 同上，前 12982 行 | 第 9 回合商店阶段末尾 |
| `real-bg-139963` | 同上，整局（`input.log.gz`） | 第 1 名，整局 + 战绩 |
| `real-bg-36393` | `hslog-tests/36393_battlegrounds.power.log`，整局 | 2019 单人，第 4 名 |
| `real-bg-duo-206605` | `hsreplaynet-tests/replays/battlegrounds_duos_trinkets.annotated.xml` 转写 | 2024 Duo + 饰品 |

- **许可**：[HearthSim/hsreplay-test-data](https://github.com/HearthSim/hsreplay-test-data) 以
  **CC0 1.0** 发布（公有领域贡献），日志里的 BattleTag 原样保留（上游已公开）。
- **Duo 不是原始 Power.log**：上游只有 HSReplay 的 annotated XML。`scripts/hsreplay-xml-to-power-log.py`
  把它逐元素转写成 `GameState.DebugPrintPower()` 行（标签名 / 枚举名取 XML 的注解，实体引用按真实日志的
  `[entityName=… id=… zone=… …]` 形态现场推出）；Options / SubSpell 不转写。玩家实体名在 XML 里是静态的，
  所以酒馆座位「每场战斗改名」的现象在这份里看不到；`meta.source = "real-converted"`。
- **没有逐事件金标**：整局日志的事件流太长，每次 bless 整份改写不划算，这三份在 `meta.hasEvents = false`
  里声明只对拍 `vm.json` / `records.json`；`bg_vm` 等需要事件流的对拍现场解析 `input.log`
  （`hm_golden::case_events`）。三份前缀 case 照常带 `events.jsonl`。
- `meta.inputSha256` 是 `input.log`（未压缩字节）的 sha256；`meta.origin` 记来源路径与截取范围。
- 语义断言（英雄候选、我方英雄、随从池占用、商店、阶段、战绩英雄…）与独立真值核对，见
  `crates/hm-golden/tests/real_bg.rs`；本目录的快照只防回归。

### 退役 / 改写的合成战棋 case（B3-01 / B3-03 / B3-04 / B3-05，2026-09-23）

战棋身份改按英雄实体的 `PLAYER_ID`、阶段改按 GameEntity `TURN` 奇偶、Duo 改按 `BACON_DUO_*` /
`BACON_CURRENT_COMBAT_PLAYER_ID` 之后，下面 89 个合成 case 的产出都变了：它们的输入是「每个大厅玩家一个
Player 实体、英雄 CONTROLLER = 大厅 id、`TEAM_ID` = 队伍、我方回合结束即开战」这个不存在的形态，在新模型下
重放只剩退化结果，继续 bless 等于把虚构形态固化成回归基线。逐个处置如下：

- **改写**：被测行为与身份形态无关（三连提示、阵容卡的战斗属性 / 附魔、交手历史的顺序与上限、英雄技能 /
  任务奖励归属、等级提升、金币 / 血宝石），改写成 `crates/hm-core/src/bg/ops.rs` 里按真实形态搭的单测，
  case 目录删除；
- **退役**：被测行为本身建立在虚构形态上（R-id：身份按 CONTROLLER；R-duo：`TEAM_ID` 组队、队友 Player 实体、
  模拟用的「四盘」输入；R-phase：「我方回合结束 = 开战」的阶段判定与 CR-14 的战斗窗口记账），或断言的是
  不移植的战斗模拟（R-sim，规格 §0.1、D-5）。对应行为改由真实日志 case（`real-bg-*`）与真实形态单测覆盖。

B3-07 又退役两个：`powerLog-2843198adae6`（「parser: GameEntity BACON_SUBSET_* 发 entityTag」——真实日志的
`BACON_SUBSET_*` 挂在随从上、GameEntity 上从来没有，解析器不再转发）与 `bgPool-f37b246a6c03`（「随从池按本局可用部落过滤；
Duo 下余 n 隐藏」——种族改由内存侧车给，D-16 放开 Duo 余 n；改由 `bg_tracker.rs` 的
`memory_races_filter_pool_through_tracker` 与 `ops.rs` 的 `mech_subset_keeps_mechanical_minions_in_pool` /
`pool_vm_filters_races_and_flags_duo_doubt` 覆盖）。

`powerLog-39d4bcba470e`（解析器伤害事件「战棋不发」）只是顺带在合成战棋形态里跑，事件流不变，保留并 bless
（`opp.klass` 随身份改口径消失）。

| case | 原测试名 | 处置 | 理由 | 覆盖改由 |
| --- | --- | --- | --- | --- |
| `battlegrounds-013f763d8f4c` | tracker: Duo gameType 开启 bgMode（bgVM 非空、英雄可注册） | 退役 | R-id | duo_teams_come_from_bacon_duo_tags + real-bg-duo-206605 |
| `battlegrounds-1223dd97b99c` | gameOver 清战棋模拟防抖：结束后防抖回调不再触发 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `battlegrounds-12eebd49f4a9` | tracker: PLAYER_TECH_LEVEL 升高记录 tierUps | 改写 | R-id | tier_ups_are_recorded_on_lobby_heroes + real-bg-139963 |
| `battlegrounds-2653a2dd13e0` | Duo：已知四人组中的存活空盘仍视为完整四盘输入 | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-4383eb02973b` | tracker: bgVM heroes hp/armor/tier/place + lastBoard; ranked null | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `battlegrounds-45cd7f6087fa` | tracker: 卡库未知的新手牌随从按日志 CARDTYPE 提示，未知法术不提示 | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-46a45561514d` | tracker: PREMIUM 金色实体与重复酒馆法术不产生三连误报 | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-488458242937` | Duo：counts 对手侧排除队友（有/无 NEXT_OPPONENT 都不落到队友） | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-5fb85e736449` | Solo：当前对手空盘会覆盖旧对手快照并按空盘模拟 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `battlegrounds-5fe7b81f83cc` | Duo：首攻前我方随从换控到队友后进入队友盘 | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-727bb8338845` | tracker: Duo gameType 开启 bgMode（bgVM 非空、英雄可注册） | 退役 | R-id | duo_teams_come_from_bacon_duo_tags + real-bg-duo-206605 |
| `battlegrounds-7520c5bfa76c` | tracker: BG 阵容优先信 CARDTYPE，不把含 _HERO_ 的随从当英雄或未知法术当随从 | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `battlegrounds-763767a17dc7` | tracker: 1 场 + 1 手同卡 → triplesNear；3 只 / 金色 _G 不提示 | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-76aee367984b` | tracker: 白名单内异常——basic 占位与回退一律隐藏，只等 pro（P0-2） | 退役 | R-id | B3-08 饰品单测 + real-bg-duo-206605（饰品 / 异象字段） |
| `battlegrounds-76dd50cc4846` | tracker: 战棋金币 / 下回合 / 血宝石 / 商店 / 生命曲线 / 战网名 | 改写 | R-id | gold_and_blood_gems_follow_local_player_tags + real-bg-139963（商店 / 血线 / 名字） |
| `battlegrounds-7ed89ef8fa3e` | tracker: 战斗收集中冻结 triplesNear；构筑对局 bgVM 为 null | 改写 | R-phase | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-8149df86a54e` | tracker: 上次战斗对手归属不随 NEXT_OPPONENT 切换 | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `battlegrounds-81f7e79d4df0` | tracker: Buddy 两只计入 triplesNear，不被当成英雄 | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-876ac892bc98` | tracker: 1 场 + 1 手同卡 → triplesNear；3 只 / 金色 _G 不提示 | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-9b08743e724f` | tracker: 场+手恰好 2 只同 cardId 非金随从 → triplesNear | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-a13da07e3909` | tracker: 无异常对照——同夹具 basic 占位正常输出 | 退役 | R-id | B3-08 饰品单测 + real-bg-duo-206605（饰品 / 异象字段） |
| `battlegrounds-ac9e03e581dd` | Duo：counts 对手侧排除队友（有/无 NEXT_OPPONENT 都不落到队友） | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-c814a11c81fa` | tracker: Duo gameType 开启 bgMode（bgVM 非空、英雄可注册） | 退役 | R-id | duo_teams_come_from_bacon_duo_tags + real-bg-duo-206605 |
| `battlegrounds-d17f0bd4b64d` | Duo：TEAM_ID 晚于首攻冻结盘到达时立即重建四盘输入 | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-d19c2163d55f` | Solo：我方随从首攻前换控后即使没有 ATTACK 也同步双方快照 | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `battlegrounds-d283ce71a16b` | tracker: 1 场 + 1 手同卡 → triplesNear；3 只 / 金色 _G 不提示 | 改写 | R-id | triples_near_counts_board_and_hand_and_freezes_in_combat |
| `battlegrounds-d309b204a999` | Duo：首攻前 CHANGE_ENTITY 同步刷新交手双方与两名队友四盘 | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-d7769f296623` | Duo：队友随从不进对手阵容；oppName 不落到队友；战棋 turns 记商店回合 | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `battlegrounds-d8ea53273dad` | tracker: 白名单外异常 fail-close——隐藏概率并给出 anomaly 原因（P0-2） | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `battlegrounds-ec8e669b3fb2` | MEGA_WINDFURY 关闭：无独立 WINDFURY 连带清 windfury；有独立 tag 则保留 | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `battlegrounds-f19cf9a95bcb` | Solo：无法归属英雄的空盘提交不会回退上次已知对手 | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `battlegrounds-f5b6b72b975b` | tracker: Duo gameType 开启 bgMode（bgVM 非空、英雄可注册） | 退役 | R-id | duo_teams_come_from_bacon_duo_tags + real-bg-duo-206605 |
| `battlegrounds-f8ba1cb6c534` | parser: emits BG entityTag whitelist (hero HP/armor + player place/tier) | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `bgBoards-13d8388bcdef` | tracker: 战棋快照按 ZONE_POSITION 保留真实左右顺序 | 改写 | R-phase | opponent_board_history_keeps_order_and_caps / combat_seat_minions_belong_to_next_opponent |
| `bgBoards-70bbaad1abb3` | tracker: 首次攻击后冻结初始阵容，亡语召唤与死者移区不污染历史 | 改写 | R-phase | opponent_board_history_keeps_order_and_caps / combat_seat_minions_belong_to_next_opponent |
| `bgBoards-73d1d95eefd3` | tracker: boards capped at 6 (7 rounds keep newest) | 改写 | R-phase | opponent_board_history_keeps_order_and_caps / combat_seat_minions_belong_to_next_opponent |
| `bgBoards-86306dd5a7f9` | tracker: same-turn board overwrite (live attach grows then replaces) | 改写 | R-phase | opponent_board_history_keeps_order_and_caps / combat_seat_minions_belong_to_next_opponent |
| `bgBoards-ea6044f5149f` | tracker: boards accumulate across combats; same-turn overwrite; myCombatBoard | 改写 | R-phase | opponent_board_history_keeps_order_and_caps / combat_seat_minions_belong_to_next_opponent |
| `bgEnchant-41fbca1d62ac` | tracker: 战棋 ATTACHED 进入快照 enchantCardIds（enchParent 在战棋局照常填充） | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `bgEnv-6407295919a8` | tracker: BG without anomaly/trinket → env fields absent | 退役 | R-id | B3-08 饰品单测 + real-bg-duo-206605（饰品 / 异象字段） |
| `bgEnv-aeee7667b663` | tracker: 真英雄先匿名建实体再揭示时仍迁移 Player 等级与饰品 | 退役 | R-id | B3-08 饰品单测 + real-bg-duo-206605（饰品 / 异象字段） |
| `bgEnv-b1499932648e` | tracker: 对手饰品早于英雄实体时暂存并在注册后触发 fail-close | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgEnv-bb20cf94eb81` | tracker: BG env anomaly + myTrinkets + seenRaces + opp hero trinkets | 退役 | R-id | B3-08 饰品单测 + real-bg-duo-206605（饰品 / 异象字段） |
| `bgPool-6febaf93da5c` | B1: 随从池只记我方占用——三连守恒、卖出回补、对手盘面不计 | 退役 | R-phase | pool_holding_* / combat_clones_do_not_add_holding / real_bg 的占用断言 |
| `bgPool-b05ff8fa6792` | B1: 战斗窗口内的离场是过程态，不回补池份 | 退役 | R-phase | pool_holding_* / combat_clones_do_not_add_holding / real_bg 的占用断言 |
| `bgPool-c07e23addd77` | B1: 我方手牌里的随从也占池份，打出去不重复计 | 退役 | R-phase | pool_holding_* / combat_clones_do_not_add_holding / real_bg 的占用断言 |
| `bgRemediation12-0c59e333f191` | WP-D 未完成项 3：TAG_SCRIPT_DATA_NUM_2 一路对齐到引擎 tagScriptDataNum2 | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `bgRemediation12-106039fd16cb` | B2：Dark Gift 按实体存在性判定，不再按 build 号锁死整个赛季 | 退役 | R-id | hp_curve_and_hero_row_share_one_effective_health / dark_gift_falls_back_to_id_shape |
| `bgRemediation12-287944b86c60` | B2：引擎未实现的饰品才 fail-close，并在 VM 里点名是哪张 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-2bab5f95390d` | 收敛：有效生命只剩一套算法（伤害超过生命时护甲不再冒充剩余血量） | 退役 | R-id | hp_curve_and_hero_row_share_one_effective_health / dark_gift_falls_back_to_id_shape |
| `bgRemediation12-2e7a84b112eb` | B10：trinketsUnknown 只在对手侧确实有看不见的饰品时才为真 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-50cf4f50d040` | 收敛：Duo 判定只有一处（bgIsDuo 驱动全部分支） | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `bgRemediation12-55ad98ecfd46` | B5：附魔的 TAG_SCRIPT_DATA_NUM_1 与 cardId 逐下标对齐后进引擎 | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `bgRemediation12-6c4d7bd03b71` | B7：追赶期反复喂盘面不会累积在途任务（只留一个防抖槽） | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-981b267ac62e` | B10：trinketsUnknown 只在对手侧确实有看不见的饰品时才为真 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-9fc449ef49a9` | 收敛：有效生命只剩一套算法（伤害超过生命时护甲不再冒充剩余血量） | 退役 | R-id | hp_curve_and_hero_row_share_one_effective_health / dark_gift_falls_back_to_id_shape |
| `bgRemediation12-ad6ea0887b6f` | B5：我方出牌流水推导 globalInfo；对手侧不猜 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-bb5d6375ea69` | B2：Dark Gift 按实体存在性判定，不再按 build 号锁死整个赛季 | 退役 | R-id | hp_curve_and_hero_row_share_one_effective_health / dark_gift_falls_back_to_id_shape |
| `bgRemediation12-d5e9a4b5e677` | 收敛：Duo 判定只有一处（bgIsDuo 驱动全部分支） | 退役 | R-duo | duo_teammates_and_relay_boards_follow_bacon_tags + real-bg-duo-206605 |
| `bgRemediation12-e3fedc11e277` | B10：trinketsUnknown 只在对手侧确实有看不见的饰品时才为真 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-e43b1618ebfd` | B4：被引擎默认值顶替的输入进 VM 警告表 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-e6f9817ffc6f` | B7：追赶期不跑模拟，结果由追赶结束后的防抖刷新补上 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgRemediation12-efa7f946d512` | WP-D 未完成项 3：只有生命加成（num1 缺省）时 num2 照样进引擎 | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `bgReviewFixes-00f90456e52f` | B-22：solo + 白名单异常 + 超级风怒 → 概率隐藏且原因为 mega-windfury | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-1f9dd5aef18f` | B-12：随从池 VM 按 bgPoolSeen 修订号记忆化 | 退役 | R-id | pool_vm_filters_races_and_flags_duo_doubt（缓存键） |
| `bgReviewFixes-2e6f1acf9f0d` | B-13：bgLiveSimBlockReason 与 bgVM 同口径（duo / trinket / 非战棋） | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-2e879d4b2228` | B-15：bgMinionCombat 在实体进墓地 / 移出游戏时释放；软上限修剪保留活动实体 | 退役 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `bgReviewFixes-502b6767617d` | B-13：bgLiveSimBlockReason 与 bgVM 同口径（duo / trinket / 非战棋） | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-53ed91b8a8ae` | B-11：pro 结果回调抛错不再是未处理 rejection，仍落 basic 回退结果 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-5818cd65c442` | B-13：bgLiveSimBlockReason 与 bgVM 同口径（duo / trinket / 非战棋） | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-5ca635cdc02b` | B-07：同 playerId 两条英雄条目时按 bgPlayerHero 权威映射取英雄与 HP | 退役 | R-id | lobby_heroes_one_row_per_player_id / combat_seat_minions_belong_to_next_opponent + real-bg-* |
| `bgReviewFixes-66264b9bc7c8` | B-02 / B-06：手动模拟 extras 按快照补齐且只认英雄一致；手牌只收随从 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-6abe089dc5a3` | B-12：bgVM 不再改写会话状态；深拷贝按源对象身份记忆化 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-8244403cdb15` | B-22：solo + 白名单异常 + 超级风怒 → 概率隐藏且原因为 mega-windfury | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-97c66ca492fb` | B-08：伤害上限上下文放宽——已知存活 ≥ 5 即可确定，partial 标注下界 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-9c3765c3ff98` | B-08：伤害上限上下文放宽——已知存活 ≥ 5 即可确定，partial 标注下界 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-ba4500d71221` | B-08：伤害上限上下文放宽——已知存活 ≥ 5 即可确定，partial 标注下界 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-c4fef0827cb5` | B 跨模块 1：mega-windfury 进 BgSession 联合类型，megaWindfuryBlockSeq 变通已删除 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgReviewFixes-d6d915799a97` | B-14：附魔反向索引增量维护——附着 / 离场 / 换宿主，与全表扫描一致 | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants |
| `bgReviewFixes-ec2f6df613da` | B-08：伤害上限上下文放宽——已知存活 ≥ 5 即可确定，partial 标注下界 | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgSimCapture-24a8daeef934` | tracker: 快照携带 techLevel（卡库）与 CLEAVE/MEGA_WINDFURY（战斗 tag） | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants（模拟部分退役） |
| `bgSimCapture-6c89dab80955` | tracker: BG combat snap carries atk/health/keywords + simResult | 改写 | R-id | opponent_board_cards_carry_combat_state_and_enchants（模拟部分退役） |
| `bgSimCapture-6e5fc78f0e2f` | tracker: showBgSim=false → no simResult percentages | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgSimCapture-86dcf6bc696a` | tracker: 首攻前独立战斗 tag / CHANGE_ENTITY 立即刷新实时对手快照 | 改写 | R-phase | opponent_board_cards_carry_combat_state_and_enchants |
| `bgSimExtras-1925c663b77e` | tracker: bgSimExtrasFor 组装英雄技能与手牌（卡库基础身材），缺数据返回 undefined | 退役 | R-sim | —（规格 §0.1 不移植战斗模拟，D-5 删除模拟残留） |
| `bgSimExtras-f728425ca084` | tracker: 战棋 HERO_POWER / BATTLEGROUND_QUEST_REWARD 从日志登记并透出 bgVM，离场清理 | 改写 | R-id | hero_power_and_quest_reward_are_owned_by_lobby_player |
| `bgStats-eacc328856a4` | 战棋局 onMatch 含 bgPlace/bgHeroCardId，前四记 WON | 退役 | R-id | real-bg-* 的 records.json + B3-11 单测 |
| `bgStats-f920905acfb5` | 战棋局名次>4 记 LOST | 退役 | R-id | real-bg-* 的 records.json + B3-11 单测 |
| `sessionMemory-11ff4bd72006` | T-23：随从池计数挂战棋会话——构筑局不写、跨局不累积 | 退役 | R-id | reset_after_game_clears_everything / pool_holding_counts_my_side_only |

### 历史 bless 的字段级复核（IR2-B-07，2026-09-24）

IR-G-01 的「raw 不放行修改过的可比对 JSON」只对新提交生效（见上文 CI 审计），下面 8 个提交当时靠
`raw power/real-bg-*/**` 或逐文件 raw 整份放行了 real-bg-\* 的 `vm.json` / `records.json`，从没有人逐字段
看过。本节按提交逐一补做字段级 diff（`git show <C>^` 对 `<C>`，数组按下标比公共前缀、多出 / 少掉的下标记
added / removed，同 IR2-B-08 之后的审计口径；`bg.heroes` 在身份重建的提交里整体换序，下标比对噪声大，按
字段类别汇总计数），并给出结论。**结论：全部是对应条目的合理连带，无需回修**；唯一一处记为「字段口径
瑕疵」（027c7f2 的 Duo `opp.handSize`：全屏悬浮层不可见，独立对手面板窗可见），另行立项，不在金标层回修。

| 提交 | 条目 | 被放行的文件 | 字段级变动（real-bg-\*） | 结论 |
| --- | --- | --- | --- | --- |
| `d1296ae` | B3-02 占位英雄不再当 Bob / 我方 | 6 份 vm.json、3 份 records.json | records：`bgHeroCardId` / `bgHeroName` 由 `TB_BaconShop_HERO_PH` / `BaconPHhero` 改为真实英雄（36393 → 穆克拉、duo → 堕落的乔治、139963 → 炎爆扣杀米尔豪斯），duo 另补 `bgLastCombat.myHero` / `myHealth`；vm：`bg.heroes[*]` 的英雄 / 名次 / 酒馆等级 / 升本 / `isMine` 按真实身份重排，`bg.shop` 在收尾于战斗 / 终局的 case 里清空，36393 与 duo 的 `bg.hpCurve[*].mine / .turn` 各 27 处改值（我方血线改跟真实英雄实体，不再跟占位英雄），`bgPool…remaining / seen` 各 1 处（商店识别换到真实 Bob 座位） | 合理连带：全部源于「我方 / Bob 身份不再落在占位英雄上」 |
| `027c7f2` | B3-01/03/04/05 身份、阶段、占用、Duo 组队 | 6 份 vm.json、3 份 records.json、3 份 events.jsonl（另退役 89 个合成 case） | `bg.hpCurve`：`turn` 改按 TURN 奇偶换算的回合、新增 `opp`（对手血量）、36393 / duo 的 `mine` 改值；`bg.myCombatBoard` 新增、`bg.shop`（shop case）补回、duo 新增 `bg.duoBoards`；records 新增 `bgLastCombat`（duo 删 `myHealth`、补 `opp` / `oppHealth` / `oppHero` / `oppTier`）；`bg.triplesNear`（combat case）按新的占用口径重算；**`counters.*` 与 `game.myTurn`**：`myCardsPlayedThisTurn` 2→0、`oppMinionsDiedThisTurn` 13/99/69→0/7/7、`myElementalsThisTurn` 2→0 且 `myElementalsLastTurn` 0→2、`mySpellsThisTurn` 3→0 且 `mySpellsLastTurn` 0→3、`myElementalStreak` 1→7、`game.myTurn` true→false；duo 的 **`opp.handSize` 0→9** | `counters.*` / `game.myTurn`：合理连带——修前战棋局认不出回合边界，「本回合」计数从开局累计到终局（`oppMinionsDiedThisTurn` 99 / 69 是整局阵亡数），也从不滚到「上回合」；027c7f2 改为按 GameEntity TURN 奇偶分商店 / 战斗阶段后，日志末尾都停在战斗阶段（偶数 TURN，不是我方回合），本回合计数归零或只剩这一场战斗的阵亡（7），商店阶段打出的元素 / 法术滚进「上回合」，元素连续回合数按回合正确累计到 7。全屏悬浮层在战棋模式下收起卡组 / 对手面板，独立面板窗同样由宿主收起，这些构筑计数不上屏。`opp.handSize`：Duo 日志只有两个 Player 实体（本地 2 与酒馆座位 10「Cerberus」），战棋下的 `resolve_opp_pid` 在候选只剩座位 10 时取它，9 张是座位 10 HAND 区的酒馆牌（Bob 的 8P 强化产生、Costs 0）；全屏悬浮层在战棋模式下隐藏对手面板与对手手牌标记层（`oppPanelHiddenForBg` / `oppHandMarkersShouldShow`），独立对手面板窗（`soloPanel = opp`）在战棋局同样由宿主整窗收起（`policy::extra_panel_should_show` 对 `Deck \| Opp` 在战棋下恒 `false`，`overlay::update_overlay_visibility` 随之收起窗口；2026-09-24 订正：此前「独立对手窗始终显示本面板、战棋局会露出座位 10 手牌数」的可见性结论与代码不符），**目前没有上屏出口**；但字段本身语义仍是错的（取到酒馆座位而非真正对手），登记为 NEW-core-data-02（P3）随下一波修，不在本次金标层回修 |
| `22d42b2` | B3-08 我的饰品只认 PLAY 区真饰品 | duo vm.json | `bg.myTrinkets` 与我方 `bg.heroes[*].trinkets`：67 条「小型饰品」槽位占位（`BG30_Trinket_1st`）删除、2 条改为选中的真实饰品（多彩罗盘 `BG30_MagicItem_426`），其余英雄补上 5 条真实饰品 | 合理连带（条目本意） |
| `dd76458` | B3-06 单人局随从池不列 Duo 专属随从 | 5 份单人 vm.json | `bgPool.tiers[*].minions`：删掉 Duo 专属随从（`BGDUO_*`）后下标整体前移——每份 208 处 `cardId` / `name`、212 处种族改动与末尾 28 条 removed 都是同一次前移；shop case 的 `remaining` / `seen` 随之换位 | 合理连带（条目本意） |
| `4de56c5` | B4-15 / D-16 Duo 放开随从池「余 n」 | duo vm.json | `bgPool.remainingDoubt`（"duo"）删除，302 个随从新增 `remaining` | 合理连带（条目本意） |
| `fa28792` | B3-11 Duo 以前二为胜 | duo records.json | `result` WON→LOST（Duo 第 4 名） | 合理连带（条目本意） |
| `c5edb29` | F1-07 饰品 / 黑暗赠礼选择记进战绩 | duo records.json | 新增 `bgOfferPicks` | 合理连带（条目本意） |
| `774b0ad` | IR-B-01 Duo 升本不随每场战斗重复 | duo vm.json、records.json | 我方 `bg.heroes[*].techLevel` 0→4、`tierUps` 去掉 9 条重复并修正 3 条的回合 / 等级；records 新增 `bgLastCombat.myTier` | 合理连带（条目本意） |

复核用的脚本只读 git 对象（`git show <C>^:<file>` / `git show <C>:<file>`）做逐路径求差，不跑任何实现；
结论依据是提交说明与复核时（2026-09-24）的实现（`crates/hm-core/src/tracker/mod.rs` 的 `resolve_opp_pid`、
`crates/hm-core/src/tracker/constructed.rs` 的 `on_counts`、渲染层 `overlayConstructed/opp.ts`；TS 悬浮层已随 r15 删除，对手面板现在是 `crates/hm-ui/src/overlay/opp/`）。

## Power case 是怎么收集来的

TS 主进程归档前，既有约 1.5 万行引擎测试用原 TS `src/main/test/fixtures/powerLog.ts`（`git show dab45be:src/main/test/fixtures/powerLog.ts`）的 DSL 就地拼行，
`feedPower(` 有近 700 处调用点，没有任何集中的 case 表。因此当时用**录制钩子**而不是手抄：

1. 原 TS `src/main/tools/goldenRecord.ts`（`git show dab45be:src/main/tools/goldenRecord.ts`）被 `node --import` 预载进 `node --test` 的每个子进程；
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
- `meta.cardsDb = "snapshot"`：该用例没注入卡库，重放用固定历史快照
  `cards/cards-snapshot-255026.json.gz`（`hm_golden::replay_snapshot()`，不联网、不随随包卡库更新）
  建的生产卡库 `hm_data::cards::CardsDb`（`cards_fixture::replay_production_db()`，进程内只建一次，按宿主口径预热
  奥秘池；`ce1f5c3b` 起，此前用夹具卡库），建库时叠加 `hm-data` 机制补充表里该 build 的条目；现行 build / 卡数 / SHA-256 以 `MANIFEST.cardsSnapshot`
  为准。`meta.cardsSnapshotBuild` 记重放实际用的 build（255026；初版导出时误记为 251952，
  2026-11-06 改正），没有代码读取，与 `MANIFEST.cardsSnapshot.build` 一致；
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

交叉校验当年见原 TS `src/main/test/goldenSelfCheck.test.ts`（`git show dab45be:src/main/test/goldenSelfCheck.test.ts`；随机抽 20 个 power case 重放并断言与
落盘一致，且同一 case 连续重放两次字节相同）；该测试随 TS 主进程一起归档，现由 Rust 侧的金标 bless / 审计流程（R7）承担同等作用。

## 初版导出（TS，2026-09-19）

（历史统计，不随夹具更新；现行计数见 `MANIFEST.json`。）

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
理由记在提交信息里（当时同时登记在改进计划的状态表，该文档 2026-10-11 已删除，删除前最后一版 `0130d221`）。

## 口径修正后「附带归零」的计数器（IR-A-05 登记）

口径修正把期望 bless 成 0 时，要么改夹具输入让它继续表达原意，要么在这里登记。

| bless 提交 | case | 归零的字段 | 结论 |
| --- | --- | --- | --- |
| 4bbcc1b（零件改判 `STARSHIP_PIECE`） | `counters-890dadc5a7dd`（「奥秘打出 / 神圣法术 / 场上星舰零件」） | `counters.myStarshipPieces` 1 → 0 | **已修夹具**（IR-A-05）：`cards.json` 的 `SC_403a` 改挂 `STARSHIP_PIECE`，期望回到 1；`tests/golden.rs::watched_counters_keep_a_positive_golden_case` 锁住「至少一份非零」 |
| c7061e2（HAND→PLAY 只在 `being_played` 时计打出，CR-47） | `counters-a199960cf6eb`、`deckExtras-82677a7987bb`、`reconnectSnapshot-6fa2cbf50ea9`、`powerLog-ea0e2510110e`、`bgPool-c07e23addd77` 等 10 份 | `counters.ceaseless`、`myNotInDeck`、`mySpellsPlayed` / `mySpellSchools`、`myTribes` | **原测试意图未丢**：这几份用例名测的是场攻、获得牌洗回、L2 重连、快照重放、战棋池，归零的是无 PLAY 块的合成 HAND→PLAY 顺带算出的计数器，不是它们要护的字段；这些计数器的正向断言在 `hm-core/tests/constructed_fixes.rs::cr47_*` 与其它带 PLAY 块的 case 里 |
| LOG-10（受到伤害只认 `Meta=DAMAGE`） | `counters-1948f52cb777`、`counters-1d69cc4a792c`、`counters-bdf6a81e2988`、`reconnectSnapshot-9ecbf1955cd7` | `counters.myDamageOnTurn` 5 / 9 / 9 / 3 → 0 | **原测试意图未丢**：前三份测英雄血甲显示（HEALTH / DAMAGE / ARMOR、换英雄、手牌英雄牌不盖场上英雄），第四份测离开对局后快照作废；英雄 `DAMAGE` 在这里只是设定血量，没有伤害元数据。测「受到伤害」的 12 份已在 `DAMAGE` 增量前补 `Meta=DAMAGE`：`myDamageOnTurn` / `oppDamageOnTurn` 的正向断言在 `counters-9855b4ba9cb4`，奥秘伤害维度在 `secretPools-e7323bf32b40` 与 6 份 `secretsUi-*`，伤害事件归因在 4 份 `powerLog-*` |
