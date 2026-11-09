# hm-core 测试夹具

| 文件                                          | 内容                                                                                  | 谁读                                                            | 怎么更新                                                                                         |
| --------------------------------------------- | ------------------------------------------------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| `appstate.sample.json`                        | 契约往返用的 `AppState` 饱和样本                                                      | `tests/contract_roundtrip.rs`、hm-ui 若干单测（`include_str!`） | `cargo xtask gen-contract-fixture`                                                               |
| `reference-data-race.json`                    | `@firestone-hs/reference-data` 的 `Race` 枚举（`TAG_RACE` 整型 ↔ 种族名）             | `tests/bg_tribes_reference.rs`                                  | 见下文，手工刷新                                                                                 |
| `power-log/spellpower-minion-2026-11-01.log`  | 真实 Power.log 片段：对手法伤随从入场、离场（`CURRENT_SPELLPOWER_BASE` 1 → 0）        | `tests/spell_power_base.rs`                                     | 见下文「power-log 片段」                                                                         |
| `power-log/spellpower-double-2026-11-05.log`  | 真实 Power.log 片段：`SPELLPOWER_DOUBLE` 1 → 0                                        | `tests/spell_power_base.rs`、`src/log/power_tests.rs` 单测            | 见下文「power-log 片段」                                                                         |
| `power-log/damage-gauntlet-2026-11-05.log`    | 真实 Power.log 片段：英雄受击带 `Meta=DAMAGE`，随后护甲触发推高 `DAMAGE` 而没有元数据 | `tests/damage_meta_only.rs`                                     | 见下文「power-log 片段」                                                                         |
| `power-log/damage-alexstrasza-2026-11-01.log` | 真实 Power.log 片段：阿莱克丝塔萨把英雄生命设为 15，没有元数据                        | `tests/damage_meta_only.rs`                                     | 见下文「power-log 片段」                                                                         |
| `power-log/armor-absorb-2026-11-01.log`       | 真实 Power.log 片段：英雄护甲全吸收、部分吸收，随从受击；法术指向随从                 | `tests/armor_absorbed.rs`、`src/log/power_tests.rs` 单测              | 见下文「power-log 片段」                                                                         |
| `power-log/armor-reconnect-2026-11-01.log`    | 真实 Power.log 片段：重连快照里护甲未知的英雄受伤；法术指向英雄                       | `tests/armor_absorbed.rs`、`src/log/power_tests.rs` 单测              | 见下文「power-log 片段」                                                                         |

表里 `appstate.sample.json` 一行只列了 hm-core 与 hm-ui 的单测（hm-ui 的 `crates/hm-ui/src/bridge.rs` 有一处用的是 `include_bytes!`）。
它另有三处读者：hm-contract 的 `tests/contract_paths.rs` 按路径读它，核对夹具覆盖契约的每一条字段路径；
hm-browser 的 `crates/hm-browser/src/smoke/scenarios.rs` 拿它当冒烟场景的底稿；hm-ui 测量包（feature `replay`）没有宿主时读
`samples/appstate.sample.json`，那是 trunk 按 `index.html` 从这里拷过去的副本。

## reference-data-race.json

**为什么有这份夹具**：战棋部落的 `TAG_RACE` 整型（`crates/hm-core/src/bg/tribes.rs` 的 `BG_TAG_RACE_INT`）是手写的，
必须与 Firestone 的 `@firestone-hs/reference-data` 里 `Race` 枚举逐值一致（B-17 / CR-16）。
这条对拍原先由 TS 用例 `src/test/bgTribes.test.ts`（`3240f9fa` 删除，
`git show 3240f9fa~1:src/test/bgTribes.test.ts` 可取）直接 import npm 包完成；仓库去 npm 之后包就没了，
于是把枚举原样固化在这里，由 Rust 用例读（`9520d4e7`，对应 r15 台账 G52 / G53；台账已移到项目外归档）。

**出处**：

- 包：`@firestone-hs/reference-data` **3.0.211**（与去 npm 前 `package.json` 钉的版本相同）；
- 文件：包内 `dist/enums/race.js`（tsc 编出的数字枚举，CRLF 行尾），sha256 记在夹具的 `source.sha256`；
- 包地址：`https://registry.npmjs.org/@firestone-hs/reference-data/-/reference-data-3.0.211.tgz`，
  去 npm 前（`3b299438` 删除之前）`package-lock.json` 记的 integrity 为
  `sha512-6uylO+T4gVLuaOOkFBnvGUSX9YTpMcDcVzC56InEYIgC5HuYp2m8aOtLrG+SpZvfUDT91RsXVGHa/adLfqg/LQ==`。

**许可与署名**：`@firestone-hs/reference-data` 以 MIT 许可证发布——这是包 `package.json` 的 `license`
字段所声明的；3.0.211 的 tarball 与上游仓库 `Zero-to-Heroes/hs-reference-data` 都**没有附** LICENSE 文件或
版权行（2026-11-07 查）。本夹具是该包 `dist/enums/race.js` 的原样固化，属 MIT 要求保留声明的"substantial
portion"，因此在此按发布方署名并附许可原文；它只用于测试对拍，不进安装包（根目录 `NOTICE` 第 5 节同口径）。

```text
MIT License

Copyright (c) Zero to Heroes (publisher of @firestone-hs/reference-data; the package carries no copyright line)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

**什么时候刷新**：游戏加了新的战棋部落（`BG_TRIBE_RACES` 要加名字），或 Firestone 发布了新的
reference-data、`Race` 枚举有变化时。**不会自动更新**：夹具不刷新，对拍就一直停在旧版本上。

**怎么刷新**（不需要 node；`<版本>` 换成要升到的版本号）：

```sh
mkdir -p /tmp/refdata && cd /tmp/refdata
curl -fsSLO https://registry.npmjs.org/@firestone-hs/reference-data/-/reference-data-<版本>.tgz
tar -xzf reference-data-<版本>.tgz          # 解出 package/
cd <仓库根>
HM_REFDATA_RACE_JS=/tmp/refdata/package/dist/enums/race.js \
  cargo test -p hm-core --test bg_tribes_reference refresh_fixture_from_race_js
cargo test -p hm-core --test bg_tribes_reference   # 不带变量整跑一遍
```

刷新器（同一测试文件里的 `refresh_fixture_from_race_js`）按 `race.js` 重写本夹具：版本取同包
`package/package.json`，另记 `race.js` 的 sha256；行形认不出时直接失败，不会写出半张表。之后：

1. 用 `git diff` 看枚举变了什么；
2. 新部落有了整型：补进 `crates/hm-core/src/bg/tribes.rs` 的 `BG_TAG_RACE_INT`，并从 `BG_TRIBES_WITHOUT_RACE_INT` 里删掉；
3. 去 npm 之前这一步是把仓库 `package.json` 钉的 reference-data 版本改成同一个，由用例
   `fixture_version_matches_the_pinned_npm_package` 比对两边；`3b299438` 删 npm 清单时这条用例一并删除，现在不用做。

夹具不要手改：`refresh_fixture_from_race_js` 会按刷新器的排版重渲染一遍，与仓库里的文件逐字节比对。

## power-log 片段

本机真实 `Power.log` 的片段，用来对拍解析器在真实行形上的行为。每份取自哪份日志的哪几行写在读它的测试文件的模块文档里。

**怎么截取**：

1. 只留 `GameState.DebugPrintPower()` 与 `GameState.DebugPrintGame()` 两种行。现有几份只测这两路；解析器另外还读
   `GameState.DebugPrintEntityChoices()` / `GameState.DebugPrintEntitiesChosen()`（发现与选择）和观战标记行，
   `PowerTaskList` 行只用来给待定的 `CREATE_GAME` 收口，要测这些行为的片段得把对应的行留下；
2. 开局整段保留：本局 `CREATE_GAME` 到 `PlayerName` 两行为止（现场开局补 0 依赖它）。客户端内重连的快照
   开局（GameEntity 的 `STEP` 已在对局中）不补 0，可以只留 GameEntity、两名玩家与用到的实体定义（整段
   `FULL_ENTITY` 带它的 `tag=` 行），其余实体定义删去，`DebugPrintGame` 行照留；删了哪些写在测试的模块文档里；
3. 其余只取包含关键事件的顶层块，从顶层 `BLOCK_START` 到配对的顶层 `BLOCK_END`，块内不删行；
4. 除下面的脱敏外，行内容与时间戳原样保留，行尾统一为 LF。

**怎么脱敏**：

- 战网名（`名字#数字`，出现在 `PlayerName=` 与 `Entity=` 里）按 PlayerID 换成 `PlayerOne#1001` / `PlayerTwo#1002`。对手的名字只出现在 `Entity=` 里，归到另一个 PlayerID；
- `GameAccountId=[hi=… lo=…]` 换成 `[hi=1 lo=1001]` / `[hi=1 lo=1002]`；
- 写完复查：除这两个名字外不得再有 `#数字`，`hi=` / `lo=` 只能是上面的值，不得有盘符路径、`AppData` / `Program Files`、IP、URL、邮箱；原名、原账号号码逐个全文搜索为零。

脱敏写法与 `fixtures/golden/power/real-arena-underground-2026-09-10` 一致；那份金标保留了 `PowerTaskList` 等其他行，
不按上面的截取规则。
