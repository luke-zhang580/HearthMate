# Rust 版装配快照（波次 2 合入，2026-09-20）

> **归档，只读。** 原 `docs/rust/02-装配现状与出包.md` §1“装配现状”在 2026-11-07 文档清理（P8）移出前的原文，正文未改。记录波次 2 合入时的规模与用例、金标通过率、`Tracker` 注入点表与端到端用例，文中“本次”指波次 2，数字与写法此后不再更新。现行门禁与用例数以 [`../ROADMAP.md`](../ROADMAP.md) §1 为准，`Tracker` 的注入件以 `crates/hm-app/src/engine.rs` 文首「注入件装配」为准，现行指针见 [rust/02](../rust/02-装配现状与出包.md) §1。

## 1. 装配现状

### 1.1 规模与用例（2026-09-20 快照）

> 下表是波次 2 合入时的一次性快照，此后不再滚动更新；当前门禁数字以 `../ROADMAP.md` §1 为准。

| crate | 职责 | 源码文件 | 源码行 | 测试行（`tests/`） | 用例数 |
| --- | --- | ---: | ---: | ---: | ---: |
| `hm-core` | 纯逻辑：日志解析 / 构筑状态机 / 规则表 / 战棋 / 卡组码 | 55 | 32 601 | 1 370 | 206 |
| `hm-data` | 存储与网络：卡库 / 战绩 / 竞技场 / 卡组库 / 云统计 / 卡图 | 50 | 27 853 | — | 358 |
| `hm-app` | Tauri 壳：窗口 / 悬浮层 / 托盘 / 热键 / 74 命令 / 引擎与存储装配 | 40 | 27 605 | 1 185 | 328 |
| `hm-memory` | 进程内内存读取 + `HmReader` 二进制 | 12 | 5 861 | — | 63 |
| `hm-golden` | 金标对拍脚手架 | 4 | 1 697 | 3 845 | 71 |
| **合计** | | **161** | **95 617** | **6 400** | **1 026** |

`cargo test --workspace --all-features`：**1 026 通过 / 0 失败 / 1 忽略**（2026-09-20）。
唯一忽略项是手动性能基准 `hm-golden::power_events::real_log_parse_benchmark`
（`cargo test -p hm-golden --release -- --ignored`）。

### 1.2 金标通过率

导出口径：`TZ=UTC`、`nowMs=1789819200000`、卡库快照 `zhCN build 251952`（36 022 张）。

| 域 | case 数 | 结果 |
| --- | ---: | --- |
| `power`（构筑 VM 全集，11 个 VM 键逐字段严格比对） | 421 | **421 / 421（100%）** |
| └ 其中战棋局（`bg != null`） | 107 | 全过；`bg` / `bgPool` 整键比对 |
| `rules/secrets`（DSL 条件 × ctx 矩阵） | 1 362 | 全过 |
| `rules/pools`（poolRules / drawPool / genPool / specialCounters） | 580 | 全过 |
| `deckstring`（向量 + 随机合法 + 非法） | 226 | 全过 |
| `cards`（随包快照确定性抽样） | 50 | 全过 |
| `time` | 14 | 全过 |
| `cloud`（各端点解析） | 7 | 全过 |
| `matches`（WAL v2 + 归档 + 双向互读） | 7 | 全过 |
| `arena` | 5 | 全过 |
| `counters` | 1 | 全过 |

`power` 域在波次 1 是「掩码外 413/413、掩码内 25/421」：规则表与战棋当时是 `NoRules` /
`NoBg` 空实现，依赖它们的字段从严格比对里剔除。W2-core 把接缝接上后**六处掩码与两个
免检桶全部撤除**。此前还剩 `BgVM.sim*` 一条**契约差异**（战斗模拟不移植，见 §3.1）两侧一起剔除；D-5（2026-09-23）删掉这些字段后已无任何剔除口径。

### 1.3 `Tracker` 的七个注入点（本次接线）

`hm-app::engine::Engine::new` 逐项装配，缺哪项退化成哪项的空实现：

| 注入点 | 接的东西 | 不接的后果 |
| --- | --- | --- |
| `with_rules` | `hm_core::rules::RuleSet::load(<随包 data/rules>)` | 奥秘不排除、协同不点亮、oracle 不识别、机制池全空 |
| `with_bg` | `hm_core::bg::BgOps::new()` | 战棋面板恒空、战棋局解析不出对手 |
| `with_decks` | `DecksBridge`（与 `Engine` 共享同一个 `DecksLogParser`） | 自动绑定卡组失效 |
| `with_deckstring` | `hm_core::tracker::deckstring_impl::HmDeckstring` | 卡组一张都绑不上 |
| `with_power_reset` | 宿主的 `PowerLogParser::reset` | 跨局实体 id 复用把上一局卡面带进新局 |
| `with_archetypes` | `stores::ArchetypeBridge`（`Stores::with_archetypes`） | `opp.archetype` 与核心卡清单整块缺失 |
| `with_now` / `local_day_start` / `log_anchor` / `quality` | `hm_data::clock` / 系统时区 / 锁外读好的 mtime / `QualityBridge` | 时间锚与思考计时失真、金卡标记缺失 |

另有两条不经 `Tracker`：

- **奥秘池预热**（`Engine::preheat_secret_pools`，卡库就绪与每次换快照各一次）。
  `hm_data` 的 `secrets_of_class`（trait）与 `secrets_of_class_ruled` **共用同一份缓存、
  键也相同**，区别只在同名多版本的取舍——trait 那条拿不到规则表只能「先到先得」。
  谁先跑谁的结果就被钉到换卡库为止，因此启动时先用带规则表的那条把 11 个职业 ×
  标准/狂野填上。
- **定时器归宿主**（`spawn_engine_timers`：`postGameTimer` / `detachTimer`）。

规则表读不到时按 `RuleSet` 的降级口径跑空表并逐份 `warn` 留痕；**不进 `hs.storeIssues`**
——那里的 `store` 是五档定枚举（matches/decks/quality/arena/settings），塞规则表会破坏
渲染层契约。

### 1.4 端到端

`crates/hm-app/tests/replay_e2e.rs`（7 个用例）走的是与实时轮询**完全相同**的那条路：

```
TailState::read_new → merge_lines_by_time → interleave_decks_into_batches
  → Engine::feed_batches → PowerLogParser → Tracker → Engine::state_snapshot → Stores
```

本次新增两个用例，专门钉住 W2-core 接线前后的差别：

- `rules_backed_counters_and_pools_fill_in`：真实竞技场夹具重放后，`NoRules` 下恒空的
  字段逐项对上 `vm.json`——`counters.myCorpses=7` / `oppCorpses=2` / `myMaxResources=10`
  （走 `playerCounterTags` 玩家标签表）与 `grave.pools.resurrect` count=7、三个卡名
  （走 `poolRules` 的 `poolKindOf`）；另两个池的 0 一并钉住。
- `battlegrounds_fixture_replays_into_bg_vm`：战棋 Duo 夹具
  `battlegrounds-d309b204a999` 经同一条路跑通，`bg.heroes` 四人、我方英雄与有效生命
  对得上、`duoBoards` 两侧都在；`simResult` 仍恒缺省。

起壳自检：`xvfb-run --smoke --replay <夹具>/input.log` 退出码 0（`SMOKE_OK`），
`REPLAY_STATE` 里 `deck` / `opp.archetype` / `counters` / `grave.pools` 均有真值。
