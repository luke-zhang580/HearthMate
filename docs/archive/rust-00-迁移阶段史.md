# HearthMate Rust 重构：架构定案与阶段计划

> **归档，只读。** 原 `docs/rust/00-架构与阶段.md` 在 2026-11 文档清理（P8）按现状重写前的全文，正文未改（相对链接按新位置调整）。迁移依据、TS → Rust 模块映射原表（§3）、阶段与波次（§4）与当时的共同约束（§5）都在这里；现行架构以 [rust/00](../rust/00-架构与阶段.md) 为准。

- 分支：2026-10-31 已合入 `master`（`31739c0d`）；重构期间在 `feat/rust-rewrite`（自 master @ 935f100 切出）。§2.2 的「主进程→渲染层事件」一行以宿主实际发射的通道为准，增删事件时手工同步（xtask 自 2026-11-06 起不再检查文档）。TypeScript 版曾在同一仓库内保留作金标来源与回归对照；**2026-09-22 已归档到分支 `archive/electron-ts`（建于 `dab45be`）并从主线删除 `src/main`**，`src/renderer` 与 `src/shared` 照原计划保留，测试树迁到 `src/test`。**2026-10-10（r15）起渲染层也全部是 Rust/WASM（`crates/hm-ui`）**：TS 主窗、TS 悬浮层、共享 TS、契约生成物 `src/shared/contract/*.ts`、TS 渲染层用例与整条 npm 构建链（`package.json`、`scripts/*.mjs`）均已删除，`src/renderer` 只剩 hm-ui 构建时原样拷用的 `styles/`、`assets/`、`icons.svg`；前端构建只走 `cargo xtask build-ui [--dev]` → `cargo xtask stage-tauri` → `cargo xtask verify-bundle`（`verify-production-build` 的别名）。下文凡写「TS 侧 / TS 实现」的，一律指那条归档分支。
- 目标平台：Windows x64（与现状一致）。Linux 只作开发与测试宿主，所有 Win32 调用放在 `#[cfg(windows)]` 后面并提供 Linux 占位实现，保证 `cargo test` 在 Linux 全绿。
- 依据：2026-09-19 的全量代码审阅与 Rust 可行性评估 §8（路线 A：Tauri v2 + 保留前端）。该文档 2026-09-20 并入 `REVIEW.md`，`REVIEW.md` 又于 2026-10-11 整并进 [`../ROADMAP.md`](../ROADMAP.md) 后删除，原文见 git 历史。

## 0. 用户已定案的取舍

1. **战棋战斗模拟不支持**：不移植 `bgSim*` / `bgBestPos` / `bgManualSim` / `bgSimSanitize` / `bgSimPro.worker`，不引入 Node / V8 / QuickJS 等任何 JS 运行时。2026-09-23 D-5 起连占位也不留：`BgVM.sim*` 契约、`showBgSim` 设置（读旧文件时丢弃，`settings.rs` 的 `RETIRED_SETTING_KEYS`）、`simulate-bg-battle` 命令与悬浮层「? 暂不支持」占位行全部删除（此前命令固定返回 `{ ok: false, error: 'unsupported' }`、`simUnsupportedReason` 恒为 `'unsupported'`）。战棋**对局追踪**（英雄 / 血量 / 护甲 / 等级 / 名次 / 下个对手 / 历次阵容 / 随从池 / 英雄选择候选 / 榜单 MMR）照常移植。
2. 前端（`src/renderer`、`src/shared` 的纯逻辑）原样保留，只替换 `window.api` 桥。（r15 起已不成立：两窗改写为 hm-ui，TS 渲染层删除，见文首。）
3. 用户数据目录与文件格式**向后兼容**：settings.json、matches.json + .wal + archive、arena.json、decklib、quality.json、cards-*-v6.json、云缓存信封、card-sets、data/rules 全部沿用现有格式；Windows 上继续使用 Electron 的 userData 路径（`%APPDATA%\HearthMate`），老用户升级零迁移。（2026-11-06 起不再成立：ROADMAP §4 D14 决定彻底移除旧格式兼容、只读当前格式；首批 E-7 `31d459c1` 已删竞技场 / 品质 / 卡库缓存的旧格式读取，明文 token 改为只删不读，其余随后续批次。）

## 1. Crate 划分与依赖方向

2026-10-18 当前运行结构：`EngineHost` 的专用线程拥有对局引擎，通过有界命令队列和不可变快照对外通信；`SettingsState` 与 `ShellState` 分别持有设置和窗口状态。`hm-data::arena::service::ArenaService` 拥有竞技场领域状态与持久化，`hm-data::cards::service::CardsService` 拥有工作卡库、加载闸、下载进度、追版本节流与发布快照。卡库的内容提交和 `(revision, Arc<CardsDb>)` 发布在同一段服务锁内完成；状态变化及 304 不重建内容快照，标准合法性事实改变也会推进发布。

`hm-data::cloud::runtime::CloudService` 拥有云配置、请求身份、构筑补刷、退避、统计与 meta；取数使用工作副本，锁外执行网络/缓存 IO，核对代际和构筑身份后一次提交并发布。统计大表和 meta 以 `Arc` 共享，同一帧的云表、查表面与竞技场评分使用同一快照。竞技场、卡库和云服务内部锁不回调宿主锁；宿主 `Stores` 负责调度和跨领域派生。`MatchService` 统一拥有工作库、重试/补录、清除代次、问题与轻量发布快照；分页、导出、备份和恢复事务留在阻塞入口，热帧只读发布面。清除经引擎命令与持久化 FIFO 排序，清除前备份和实际清除共用事务边界；归档导出绑定句柄与长度。卡组库另发布仅含 revision、issues、id/code 的读面，主帧不等其 WAL 写盘锁。

```
crates/
  hm-contract/  两端共享的契约类型与设置元数据，不持有运行状态
  hm-core/      纯逻辑，无 IO：日志解析、对局状态机（构筑 + 战棋追踪）、规则表、卡组码、对局 VM 投影、时间锚
  hm-data/      数据领域：卡库、云统计、战绩 / 竞技场 / 卡组库 / 品质存储及其展示投影、原型库、meta、卡图缓存、原子写、受限 fetch
  hm-domain/    宿主业务规则层（r15 WP-2C 自 hm-app 下沉）：悬浮层策略 / 设置规则 / 状态页与首启引导 VM / IPC 入参校验，无 IO、不依赖 hm-data / hm-memory，不得被 hm-ui 依赖（见 §3.1）
  hm-memory/    由 sidecar-rs 迁入：Mono 内存读取 + 窗口跟踪；同时提供 lib（进程内线程使用）与 bin（HmReader.exe，协议 v2 不变）
  hm-app/       Tauri v2 壳：窗口 / 悬浮层 / 托盘 / 热键 / 自启 / 剪贴板 / 设置 / IPC 命令 / 状态广播 / 日志 / 诊断 / 集成（OBS / Twitch / HTTP 覆盖页）/ 更新检查
  hm-golden/    金标对拍测试（dev-only）：读 fixtures/golden/**，跑 hm-core / hm-data，与 TS 产物逐字段比对
```

展示投影随其领域归属：对局实体与计数器由 hm-core 产生；持久化记录、云数据与竞技场评分由 hm-data 产生；
设置、首启与状态诊断由 hm-domain 产生。hm-app 负责取一致快照、调用这些投影并发布契约，避免复制领域算法。
竞技场已由 `hm-data::arena::view::ArenaViewBuilder` 直接产出 `ArenaRunRow`，缓存至 IPC 保持类型，
不再经过 JSON 插键和二次解析。卡组战绩、重逢战绩和战棋云统计等查表投影已归入 `hm-data::state_view`，宿主只传一致快照。
悬浮层热帧的 `counters` 仅含血量胶囊读取的两个法力上限；完整查询保留全字段，计数徽章另用专属 VM。
剩余的系统句柄状态投影及 `ArenaStore` 候选存储迁移见路线图 IR2-A-07。

依赖方向：`hm-app → hm-data → hm-core`；`hm-app → hm-domain → hm-core`（r15 起）；`hm-app → hm-memory`；`hm-core` 不依赖任何 IO crate（`serde`、`regex`、`indexmap`、`thiserror`，以及 `icu_collator`/`icu_locale_core`——卡名序进 VM，须与 Node `Intl.Collator('zh-Hans-CN')` 逐字对齐，ICU4X 为纯 Rust 无 IO；`RuleSet::load` 是唯一的 `std::fs` 用点，另有无 IO 的 `from_texts`）。`hm-core` 对卡库的需求通过 trait `CardsDb`（`get / get_by_alias / get_by_dbf / related_groups_of / secrets_of_class / collectible_pool / class_of / is_dark_gift / pool_looks_like_dark_gifts / special_pool_key / is_standard_set / bg_minions_by_tier`，另有默认实现 `name_of / bg_card / bg_card_by_alias`）抽象，由 `hm-data` 实现（`hm_data::cards::db::CardsDb`）。波次 1 合并后的两处定案：(1) 索引里存的就是 `hm_core::cards_db::CardData`（trait 返回 `&CardData`），磁盘 / 网络形态单列 `hm_data::cards::CardDataWire`，转换只在建索引时发生；(2) `collectible_pool(format)` 仍是阶段 0 的骨架签名，带 `GenPoolFilter` 的真实现是 `CardsDb::collectible_pool_filtered`（已接 `hm_core::rules::gen_pool::card_matches_gen_pool`），奥秘池的规则加权是 `CardsDb::secrets_of_class_ruled`（已接 `RuleSet::secrets()`）——trait 签名的重整留到波次 2 装配时随调用点一起做。

Workspace 根 `Cargo.toml` 统一版本；`rust-toolchain.toml` 钉 stable；`deny(unsafe_code)` 于 hm-core / hm-data / hm-golden，`unsafe` 只允许出现在 hm-memory 的 FFI 与 hm-app 的 Win32 调用处并逐处注释理由。

## 2. 契约（所有 crate 必须遵守）

### 2.1 序列化契约：Rust 类型为单源，TS 由 ts-rs 生成（D-1）

2026-09-23 D-1 推翻旧稿「`src/shared/types.ts` 是唯一契约」：**唯一契约是 `crates/hm-contract/src/types.rs`**
（与 `ipc.rs` 一起于 2026-09-24 从 hm-core 抽成纯类型 crate `hm-contract`，只依赖 serde / serde_json / indexmap、
可编到 wasm32；`hm_core::types` / `hm_core::ipc` 全量重导出，旧路径照旧可用），
TS 类型由 ts-rs 生成、入库在 `src/shared/contract/*.ts`（按领域拆成 `cards` / `constructed` / `battlegrounds` /
`state` / `settings` / `records` 几份，外加汇总出口 `index.ts`），渲染层与 `src/shared` 一律从
`src/shared/contract/index.js` import。手写的 `src/shared/types.ts` 已删；渲染层私有的声明（宿主桥
`MainApi` / `OverlayApi`）留在 `src/renderer/src/types.d.ts`，那里只许写指向生成物的 `import()` 别名，不许手写同名契约类型。

> **r15 现状**：TS 渲染层删除后，`src/shared/contract/*.ts`、`vectors.ts`、`types.d.ts` 与读它们的 TS 用例都已不在；
> `tests/ts_contract.rs` 只剩不读写文件的内存渲染用例（`HM_TS_BLESS` 门禁与对拍向量已删，`ts-export` feature 去留待定），
> hm-ui 直接用 `hm-contract` 的 Rust 类型。下面三条是 r15 之前的口径。

- 生成与门禁：`crates/hm-app/tests/ts_contract.rs` 在内存里重新渲染、与仓库文件逐字节比对，没重新生成就红；
  重新生成用 `HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract`，随 Rust 改动一起提交。它随
  `cargo test --workspace` 跑，不需要单独的 CI 步骤。
- Rust 测试不读手写 TS（2026-09-24，WASM 重写批 0）：需要与 TS 对拍的 Rust 单源登记表（计数器 id 表、出厂模块开关、
  IPC 入参名、契约类型名）由 `ts_contract.rs` 写进 `src/shared/contract/vectors.ts`，TS 用例
  （`src/test/contractVectors.test.ts`、`tauriBridge.test.ts`）读生成物比对；删掉 TS 源码不会让 `cargo test` panic。
- 渲染口径：ts-rs 原样输出之外只做三件事——`i64` 的 `bigint` 改写成 `number`；`IndexMap<K, V>` 的
  `{ [key in K]?: V }` 改写成 `Record<K, V>`；按依赖补 `import type`。
- Rust 侧写法：`#[derive(Serialize, Deserialize)] #[serde(rename_all = "camelCase")]`（`contract!` 宏）；可选字段
  `Option<T>` + `#[serde(skip_serializing_if = "Option::is_none")]`，生成物里是 `f?: T`；真正序列化出 `null` 的字段
  标 `#[cfg_attr(feature = "ts-export", ts(optional = false))]`，生成物里是 `f: T | null`；只给 Rust 内部用、不该上线的
  字段标 `#[serde(skip)]`（ts-rs 一并跳过，C2-09）。字面量联合用 `enum` + 逐个 `rename`。
- 数字：TS `number` 一律 `f64` 除非是整数计数（用 `i64`），金标比对时 `1` 与 `1.0` 视为相等。
- 运行期契约测试（`production_hs_covers_every_ts_field` 等）对照的是 Rust 真源字段表（`test_support::contract_fields`，
  从 serde 派生的字段名表反射；r15 起不再读生成物）：类型对、实际发出的键不对（手拼漏键、`serde(skip)` 错放）只有对着
  真实帧才照得出。并存期另有对拍用例锁「Rust 字段表 = 生成物顶层字段」，随删 TS 一并删除。
- 渲染层运行期还要用的有序常量（计数器 id 表 `SPECIAL_COUNTER_IDS`、`ARENA_CLASS_CONTEXTS`、`TRACKED_MECHANICS`）
  留在 `src/shared/*.ts`，类型从生成物 re-export，并与生成的联合类型编译期双向对拍（C1-11）。

### 2.2 事件与命令

- 命令名 = IPC 通道名（kebab-case；波次 2 移植时 49 个，1H 加到 59 个，D-5 删 `simulate-bg-battle` 后 58 个，之后又加到现在的 68 个——以 `IPC_COMMANDS` 的数组长度为准，清单单源在 `crates/hm-app/src/ipc/commands.rs`），一一对应 `#[tauri::command]`；前端 shim 把 `invoke(channel, args)` 直接映射。角色控制：按窗口 label（`main` / `overlay` / `panel-deck|opp|bg|arena`）实现 `ipcSchema.ts` 里的 `MAIN_ONLY / OVERLAY_WINDOWS / ALL_WINDOWS` 三档；入参校验逐条移植 `ipcSchema.ts` 的 parse*，返回值形状同 `ipcOk / ipcInvalid / ipcCanceled / ipcWrite / ipcUnavailable / ipcSavedPath / ipcCaughtError(错误码)`，D-1 / S7 起由 `hm_core::ipc` 的契约类型构造（生成到 `src/shared/contract/ipc.ts`）。
- 主进程→渲染层事件：`state`（热帧）、`state-shard`（settings / metaStats / metaStatsSources / metaStatsSample / cloud / bgPool，按引用变更才发——Rust 侧按 revision 判变，AR-06）、`i18n`、`overlay-notify`、`focus-main`、`clipboard-deck`、`overlay-hotkey`、`overlay-peek`（D-12：Alt 临时交互的进出，只发悬浮层；退出时 webview 已收不到鼠标事件，弹层只能靠它收起），共 8 条。
  - **状态三流改走每窗 Channel**（WASM 批 0 ②，w0-channel）：渲染层先经 `subscribe-state-stream` 交上一条 `tauri::ipc::Channel`（宿主按窗口 label 记一条，`hm-app::state::FrameChannels`），`state` / `state-shard` / `i18n` 与 `renderer-ready` 补发都写进这扇窗自己的 Channel——**原始字节**：1 字节流标签（`i` / `h` / `s`）+ 与事件载荷逐字节相同的 JSON（`hm_contract::ipc::{StreamKind, encode_stream_message, decode_stream_message}`，格式版本 `STATE_STREAM_FORMAT = 1`），渲染层自己解析（TS 桥 `JSON.parse`；hm-ui 在 wasm 里 `serde_json::from_slice`）。订阅了 Channel 的窗口不挂这三个事件的监听，tauri 只在有 JS 监听的 webview 里 eval 事件载荷，于是「每个 webview 都 eval 全部状态载荷」消除。**回落**：没订阅的窗口（替身宿主没有 `core.Channel`、订阅被拒 / 回包不认识）照旧走下面的事件路径，事件清单不变。窗口销毁 / 页面开始重载 / 写失败时宿主摘掉那扇窗的 Channel，新页面重新订阅。
  - **状态三流全局投递一次**（D-4，2026-09-23 放行，C1-03）：tauri 2.11 对每个有该事件 JS 监听的 webview 各 `eval` 一次载荷，定向 `emit_to` 也不例外（不匹配的窗口照样解析、只是不回调），逐窗定向即 K² 次解析。所以常规广播是 `emit_str` 全局一次：热帧内容变了才发、分片只发 revision 变了的、字典换语言才发，水位全局一份（`hm-app::state::Broadcaster`），**不再按窗口记账**。每扇窗的首帧由 `get-state`（完整快照）+ `renderer-ready` 定向补发兜住；数据面在广播锁内采（C1-13），「seq 顺序 = 构建顺序 = 投递顺序」。
  - 其余事件（`overlay-notify` / `focus-main` / `clipboard-deck` / `overlay-hotkey` / `overlay-peek`）与 `renderer-ready` 补发经 `emit_to(EventTarget::webview_window(label))` 定向。前端 `listen` 一律带本窗口目标（AR-04；Any 监听器会吃掉所有定向事件），全局事件对带目标的监听器照样命中。
  - `seq` 单调递增，preload 的合并语义（`preload.ts:14-55`）在 shim 中复现。
- 字符串资源：`locales/*.json` 由 Rust 读并随 `i18n` 事件下发（与现状一致）。

### 2.3 金标对拍（hm-golden）

TS 侧新增工具 `npm run dump-golden`（`archive/electron-ts:src/main/tools/dumpGolden.ts`）把现有合成 DSL 夹具与真实日志跑一遍，输出到 `fixtures/golden/`：

```
fixtures/golden/
  power/<case>/input.log          合成或真实 Power.log 片段（CRLF 保留）
  power/<case>/events.jsonl       PowerLogParser 逐事件输出（canonical JSON：键排序、-0→0、无多余空白）
  power/<case>/vm.json            喂完全部行后的 { game, deck, opp, secrets, grave, board, counters, effects, discover, bg, bgPool } VM 快照
  power/<case>/meta.json          { source: 'synthetic'|'real', testFile, testName, locale, cardsSnapshot: 'zhCN' }
  deckstring/*.json               { code, decoded } 向量（含非法码 → error）
  rules/secrets.json              每条 DSL 条件在一组构造 ctx 上的判定表
  cloud/<endpoint>/{input.gz.json, parsed.json}   cloudParse 解析结果
  matches/<case>/{wal.jsonl, snapshot.json, expected.json}
  arena/<case>/{Arena.log, Decks.log, runs.json}
```

`hm-golden` 对每个 case 断言 canonical JSON 相等；允许的差异只有浮点末位（`abs < 1e-9`）。**先出金标再写实现**；金标本身用 TS 现有测试的期望做交叉校验（同一夹具在 TS 测试里断言过的字段，dump 出来必须相同）。

#### TS 归档之后：金标是 Rust 的回归快照，schema 变更走 bless

**2026-09-22 起这已是现状**：`src/main` 归档删除，`npm run dump-golden` 不复存在，金标从「另一份实现的产出」变成
**Rust 自己的回归快照**：它还能挡住无意的行为漂移，但不再能交叉校验新字段。
因此契约加字段（如 `DeckVM.hand`）时唯一的做法是把当前 Rust 产出写回去——

```bash
HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm -j2  # 重写 vm.json
cargo xtask golden-diff deck.hand                     # 核对 diff 路径
cargo test -p hm-golden --test tracker_vm -j2                    # 重写后必须全绿
```

三条约束，缺一条 bless 就会把回归掩盖掉：

1. **写回用 canonical JSON**（`hm_golden::canonical_json_file`：键按 UTF-16 码元序、
   `-0` → `0`、整数不写小数尾、末尾一个换行），与当初 `archive/electron-ts:src/main/tools/canonicalJson.ts`
   逐字节同口径。排版口径一变，421 份文件会整体"变动"，diff 也就没得看了。
2. **`bg` 整棵照写**。此前 `sim*` 是契约差异（比对时两侧一起剔除、bless 时保留金标原值）；
   D-5 删掉这些字段并把金标同步 bless 掉之后，`bg` 与其余各键一样没有特判。
3. **必须核对 diff 的路径**。`vm.json` 是单行文件，`git diff` 只会说"这一行变了"；
   `cargo xtask golden-diff`（`xtask/src/tasks/golden_diff.rs`；JS 版 `golden-diff-check.mjs` 已随 r15 去 npm 删除）把 HEAD 版与工作区版都解析成 JSON 逐路径求差，
   只放行「在指定路径上新增子树」，其余任何增 / 删 / 改一律失败。
   变动份数与核对结论要写进提交信息。

bless 不进 CI：它跳过比对、直接改工作区，收不收由人看 diff 决定。

### 2.4 平台与运行时

- Win32：`windows-sys`；每个 `unsafe` 块一行注释写清前置条件。Linux 占位实现返回「不可用」而非 panic。
- 异步运行时：`tokio`（多线程），日志 `tracing` + 滚动文件（沿用 `logs/` 目录与 2 MB × 5 口径）；`console.*` 语义映射到 `tracing::{info,warn,error}`。
- 错误：`thiserror`，运行期路径不 `unwrap`；文件损坏走既有 `.corrupt-<ts>` 备份 + 重置口径。
- 网络：`reqwest`（rustls，进程级默认加密实现 `aws-lc-rs` 由 `tls::install_process_crypto_provider` 在 `run()` 启动时统一安装一次，IR2-J-07），复现 `fetchSafe` 的重定向白名单 / 5 跳 / 体积上限 / 超时；「跟随系统」代理在 Windows 上经 WinHTTP 逐地址解析自动检测（WPAD）→ 设置脚本（PAC）→ 固定代理 → 直连（IR2-D-02，`hm-data::net::system_proxy`，按 scheme+host 缓存 5 分钟）；`HTTP(S)_PROXY` 环境变量优先于系统代理；另有手动 `proxyUrl`。
- 悬浮层：`transparent + decorations(false) + always_on_top + skip_taskbar + focusable(false) + focused(false)`（`focusable(false)` 在 Windows 上即 `WS_EX_NOACTIVATE`，点击不激活；`focused(false)` 让每次 `show()` 都走 `SW_SHOWNOACTIVATE`；`CloseRequested` 一律 `prevent_close`，IR2-J-02）；独立面板窗 `focused(false)`、保持可聚焦（显示不抢前台，用户点它照常收键盘，IR2-J-03）；穿透用 Rust 侧 `GetCursorPos` 60 fps 轮询 + 前端上报的面板矩形（`overlay-set-ignore` 命令改为上报「可交互矩形列表」）做命中测试后 `set_ignore_cursor_events`；跟窗 / 前台 / 最小化直接用 `hm-memory::window`（不再需要侧车进程做这件事）。

## 3. 模块映射（TS → Rust）

| TS | Rust | 有效行 | 备注 |
| --- | --- | --- | --- |
| hs/powerLog, hs/logTime, hs/decksLog, hs/arenaLog, hs/loadingScreen | hm-core::log::{power, time, decks, arena, loading} | ≈3.0k | 逐行正则 + 实体 Map；PowerEvent 为 `#[serde(tag="type")]` 枚举 |
| hs/logWatcher | hm-core::log::tail（纯算法：跨文件归并、反扫、分块）+ hm-app::watcher（fs 轮询） | 1.3k | IO 与算法分离 |
| gameSession, trackerCs, trackerDeck/Opp/Match/Reconnect/Views/Model/Counters/Secrets/Pools/Related, tracker | hm-core::tracker::{session, constructed, deck, opp, match_, reconnect, views, model, counters, secrets, pools, related, mod} | ≈8.4k | `ConstructedSession` 保持字段名；重连快照一份白名单 |
| hs/ruleData, secrets, poolRules, specialCounters, outFinder, handPools, oracles, deckAffect, ruleMeta | hm-core::rules | ≈2.6k + JSON | 直接读 `data/rules/*.json`；DSL 13 算子 |
| deckstring, cardMarkers, shared/counters, shared/cardId | hm-core::{deckstring, markers, counters, card_id} | 0.6k | |
| trackerBg（去模拟）, bgLeaderboard, bgHpCurve, shared/bgTribes, shared/bgView 纯函数 | hm-core::bg | ≈2.0k | `simUnsupportedReason='unsupported'` |
| cards, cardsSnapshot, cardSets, officialCards, relatedData, firestonePack/Extract, quality, deckAnalysis, deckLibrary, cardArtCache | hm-data::cards, hm-data::art | ≈3.5k | 内置快照 gz 随包；build 探测 |
| cloudStats, cloudParse, cloudEndpoints, cloudSlices, mainCloud 编排, metaStats, archetypes, archetypesRefresh, arenaPickScore | hm-data::cloud, hm-data::meta, hm-data::archetypes | ≈4.4k | 12h 信封缓存、端点覆盖文件 |
| stats, matchRecord, matchesClear, pendingMatches, arenaStore/Runs/Repair/Season/Live/DeckSync, shared/matches, shared/arena | hm-data::matches, hm-data::arena | ≈3.6k | WAL v1 内容摘要检查点（RR-01；旧 v2 歧义拒写）、归档索引、按开局码绑定轮次 |
| fsSafe, fetchSafe, settings, settingsSchema, settingsMigrate, shared/settingsMeta（schema 部分） | hm-data::fs, hm-data::net, hm-app::settings | ≈1.2k | 原子写 + fsync 档位；合并写；**r15 起** schema / 规整 / 迁移 / 脱敏 / 默认值下沉 `hm-domain::settings_rules`，hm-app 只留落盘、密钥后端与 `SettingsStore` |
| memoryReader + sidecar-rs | hm-memory（lib + bin） | 3.0k Rust 已有 | 进程内线程读取；bin 保留给外部工具 |
| main, mainBoot/_, mainContext, mainState, mainWindows, mainShell, mainIpc_, ipcSchema, overlayPolicy, windowBounds, hsPath, logFile, stateShards, trayIcon, streamerMode | hm-app::{app, windows, overlay, tray, hotkeys, ipc, state, policy, logging, diagnostics} | ≈9k | 49 命令（移植时；现 68）；分片广播；**r15 起** policy、IPC 入参校验、主播脱敏、状态页 / 首启引导 VM 下沉 hm-domain（hm-app 原位留 `pub use` 垫片），WP-2C 新拆的模块见 §3.1 |
| obs, twitchBot, httpOverlay, mainIntegrations | hm-app::integrations::{obs(obws), twitch(twitch-irc), http(axum)} | ≈2k → ≈0.7k | 密钥用 `keyring`（DPAPI） |
| preload, preload-overlay | src/renderer/src/tauri/api.ts（shim；r15 删，现为 `crates/hm-ui/src/bridge.rs`） | 0.2k TS | 唯一前端改动点 |
| bgSim*, bgBestPos, bgManualSim, bgSimSanitize, bgSimPro.worker | **不移植** | — | 用户定案 |
| （包间接缝，无对应 TS 文件） | hm-core::{rules::provider, bg::tracker_bridge, tracker::{decks_impl, deckstring_impl}} | ≈0.5k | **W2-core 已接线**：波次 1 为并行留下的 trait 空实现换成真实现（`RulesProvider` 18 项 / `BgOps` 20 项 / `DecksSource` 5 项 / `DeckstringCodec` 2 项），`BgSession` 与四个战棋模型统一到 `hm-core::bg::session`，`clearAfterGame` 的 `power.reset()` 走 `Tracker::on_power_reset` 回调；`dynamicRelated` 六支补齐，`CardsDb::collectible_pool` 收口成 `(filter, format, klass) -> Vec<CardData>`。构筑 VM 金标去掩码后**全集 421/421** |
| overlayPolicy, settingsSchema / settingsMigrate / shared/settingsMeta（schema 部分）, ipcSchema, streamerMode, 主窗 `app.ts` 的状态页 / 首启引导 VM 组装 | hm-domain（14 个模块，见 §3.1） | ≈7.8k | **r15 WP-2C 自 hm-app 下沉**（外审 A1 / A2；方案估生产约 7.8k 行、测试约 5.5k 行，以下沉后实测为准）：宿主业务纯规则，不碰 IO / 线程 / Tauri；依赖只许 hm-contract / hm-core / serde / serde_json / indexmap / regex，不得被 hm-ui 依赖（xtask 用例锁住）；逐模块见 §3.1 |
| （WP-2C 自 app / stores / engine / memory / windows / watcher / ipc / integrations 拆出，无 TS 对位） | hm-app 新拆 10 个模块 + hs_path 扩会话目录 | — | bus / drain / store_tasks / engine_timers / arena_mem_deck / renderer_log_gate / window_handles / secrets / integration_error / deck_switch；解环用：服务层不再反向依赖 app / ipc / integrations；`cargo xtask mod-cycles` 只降不升；逐模块见 §3.1 |

### 3.1 WP-2C 新增的 crate 与模块（r15，外审 A1 / A2）

职责取自各文件的 `//!` 模块头；来源与分波以审阅归档 `impl/r15/WP-2C-PLAN.md` §2–§3 为准。hm-app 的层次自上而下为 L6 根（lib）→ L5 命令面（ipc、diagnostics）→ L4 装配（app）→ L3 服务 → L2.5 总线 → L2 运行核（context、engine_host、engine）→ L1 存储 → L0 基础设施 → L-1 外部 crate（hm-domain，其下 hm-core / hm-data / hm-memory / hm-contract），只许向下依赖。

| 模块 | 层 | 职责 | 来源（波次） |
| --- | --- | --- | --- |
| `hm_domain::policy` | L-1 | 悬浮层 / 剪贴板 / 窗口恢复的纯策略（`overlayPolicy.ts` 对位），hm-app 的 overlay / windows / clipboard 只喂事实、把结论作用到窗口 | hm-app `policy.rs`（W1 / P1-1；吃 `HsWindow` 原始快照的三个函数留 hm-app） |
| `hm_domain::labels` | L-1 | 窗口标签常量（主窗 / 悬浮层的 Tauri label） | hm-app `windows.rs`（W1 / P1-1） |
| `hm_domain::log_config_text` | L-1 | 炉石 `log.config` 的纯逻辑：行内修正、编码识别与按原编码回写的字节、「需要重启炉石」与「在跑却不出对局日志」的判定 | hm-app `log_config.rs`（W1 / P1-2；读盘 / 原子写留 hm-app） |
| `hm_domain::streamer` | L-1 | 主播模式脱敏，只替换广播出口的下发副本，不改底层数据 | hm-app `integrations/streamer.rs`（W1 / P1-3） |
| `hm_domain::settings_rules` | L-1 | 设置的 schema、规整、迁移、脱敏与默认值 | hm-app `settings.rs`（W2 / P2-1；落盘、密钥后端、`SettingsStore` 留 hm-app） |
| `hm_domain::text` | L-1 | 小型纯文本工具：Windows 盘符前缀、`file://` 解码、URL userinfo 定位、HTTP 覆盖页 token 判据 | hm-app `skin_presets.rs` / `logging.rs`（W2 / P2-1）、`integrations/http_overlay.rs`（W3 / P3-4） |
| `hm_domain::status` | L-1 | 主窗壳的宿主 VM（`AppState.status`）汇总入口 | hm-app `status.rs`（W3 / P3-1） |
| `hm_domain::status_input` | L-1 | 状态汇总的输入（`StatusInput` / `StatusFlags`）、设置读取口 `SettingsView` 与判定小函数 | 自 `status.rs` 拆出（W3 / P3-1），断开 status ↔ status_page ↔ onboarding |
| `hm_domain::status_page` | L-1 | 状态页整页的宿主 VM（`StatusVM.page`） | hm-app `status_page.rs`（W3 / P3-1；`from_settings` 改泛型 `S: SettingsView`） |
| `hm_domain::onboarding` | L-1 | 首启引导五步的宿主 VM（`StatusVM.onboarding`） | hm-app `onboarding.rs`（W3 / P3-1） |
| `hm_domain::ui_mode` | L-1 | 普通 / 专家模式的显示补丁与计数器表口径的转出 | 自 `onboarding.rs` 拆出（W3 / P3-1），断开 ui_schema → onboarding → status_page → ui_schema |
| `hm_domain::ipc_validate` | L-1 | IPC 入参校验器（`ipcSchema.ts` 的 `parse*` 一族）：渲染进程不可信，类型 / 长度 / 白名单在这里收口 | hm-app `ipc/validate.rs`（W3 / P3-3；调 `hm_data` 的那个函数留 hm-app） |
| `hm_domain::settings_ui_schema` | L-1 | 设置页的界面 schema（分组 / 控件 / 显隐条件） | hm-app `settings/ui_schema.rs` + `ui_schema_tests.rs`（W4 / P4-1；合入前为空壳） |
| `hm_domain::window_geometry` | L-1 | 窗口几何（悬浮层 / 独立面板的位置与尺寸推算） | hm-app `windows.rs`（W5 可选；现为空壳） |
| `hm_app::bus` | L2.5 总线 | 广播总线：定向投递、消息分发、每窗 Channel 摘除、建帧投递、80 ms 去抖广播、400 ms 设置合并写；不引用 app 与任何服务模块 | `app.rs`（W2 / P2-2，切法 B1） |
| `hm_app::drain` | L2.5 总线 | 引擎产出的单一持久化线程（AR-08）：取走 + 入队、FIFO 投递，保证跨批次落库顺序 | 既有模块；W2 / P2-2 从 `app.rs` 并入落库编排（`drain_engine` 等） |
| `hm_app::store_tasks` | L3 服务 | 存储层的 `AppHandle` 编排段：常驻后台任务（flush、卡库加载 / 补丁日追更、云统计、战棋榜等循环）与引擎卡库同步 | `stores.rs`（W2 / P2-4，切法 B5） |
| `hm_app::engine_timers` | L3 服务 | 引擎的常驻计时器 `spawn_engine_timers` 与每拍调的 `engine_timers_step` | `engine.rs`（W1 / P1-3，切法 B6） |
| `hm_app::deck_switch` | L3 服务 | 卡组切换服务（`switch_to_next_deck` 等），供 ipc 与 hotkeys 共用 | 自 `ipc/deck.rs` 抽出（W4 / P4-2，切法 B9；合入前为空壳） |
| `hm_app::arena_mem_deck` | L1 存储 | 竞技场内存卡组的挑选、帧统计与套用；经 `ArenaDeckStore` trait 取存储，不引用 stores | `memory.rs`（W1 / P1-4，切法 B5） |
| `hm_app::secrets` | L1 存储 | 密钥存储（safeStorage 编解码段 → `keyring`），只向下引用 L0 | `integrations/secrets.rs` 整文件 `git mv`（W2 / P2-3，切法 B8）；W3 / P3-4 切掉对 integrations 的出边 |
| `hm_app::hs_path` | L0 基础设施 | 炉石安装目录探测与进程存活判定；兼管会话日志目录 | 既有模块（`hsPath.ts` 对位）；W1 / P1-2（切法 B7）从 `watcher.rs` 搬入会话目录 |
| `hm_app::renderer_log_gate` | L0 基础设施 | 渲染层日志闸 `RendererLogGate` 与滑动窗口限流器 `RateLimiter`；叶子模块 | `ipc/renderer_log.rs` + `ipc/validate.rs`（W1 / P1-2，切法 B4） |
| `hm_app::replay_gate` | L0 基础设施 | `get-match-replay` 的请求闸 `ReplayGate`（同键合并、全局限并发、无人等待不开工，审阅 A07）；挂在 `AppContext` 上的叶子模块 | `ipc/replay.rs`（审阅 A07 后挪出：闸留在 ipc 会添 context → ipc 边、模块全部成环） |
| `hm_app::window_handles` | L0 基础设施 | 取窗口句柄的小函数（`main_window()`、`overlay_window()`、`foreground_window_handle()`） | `windows.rs`（W3 / P3-2，切法 B2） |
| `hm_app::integration_error` | L0 基础设施 | 集成共享错误类型 `IntegrationError`；只依赖 std 与 thiserror | `integrations/mod.rs`（W3 / P3-4） |

## 4. 阶段与波次

### 阶段 0（串行，两包并行）

- **P0-A 工作区与壳骨架**：Cargo workspace、五个 crate 骨架、`hm-core::events`（PowerEvent 完整枚举，字段与 TS `PowerEvent` 逐一对应）、`hm-core::types`（AppState 及全部 VM 结构体，从 `src/shared/types.ts` 机械翻译）、`CardsDb` trait、`hm-app` 最小 Tauri 应用（能起主窗加载 `dist/renderer/index.html`、一个 `get-state` 命令、`state` 事件），`tauri.conf.json`（productName HearthMate、identifier com.hearthmate.app、frontendDist ../dist/renderer、windows: main）、capabilities 三份、Windows CI 作业（GitHub Actions windows-latest：`cargo test` + `cargo tauri build`）、Linux 交叉编译脚本（`cargo-xwin` 或 gnu 目标，能出 exe 即可，安装包由 CI 出）。`sidecar-rs` 迁入 `crates/hm-memory`（保留 bin 名 HmReader，`scripts/build-sidecar.mjs` 指向新路径）。
- **P0-B 金标导出**（已完成；工具随 2026-09-22 的归档删除，产物留在 `fixtures/golden/`）：`archive/electron-ts:src/main/tools/dumpGolden.ts` + `npm run dump-golden`，覆盖：全部 `src/main/test/**` 里通过 `fixtures/powerLog.ts` DSL 构造的 Power 序列（在测试文件中以导出的 case 表形式收集，或用 `node --test --test-reporter` 钩子在运行期截获——由实施者选择可靠的一种）、真实 `arena-underground-2026-09-10`、deckstring 向量、secrets DSL 判定表、cloudParse 各端点样本、matches WAL 案例、arena 日志案例。产物提交进仓库（估算 <20 MB；超出则 gzip）。

### 波次 1（并行，各自 worktree；依赖阶段 0 合入）

| 包 | 归属 | 交付 |
| --- | --- | --- |
| W1-parser | hm-core::log | 解析器 + 时间锚 + tail 算法；`fixtures/golden/power/**/events.jsonl` 全部对拍通过 |
| W1-tracker | hm-core::tracker（构筑） | 状态机 + VM；`vm.json` 对拍通过（战棋字段可先为默认） |
| W1-rules | hm-core::rules + deckstring + markers/counters | rules JSON 加载 + DSL；`rules/`、`deckstring/` 金标 |
| W1-bg | hm-core::bg | 战棋追踪 + VM（模拟不支持）；相关 vm.json 字段对拍 |
| W1-cards-cloud | hm-data::{cards, art, cloud, meta, archetypes} | 卡库 / 快照 / build 探测 / 云统计 / 原型库；`cloud/` 金标 |
| W1-stores | hm-data::{matches, arena, decklib, quality, fs, net} | 存储与原子写；`matches/`、`arena/` 金标；读现有 TS 生成的存档文件不丢一条 |
| W1-shell | hm-app 除集成 | 窗口 / 悬浮层跟窗与穿透 / 托盘 / 热键 / 自启 / 剪贴板 / 设置 / 49 命令（移植时；现 68）/ 状态广播与分片 / 日志 / 诊断 / 更新检查；命令先接 stub，波次 2 换真实现 |
| W1-integrations | hm-app::integrations | obws / twitch-irc / axum 三件 + keyring |
| W1-frontend | src/renderer/src/tauri/api.ts + 构建接线 | shim（invoke 映射、seq 合并、i18n 并回、事件订阅）、`card-art:` 协议接入、`overlay-set-ignore` 改上报矩形；Electron 版继续可构建（按 `window.__TAURI__` 是否存在选择桥） |

### 波次 2（并行）

装配：hm-app 用真实 hm-core / hm-data 替换 stub；端到端在 Linux 上以 `cargo tauri dev` 跑通主窗（xvfb）；Windows CI 出安装包；README / docs 更新。

> 2026-09-22 修订：原计划是「删除 `src/main` 前先在 Windows 真机跑通当时 `docs/REVIEW.md` 的待真机复验清单」。
> 用户裁决后续只推 Rust/Tauri 版，于是改为**先归档再复验**：TS 实现冻结在 `archive/electron-ts`，
> 那份清单（现在是 [`../Windows真机验收计划-2026-10-11.md`](../Windows真机验收计划-2026-10-11.md) §4）照旧要走完，真机若发现 Rust 侧缺口，按那条分支比对实现。

## 5. 共同约束

1. 每个包只改自己 crate / 目录；跨包接口变更先改 `hm-core::types` / `events` 并在提交信息注明。
2. `cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`（Linux）全绿再提交；动 hm-ui 的包另跑 `cargo xtask pre-push`（含 hm-ui 的 wasm32 clippy 与原生测试；r15 前「触碰 TS 的包跑六项 npm 门禁」随 TS 删除）。
3. 不写「为了对拍而对拍」的胶水：金标不过先查 TS 侧是不是 bug（TS 有 bug 时在 `fixtures/golden/**/meta.json` 的 `knownDivergence` 里登记并在 TS 侧修复，两边同步）。
4. 中文提交信息，结尾 `Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`；不 push。
5. 机器：4 核 aarch64 Linux；`CARGO_TARGET_DIR=<共享目标目录>`（本机一个固定的数据盘目录）全员共用（依赖只编一次，cargo 文件锁串行化构建），`cargo -j2`。r15 起仓库已无 `package.json` / `node_modules`（此前为符号链接、禁止安装依赖）。
6. 本机无 Windows / 炉石 / 显示器：Win32 路径、Tauri 窗口行为、WebView2 行为一律单列「待真机复验」。
