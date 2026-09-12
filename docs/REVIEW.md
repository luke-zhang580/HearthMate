# HearthMate 技术审阅台账（滚动维护）

> **当前结论已于 2026-09-12 更新**。N01–N17 已按 [ROADMAP.md](ROADMAP.md) 修复并销项；原文证据仍可在本节历史段落与 [review-evidence/2026-09-12.json](review-evidence/2026-09-12.json) 查阅。本文后半部分保留 2026-09-10 历史快照。
> 原有未提交的竞技场改动已并入本轮修复，未撤销。

## 2026-09-12 当前审查

### 结论与范围

项目已具备较完整的日志解析、卡组跟踪、竞技场、战棋、战绩及桌面集成功能。2026-09-12 登记的 N01–N17 已按路线图修复并核验销项。当前待办只剩**真机验证矩阵**、**恢复向导 / 可选导出范围**（阶段 5），以及 N13/N14 中不阻塞正确性的持续维护项。

本轮曾登记 **17 项：4 项 P1、11 项 P2、2 项 P3**；未发现有证据支持的新增 P0。独立 cardLocale 与跨归档全历史查询按计划不实施，只改正文案。

检查涵盖源码调用链、当前未提交的竞技场修复、115 个单测文件、六个主窗口标签页、Electron preload/IPC、文件存储与归档、侧车构建及 Windows 打包目录。没有宣称逐行穷尽全项目，也没有把单测数量等同于功能覆盖率。

### 审查当时的验证结果

下表是发现问题当时的门禁快照（N04 / N17 尚未修）。结构化摘要在 [review-evidence/2026-09-12.json](review-evidence/2026-09-12.json)。

| 检查                             | 审查当时                                                              | 边界                                                                    |
| -------------------------------- | --------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| 环境                             | Windows；Node 26.8.1 / npm 11.19.0；Electron 43.4.0 内置 Node 24.18.1 | 仓库固定基线是 Node 22.12.0 / npm 11.17.0，当时与修复后均未在该组合重跑 |
| `npm test`                       | **1490 / 1494 通过，4 失败**                                          | 4 项即 N04 平台测试                                                     |
| `npm run format:check`           | **失败，3 个文件**                                                    | 即 N17                                                                  |
| `npm run lint` / `lint:baseline` | **0 error / 0 warn**                                                  | 当前工作区                                                              |
| `npm run build`                  | **通过**                                                              | shared / main / renderer、声明检查、产物与打包范围                      |
| 开发版 `electron . --smoke`      | **SMOKE_OK**                                                          | 主窗 / overlay 加载、watcher、托盘、热键                                |
| C# 侧车                          | **编译、JSON 握手、stdin EOF 后退出通过**                             | v0.5.4，schema unity2019-22/v2；未验证游戏内存字段                      |
| Windows 打包目录                 | **electron-builder --win --dir 通过；包内 --smoke 为 SMOKE_OK**       | 未执行 NSIS 安装 / 卸载、portable 自解压和签名发布                      |

审查当时没有查询远端 GitHub Actions，没有连接 OBS / Twitch，也没有新开炉石对局。真实地下竞技场夹具已随单测执行；它只证明该样本。

### 修复后核验（本机 Windows，2026-09-12）

| 检查                          | 结果                                                                      | 边界                                                                                    |
| ----------------------------- | ------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| `npm test`                    | **1514 用例 / 1513 通过 / 0 失败 / 1 平台 skip**（复核修正后）            | Node 26.8.1，非仓库固定 22.12.0；skip 为 Windows 无可忽略 SIGTERM 的 P2-36 真实进程用例 |
| `npm run format:check` / lint | **通过**；lint / baseline **0 error / 0 warn**                            |                                                                                         |
| `npm run test:e2e`            | `E2E_OK logic N01 N02 N05`；本机已 build 时另有 `E2E_OK electron --smoke` | 不进 Ubuntu 常规 CI；未覆盖主窗全标签 DOM 旅程                                          |
| `npm run build`               | 审查当时已通过；修复批次未再全量重跑                                      |                                                                                         |
| 远端 CI / Windows workflow    | **未查询、未重跑**                                                        |                                                                                         |

### 问题清单（已销项）

N01–N17 已从当前待办移除。2026-09-12 审查稿**从未提交**（git HEAD `af7b087` 的本文件仍是 2026-09-10 版本），下表按 [review-evidence/2026-09-12.json](review-evidence/2026-09-12.json) 的 uiProbe / coreProbe、[ROADMAP.md](ROADMAP.md) 与本节 §10 重建，不是原稿回放。实现与回归见下方「2026-09-12 修复批次」。

| 编号 | 级别 | 位置                             | 问题是什么                                                       | 证据                                                                                                                                                                                |
| ---- | ---- | -------------------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| N01  | P1   | 组卡器 / `hero-dbf-for-class`    | 已有战士卡组时选 MAGE，编码仍用战士英雄 dbf                      | `builderWithExistingWarriorDeck`：selected `MAGE`，`decoded.heroes` 为 `[7]`，code `AAECAQcBuwIAAA==`（据 evidence JSON / §10 重建）                                                |
| N02  | P1   | 卡组库战绩 / `getMatchesSummary` | 战绩页筛选「胜」后卡组战绩被污染                                 | `deckRecordBeforeResultFilter` 为 1-1（50%），`deckRecordAfterWonFilter` 为 1-0（100%）（据 evidence JSON / §10 重建）                                                              |
| N03  | P1   | 竞技场部分解码 / contains        | 不完整映射把 2 张权威牌组裁成 1 张，且不保留 pending             | `arenaBefore` 为 AAA+BBB；`arenaPartial.deck` 仅 AAA、`pendingSize` 0；`arenaAfterCardsReady` 仍仅 AAA（据 evidence JSON / §10 重建）                                               |
| N04  | P2   | 平台测试 / 路径与侧车超时        | Windows 上门禁 4 项失败（目录占位写、path 导入、CRLF、侧车超时） | `checks.tests` 1490/1494 通过、4 失败即此项（据 evidence JSON / §10 重建）                                                                                                          |
| N05  | P2   | 设置写入 / `settingWrite`        | 保存失败后 UI 与持久值不一致                                     | `settingFailure`：`persisted` true，`ui.checked` false、label「设置保存失败」（据 evidence JSON / §10 重建）                                                                        |
| N06  | P2   | 组卡器草稿 / 编码                | 加减牌后列表已变但卡组码仍是旧码                                 | `builderStale`：list 含「火球术 ×2」，code 仍 `AAECAQcBuwIAAA==`（据 evidence JSON / §10 重建）                                                                                     |
| N07  | P1   | `MatchStore.clearAll`            | 清除中途失败留下半清空（归档已空、活动集仍在）                   | `clearError` 为 EPERM；`clearAfterFailure`：`activeRecords` 1、`archiveBytes` 0、`archiveBackups` 含 `matches.archive.pre-clear-1789190419503.jsonl`（据 evidence JSON / §10 重建） |
| N08  | P2   | 卡组库加载                       | 首次 IPC 失败无明确状态、无重试                                  | §10 补 `idle` / `loading` / `ready` / `error` 与 `#btn-decklib-retry`（据 evidence JSON / §10 重建）                                                                                |
| N09  | P2   | 设置页计数器下拉                 | 大量 combobox 无名称                                             | `accessibility.unnamedExposedComboboxes` 108 / `totalExposedComboboxes` 113（据 evidence JSON / §10 重建）                                                                          |
| N10  | P2   | README 恢复说明                  | 只讲改名 `matches.json`，未覆盖 WAL / 归档 / pending             | §10 补 snapshot + WAL + archive + pending 与 `verify-restore`（据 evidence JSON / §10 重建）                                                                                        |
| N11  | P2   | 战绩 / CSV / 分享图范围          | 统计与导出范围未标明活动集边界                                   | §10：战绩页与 CSV = 活动集 2000、分享图 = 当前筛选（据 evidence JSON / §10 重建）                                                                                                   |
| N12  | P2   | 行为测试入口                     | 缺少覆盖 N01 / N02 / N03 的 Electron / IPC 行为测试              | ROADMAP 阶段 1 要求合成档案与真实 preload / IPC；§10 实际只做了 `test:e2e` 逻辑项与 smoke（据 evidence JSON / §10 重建）                                                            |
| N13  | P2   | 主进程编排 / 跨页污染            | 卡组统计与竞技场补偿缺少领域入口，导致 N02 / N03 类污染          | §10：未重写 `mainContext`，已隔离 `deckStats` 与竞技场补偿（据 evidence JSON / §10 重建）                                                                                           |
| N14  | P2   | 规则表元数据                     | 规则无 `gameBuild` / `fetchedAt` / `support`，夹具差异不可审     | §10：`RuleTable` 可选字段 + `rule-diff`（据 evidence JSON / §10 重建）                                                                                                              |
| N15  | P3   | 地下竞技场真实夹具               | 夹具含真实 BattleTag                                             | §10：改为 `PlayerOne#1001` / `PlayerTwo#1002`（据 evidence JSON / §10 重建）                                                                                                        |
| N16  | P2   | README 语言切换                  | 文案写成独立 `cardLocale`，实现是联动                            | §10：改为界面文案与卡牌名联动切换（据 evidence JSON / §10 重建）                                                                                                                    |
| N17  | P3   | Prettier                         | `format:check` 失败                                              | `checks.format.files`：`src/main/main.ts`、`arenaDeckSync.test.ts`、`arenaRealGame.test.ts`（据 evidence JSON / §10 重建）                                                          |

### 仍未闭环（不阻塞本轮正确性销项）

- **阶段 4 真机矩阵**：构筑 / 好友局 / 地下重抽 / 重连 / 战棋 Duo / 多屏 DPI / NSIS 安装运行 / OBS·Twitch 仍须真机记录，不能用 `npm test` 或 smoke 代替。
- **阶段 5**：备份恢复向导 UI、CSV「当前筛选 / 活动集全部」可选导出、组卡草稿体验补齐。
- **N13 其余**：未重写 `mainContext`；已做卡组统计与竞技场补偿的领域入口，以及 `npm run perf-baseline` 本地分布记录。日志追赶 / IPC / 渲染 / 侧车帧成本的退化阈值尚未约定。
- **N14 其余**：规则表可带 `gameBuild` / `fetchedAt` / `support`，`npm run rule-diff` 出夹具差异；各表尚未逐条补 build，云端过期 / 不支持 UI 未做新的逐端点核查。
- **N12 其余**：`npm run test:e2e` 已覆盖 N01/N02/N05 逻辑与可选 `--smoke`；真实 preload / IPC 旅程与 N03 行为测试未做。主窗全标签 DOM 旅程、屏幕阅读器与 DPI 视觉验收仍待补。
- **N16 产品选择**：未做独立 cardLocale，README 已改为联动切换。

### 保留的工程基础与未闭环事项

窗口隔离 / sandbox、导航拦截、preload 白名单、IPC sender 角色控制、HTTP overlay 本地绑定与 token、文件原子写 / WAL、云请求大小限制、worker 模拟和关键故障提示已存在。本轮抽查与测试未发现应推翻这些设计的证据。

仍需执行：NSIS / portable 安装运行、包内实际战棋 worker 模拟、真实多屏 / DPI / 拖动缩放 / 穿透 / 热键冲突、OBS 起停与重连、Twitch 拒连与重连、云端超时 / 离线 / 格式变化、游戏日志轮转 / 重连 / 新版本、侧车内存偏移及持续运行开销。具体场景和退出条件见 ROADMAP，不能仅用“smoke 通过”结案。

---

## 历史审查快照（截至 2026-09-10）

以下保留原审查过程、裁决背景、未实施的计数器扩展和历史修复索引。**当前待办以本文开头「仍未闭环」与 [ROADMAP.md](ROADMAP.md) 阶段 4–5 为准。**

> 本文件是唯一的审阅台账。**2026-09-09 修复批次已完成**：§4 全部条目与裁决 Q1–Q9 按 §10 落地在分支 `review-fixes`；2026-09-10 最后 5 条 P3 残项（D-22 / A-18 / R-28 / O-03 / E-06）亦已收口（f3ca8b8），`review-fixes` 已合回 `master`。**§4 现为空**，只剩 §8 的 Windows 真机事项。原始合并自 `REVIEW-2026-09-02`、`LEAN-2026-09-03`、`COUNTERS-VS-FIRESTONE-2026-09-03`、`REVIEW-2026-09-09`（含 10 份分模块附录）以及随后的 6 轮对抗式复核。**只保留 `review-fixes` 上仍未修复的问题**；已核实完成的条目已清除（§10 留索引），历史文本见 git。
> 待办的优先级与裁决记录见 [ROADMAP.md](ROADMAP.md)；本文负责「问题是什么、证据在哪、怎么修」。
> 修复某条后：删除该行，并在 §10 追加一行；不要保留「已修」状态行。

---

## 0. 方法、级别与可信度

**产出方式**：2026-09-09 由 10 个独立子代理（Claude Opus 5）按职责分区逐文件通读代码（不读既有 docs 结论），随后由 5 个对抗式复核代理逐条到源码证伪、写脚本复现，1 个代理核对旧文档全部待办项的当前状态；主审阅者对全部 P0 / P1 回源码核对，并用已安装的依赖裁决引擎相关问题。复核共剔除 3 条误报、2 条部分误报、约 15 条降级，新增 7 条 P1 漏报（§11）。

**级别**：P0 = 崩溃 / 数据丢失 / 安全；P1 = 用户可见的错误行为或必然触发的资源问题；P2 = 技术债或条件触发的问题；P3 = 小瑕疵 / 死代码 / 命名 / 微优化。

**核实标记**：🔬 已用脚本或命令复现；✅ 已到源码逐行核实；○ 代码路径确定但触发条件属推断。

**环境限制**：审阅在 Linux aarch64 上进行，Node v26.8.1（`.nvmrc` 为 22.12.0），`npm ci --ignore-scripts`（无 electron 二进制）。因此 Windows 真机、`npm run smoke`、asar 打包运行、C# 侧车运行均未验证；涉及运行时表现（卡顿、GPU、侧车带宽）的结论都基于代码推断并标注。需要真机的事项集中在 §8。

---

## 1. 当前状态快照（2026-09-10）

| 项                               | 值                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| -------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 版本 / 基线                      | 0.9.0 / `master`（2026-09-10 合入 `review-fixes`，含 2026-09-09 十模块批次、第二波、工程收口与 §4 残项收口 f3ca8b8；**已推送**）；`fix/*` / `wave2/*` 分支与 `hm-wt/*` 工作树已清理                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| 规模                             | TS 非测试 58.3k 行 + html/css 6.0k；测试 43.8k 行（108 文件 / 1394 用例 / 约 8093 断言）；C# 侧车 2587 行                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 门禁（实跑）                     | `npm test` 1394/1394、`lint` 0 error / 0 warn（账本清零，`no-misused-promises` / `no-unused-expressions` / `switch-exhaustiveness-check` 已升 error）、`lint:baseline` 通过、`tsc` 单包 6.0.3（`noUnusedLocals` / `noUnusedParameters` 开启）0 错误、`typecheck:dts`（`--skipLibCheck false`）0 错误、`format:check` 通过、`build` 通过（含产物结构 / 打包面断言）、`audit --omit=dev` 0 漏洞                                                                                                                                                                                                                                                                                                                                                                                                             |
| 门禁盲区                         | 渲染层 DOM 行为 / Electron 编排层 / C# 侧车仍无运行时测试（纯逻辑已抽到 `src/shared` 测）；Windows 真机与打包 smoke 未跑（§8）；CI 已恢复（`.github/workflows/ci.yml`）；`master` 已于 2026-09-10 03:20 推送，该次 push 应已触发 CI，但**运行结果未在本机核实**（本机无 GitHub 凭据）。2026-09-10 新增 `.github/workflows/windows-verify.yml`：恢复 1486d9b 砍掉的 Windows 真机验证（单测 / build / `build:sidecar` csc 编译 / `npm run dist` / 便携版与 NSIS 静默装卸 smoke / 侧车清单与握手校验）。仓库保持私有、Windows runner 按 2 倍计费，故只在 `workflow_dispatch`、每周一次 `schedule` 与 `push tags v*` 触发，不进每次 push。                                                                                                                                                                    |
| 架构                             | 日志（Power / Decks / LoadingScreen / Arena）→ `LogWatcher` 增量 tail + 有界 catchup → `Tracker`（cs / bg 会话块 + 8 个 Ops 子模块）→ 80 ms 去抖 `broadcast` → `buildState()` 全量 VM → 内容指纹去重 → IPC 到主窗 / 悬浮层 / 独立面板 / httpOverlay；侧车 `HmReader.exe` 经 stdout JSON 补充内存态；持久层原子写 + WAL + 战绩滚动归档（2000 条活动集 / `matches.archive.jsonl`）+ 落库失败 spill 重投；i18n 字典按窗口语言变化单独下发，重字段按修订键记忆化                                                                                                                                                                                                                                                                                                                                              |
| 仍成立的安全基线（本轮逐条复核） | 三窗口 `contextIsolation / nodeIntegration:false / sandbox`，`hardenWindow` deny window-open + will-navigate，全部 `loadFile` 本地页，CSP 齐备（仅 `style-src 'unsafe-inline'`），preload 无任意通道透传，IPC 34 通道策略表 + sender ACL + 逐通道校验，httpOverlay 绑 127.0.0.1 + 128-bit token + Host 白名单 + `timingSafeEqual`，`safeStorage` 不可用时拒写密钥，出站 URL 硬编码（用户覆盖端点强制 https；**不做主机白名单**——`isValidEndpointBase` 只校验 `protocol === 'https:'`，这是 README:97 论证过的信任边界决策，非缺陷。带主机检查的 `firestoneUrlToCloudPath` 是本机 Firestone 解包的另一条路径，勿混为一谈），`fetchSafe` 体积硬上限，无 `rejectUnauthorized`，侧车只读访问掩码 + exe 内容寻址 + sha256 清单，渲染层无 `eval` / 动态 `innerHTML`，`shell.openExternal` 零使用，空 catch 2 处 |

---

## 2. P0 / P1 总览

2026-09-09 批次把本表原有 2 条 P0 与 32 条 P1（M-01、D-01、D-02、L-01、L-02、T-01、T-02、C-01、B-01、B-02、B-03、M-02、M-03、M-04、D-03、D-04、D-05、D-06、D-07、D-08、A-01、A-02、A-03、A-04、A-05、R-01、R-02、R-03、R-04、O-01、O-02、O-03、E-01、E-02）全部修复，证据见 §10；**当前无未修 P0 / P1**。真机才能结案的部分见 §8。
---

## 3. 系统性主题

这些主题解释了原 §4 的问题为何成簇出现。2026-09-09 批次按「机制」修复：§3.1 备份先行 + 三种损坏回调 + `storeIssues` 透出；§3.2 `AppState` 降级通道（`logIngestError` / `pendingMatchWrites` / `storeIssues` / `twitchAuthError` / `obsRemoteBlocked` / `localUnresolved`）+ 渲染层全局兜底横幅；§3.3 单源改为 import 并用源码锁守住；§3.4 每帧记忆化 + 启动 I/O 后移 + 侧车缓存；§3.5 指纹切片纯函数化 + 作用域槽位 + 类型量纲；§3.6 规则表 `src:`/`verified:` + 夹具不变量测试；§3.7 `run.mode` 由侧车回写与每局 gameType 分账。本节保留作背景。

### 3.1 破坏性数据操作无保护

M-01、D-01、D-02、D-09（损坏后 compact 覆盖）、A-25（`clearCompletedRuns` 无备份）、D-29（`clearAll` 中途失败留下磁盘空 / 内存满）。共同形态：**先毁数据、后写标记或后判断**，失败被 `catch` 吞。修法共同点：破坏性动作前先落备份文件，标记先于动作原子写入，失败即放弃并透出 UI；`readJsonSafe` 需要区分「I/O 失败」「根形状损坏」「元素级损坏」三种回调。

### 3.2 失败路径静默

L-02、L-05（`log.config` 读失败抹掉其它 section）、L-20（`handleLine` 吞下游一切异常）、T-02、D-03、D-09、M-02、R-02、O-02、R-07 / O-09（几十处 IPC 调用无 catch）、A-16（Twitch 静默断链显示已连接）、A-18（OBS 拒连无反馈）。共同形态：「局部 try/catch + console.warn + 状态不变」。缺的是统一的降级状态通道（`AppState` 已有 `logConfigError`、`hotkeyRegisterError` 先例）与渲染层全局 `unhandledrejection` 兜底。

### 3.3 「单源」承诺靠注释维持

O-03（153 个无生产消费者的共享导出）、R-01（`types.d.ts` 双份）、R-14（`renderer/src/shared/*` 第三份副本，主窗确实依赖）、D-17（卡牌 id 归一 5 套并存）、C-04（三态显示函数生产零引用）、T-11（`cardMarkers` 三个零消费者导出）、B-20（`MAX_SIM_ITERATIONS`、随从→引擎映射三份）、R-16（`COUNTER_MODE_IDS` 三份手抄）。后果不只是维护成本：测试大量落在不上线的那一份（§5）。

### 3.4 每帧全量重建与主线程同步 I/O

主进程广播周期内：M-04（整份 state）、T-06 / T-07（effects / board / playedList 各算两遍、`deckVM` 每帧解码卡组码）、C-05（`countersVM` 86 次全卡组扫描）、B-12（战棋 VM 与随从池深拷贝）、M-19（`sessionRecapFrom` 扫描全部战绩）、M-11（`gameVM()` 每帧 3 次含写副作用）、M-12（`buildArenaOffer` 缓存缺失时在 `buildState` 里发云请求）。轮询与按需：M-03（8 秒 PowerShell）、A-02 / A-03 / A-08（侧车）、A-05（`get-arena-runs`）。启动同步：D-06、M-09、A-14。渲染层：O-07（计数徽章每次推送全量重建 + 4 次强制布局）。

### 3.5 隐式跨模块不变量

T-08（`entries ↔ dbfByCardId` 靠 9 处清点维持、读端 6 处 `!`，且被 L-20 吞成静默）、T-09（重连快照 42 字段三处手列）、指纹切片必须覆盖 render 读到的字段（O-01、O-04、O-06、O-20、R-15、R-20 共六处漏项）、R-08 / O-11（`activeTileLoader` 全局槽位无 try/finally）、O-12（`OverlayPos` 像素与比例两种语义共用类型）、T-10（zone 七步顺序即语义）、B-04 / B-01（`activeJobId`、`placeholderMode` 被两条请求流共用）、B-13（IPC 层对异常 / 饰品 / Duo 不 fail-close，依赖渲染层按钮）。

### 3.6 规则表与测试夹具

近 1500 个硬编码卡牌 id 分布在 6 张表（C-12）。本轮用当前 HearthstoneJSON 全量核对：**所有 id 都存在且语义自洽**，缺的是改卡后的报警机制，不是「已经烂了」。真正的表级问题是 C-01（名称启发式优先级）、C-07（`SECRET_MANUAL_ONLY_IDS` 与 `() => false` 两份可脱节）、C-06（`excludeSelf` 缺省对 random 类不成立，418 条中 128 条错误剔除来源卡）、B-25（随从池份数表缺 T7）。夹具盲区见 §5。

### 3.7 竞技场「模式」是脆弱的隐式状态

A-04（含 `get-arena-runs` 与直播三选一兜底策略不同）、A-06（`pickArenaMemoryDeck` 模式优先级与注释相反）、A-07（混模式时间窗 W/L 归零且整轮无评分）。根因：`run.mode` 只在对局 gameType、重抽、手选三处写入，选秀期与冷启动重放都拿不到，而侧车已读到的 `undergroundActive` 从不回写。

---

## 4. 分模块未修复清单

每条：编号 | 级别 | 位置 | 问题与修法要点 | 核实。2026-09-09 批次修完全部 P0–P2，2026-09-10 收口最后 5 条 P3（D-22 / A-18 / R-28 / O-03 / E-06）；**当前无未修条目**（原条目见 §10 与 git 历史）。真机才能结案的部分见 §8。

### 4.1 日志采集与解析（`src/main/hs/*`、`hsPath.ts`、`fsSafe.ts`）— L

本批次全部修复，见 §10；无未修条目。

### 4.2 Tracker 核心（`tracker.ts`、`trackerCs/Model/Deck/Opp/Match/Views.ts`、`gameSession.ts`、`matchRecord.ts`、`cardMarkers.ts`、`gameChangers.ts`）— T

本批次全部修复，见 §10；无未修条目。

### 4.3 计数器 / 奥秘 / 卡池（`trackerCounters/Secrets/Related/Pools.ts`、`hs/{specialCounters,secrets,poolRules,outFinder,oracles,handPools,deckAffect,holdChance}.ts`、`scripts/build-genpool.mjs`）— C

本批次全部修复，见 §10；无未修条目。

### 4.4 酒馆战棋（`trackerBg.ts`、`bgSim*.ts`、`bgBestPos.ts`、`bgBoardIo.ts`、`bgLeaderboard.ts`、`shared/bgTribes.ts`）— B

本批次全部修复，见 §10；无未修条目。

### 4.5 主进程生命周期 / IPC / 设置 / 窗口（`main.ts`、`mainBoot/*`、`mainContext.ts`、`mainWindows.ts`、`mainIpc*.ts`、`ipcSchema.ts`、`settings*.ts`、`overlayPolicy.ts`、`mainShell.ts`）— M

本批次全部修复，见 §10；无未修条目。

### 4.6 卡牌数据 / 云端统计 / 原型 / 卡组 / 战绩存储（`cards.ts`、`officialCards.ts`、`relatedData.ts`、`firestone*.ts`、`cloud*.ts`、`fetchSafe.ts`、`metaStats.ts`、`archetypes*.ts`、`deckstring.ts`、`deckLibrary.ts`、`deckAnalysis.ts`、`stats.ts`、`sessionRecap.ts`、`tools/*`）— D

本批次全部修复，见 §10；无未修条目。

### 4.7 竞技场 / 内存侧车 / 主播集成（`arena*.ts`、`memoryReader.ts`、`sidecar/HmReader.cs`、`build-sidecar.ps1`、`obs.ts`、`twitchBot.ts`、`httpOverlay.ts`、`mainIntegrations.ts`）— A

本批次全部修复，见 §10；无未修条目。

### 4.8 渲染层 · 主窗口（`app.ts`、`appDeck.ts`、`appDeckLib.ts`、`appBuilder.ts`、`appArena.ts`、`appSettings.ts`、`appMatches*.ts`、`renderer/src/shared/*`、`types.d.ts`）— R

本批次全部修复，见 §10；无未修条目。

### 4.9 渲染层 · 悬浮层（`overlay.ts`、`overlayFrame.ts`、`overlayHud.ts`、`overlayMath.ts`、`overlayConstructed/*`、`overlayBg/*`、`shared/cardPop.ts`、`overlay.css`、`src/shared/overlay.ts`）— O

本批次全部修复，见 §10；无未修条目。

### 4.10 工程 / 构建 / 依赖 / 测试体系（`package.json`、`tsconfig*.json`、`eslint.config.mjs`、`scripts/*`、`src/shared/types.ts`、`src/main/test`）— E

本批次全部修复，见 §10；无未修条目。

---

## 5. 测试体系现状与缺口

**现状**：108 文件 / 1394 用例 / 约 8093 断言，0 skip，0 todo；2026-09-09 批次新增约 290 个用例，为行为测试或「单源 / 不变量」源码锁。

**结构性缺口**（按价值排序；标 ✔ 者本批次已解决）：

1. ✔ **测的是不上线的副本**（已解决：渲染层改 import 单源、`unused-exports.mjs` 断言零无消费者导出）——原文：`shared/overlay.ts` 153 个导出只被测试 import（渲染层跑的手抄版零测试）；`shouldShowCounter` / `counterVisSelectValue`、`cardMarkers` 三个导出、`version.ts` 更新链路、`firestonePack.firestoneRelatedOf` 等生产零调用。
2. ✔ **把错误行为固化成规格的测试**（五处均已随修复改写）——原文：`arenaLive.test.ts:87`（模式未知回退地下城表，A-04）、`specialCounters.test.ts:330-335`（GDB_726 写成负例，C-02）、`bgLeaderboard.test.ts`（杜撰数据锁死 BattleTag 精确比较，B-03）、`bgEnv.test`「占位必须删除」断言在占位残留时同样通过（B-07）、`cards.test`「写盘失败时不提前切换内存关系」（D-03）。修复对应问题时必须同改。
3. ✔ **夹具盲区**（真名夹具 `ruleCards.json`、时间戳 DSL、好友局胜负、CONCEDED、BOM、持续 I/O 故障、元素级损坏、归档去向均已补）——原文：卡库 fixture 无真实卡名（名称启发式不触发，C-01 因此漏网）；Power.log 夹具时间戳恒定（E-13）；好友局只断言条数不断言胜负（L-01）；`PLAYING → CONCEDED` 无用例（L-03）；BOM 无用例；持久 I/O 故障只有瞬时用例（L-02）；元素级损坏无用例（D-02）；5000 条截断只测压缩频率不测被挤出的记录（D-01）。
4. **零覆盖区域**：渲染层 12.6K 行（DOM 行为；纯逻辑已抽到 `src/shared`）（模块顶层即 `window.api`，import 即崩，无 jsdom）；Electron 编排层约 2500 行（`mainBoot/*`、`mainWindows.ts`、33 个 IPC handler 函数体，无 electron stub）；C# 侧车与 PowerShell 脚本；`mainIntegrations.applyMemoryArenaDeckFromReader`；`bgSimPro` 跨请求流并发；`bootArena` 静默窗 generation 竞态；`twitchBot` 只有 1 个 test。
5. **源码文本锁**：E-11 删除了 17 个低价值文本锁；本批次为守住「单源 import」「备份先于清空」「异步调用侧」等不变量新增了一批源码锁（约 30 处）——它们锁的是结构承诺而非实现细节，但仍是文本匹配，重构时会误报，需要维护。

**最高性价比的补测方向**（①②④⑤ 已落地）：① 面板指纹切片抽成纯函数做「改字段 → 指纹必变」表驱动测试（一次拦住 O-01 / O-04 / O-06 / O-20 / R-15 / R-20 这一类）；② 规则表不变量测试（id 存在于卡库、类型符合表语义、`GENPOOL_RULES` 内 id 不得被名称兜底命中）；③ 最小 electron 假模块让 `registerAppIpc` 可逐条 invoke；④ 夹具补真实卡名与时间参数；⑤ 删除 `appSplit` / `testBuild` 文本锁。

---

## 6. 静态数据维护

| 数据                                                                                                                      | 现状                                                                             | 风险与刷新方式                                                                                                                                                                                                                              |
| ------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `data/archetypes.json`                                                                                                    | 2026-08 快照，注明「补丁 36.2」                                                  | 每个大补丁腐化一次；`npm run refresh-archetypes` 只产草稿 + 对账报告，正式文件人工合并（权重 / 负信号 / 中文名不自动生成）                                                                                                                  |
| `data/related-cards.json`                                                                                                 | 官网 childIds/parentId 快照                                                      | `npm run fetch-related` 或应用内「刷新卡牌数据」                                                                                                                                                                                            |
| `data/firestone-pack.json`                                                                                                | Firestone 解包快照                                                               | 本机装有更高版本 Firestone 时开窗后后台异步重解（`extractFirestonePackFromInstallAsync`，D-06）                                                                                                                                             |
| `data/meta-stats.json`                                                                                                    | 演示样本（`_sample: true`），只标注不给建议                                      | 云统计开启后被 `mergeExternal` 覆盖                                                                                                                                                                                                         |
| 奥秘表 `hs/secrets.ts`、卡池 `hs/poolRules.ts` / `outFinder.ts` / `genPoolGenerated.ts`、计数器表 `hs/specialCounters.ts` | 硬编码；六张表登记 `src:` + `verified:`（C-12）                                  | `ruleTables.test.ts` 对照 `test/fixtures/ruleCards.json`（HSJSON 快照）锁 id 存在 / 类型 / 系列 / 机制；改表后 `node scripts/build-rule-fixture.mjs` 重生成夹具；`build-genpool.mjs` 支持 `--cards` 离线 / `--dry-run` / 报表并幂等（C-10） |
| 战棋随从池份数 `BG_POOL_COPIES_BY_TIER`                                                                                   | T1–T7 = 15/15/13/11/9/7/5（2026-09-09 按 Hearthstone Wiki 重建，T1 由 16 改 15） | 单一来源、未真机核对（B-25 / Q8）；`reference-data` 无此常量可交叉；表外等级不再按 T1 估                                                                                                                                                    |
| 标准环境卡包 `STANDARD_SETS`                                                                                              | 白名单常量 + 哨兵基线测试                                                        | 轮换时手工更新                                                                                                                                                                                                                              |

**计数器覆盖面**（对标 Firestone `libs/game-state/src/lib/counters/impl` 81 项，2026-09-03 抓取）：本地 54 项（含 4 项 HearthMate 独有：`atk` / `maxResources` / `cthunShattered` / `starshipPieces`），30 项对应 Firestone 已有、23 项 2026-09 新增（仅合成夹具证据，待真机复验）。**未做（日志可得，可按需补）23 项**：anachronos、astral-automaton、aviana-elunes-chosen、bolner-hammerbeak、bonelord-frostwhisper、chained-guardian、dark-gifts（需解析 `IS_NIGHTMARE_BONUS`）、dragoncaller-alanna、eliza-goreblade、gardens-grace、kiljaeden、outcast、protoss-spells、rafaam-time、renferal-the-malignant、runi-temporal-guardian、starships-launched、table-flip、thirsty-drifter、tyrande、wheel-of-death、windrunner-sisters、ysondre。**不做（日志不可得）4 项**：hero-power-damage、protoss-minion-reduction、sea-shanty、spell-cast-on-friendly-character。已知口径差异：`libramReduction` 武器亡语分支死路径（C-02）；`watchPost` 打出口径与 Kargal 卡文的召唤口径不同但构筑中不可触发（C-14）；`elementalStreak` / `queensguard` 在额外回合失真（C-03）；`ceaseless` 缺弃牌 / 磨牌 / 牌库摧毁项；`damageOnTurn` 不计护甲吸收；`spellMana` 对手按基础费高估。

---

## 7. 待裁决事项

| #   | 事项                                                  | 裁决（2026-09-09，用户）                                         | 落地状态                                                                                                                                                                                    |
| --- | ----------------------------------------------------- | ---------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Q1  | 「升级即清空全部战绩」是否保留                        | a) 删除清洗；改为设置页手动清除按钮，先备份再清                  | 完成（M-01：`clear-matches` IPC，确认框 → 备份 `matches.pre-clear-<ts>.json` → 失败即放弃 → `clearAll`；`history-wiped-v1` 语义全部删除）                                                   |
| Q2  | 战绩存储上限的语义                                    | 2000 条滚动，最旧记录移出活动集                                  | 完成（D-01：被挤出记录先原子追加到 `matches.archive.jsonl` 再裁剪，归档失败不裁剪；`page / summary / CSV` 只基于活动集；归档文件入备份白名单）                                              |
| Q3  | CI                                                    | b) GitHub Actions 免费额度内最小 lint + test                     | 完成（E-01：`.github/workflows/ci.yml` + 可选 pre-push 钩子；尚未在 GitHub 上实跑一次）                                                                                                     |
| Q4  | 手动重摆 / 最佳站位是否接入 extras                    | 做                                                               | 完成（B-02：payload `myExtras` / `oppExtras` 经 sanitize，缺省按 tracker 快照补齐）                                                                                                         |
| Q5  | `src/shared/overlay.ts` 的去向                        | a) 逐步 import                                                   | 完成（O-03：渲染层手抄副本清零，无生产消费者导出 151 → 0；2026-09-10 把 `isBattlegroundsType` / `streamerMask*` / `boardToSimPayload` 搬进 `src/shared`，渲染层指向 `src/main` 的注释清零） |
| Q6  | 侧车是否在非选秀场景仍保留 `m_draftDeck`              | 保留，但记录数据评估影响                                         | 代码完成（A-01：无轮次 / 空快照只计数不建轮；`hs.memReader.arenaDeckFrameStats` 状态页 + 60 s 日志）；**待真机跑一段时间后再裁决是否去掉非选秀读取**                                        |
| Q7  | 好友局 Power.log 是否按 PlayerID 顺序同批打印双方真名 | 修（L-01）                                                       | 完成（调度期揭示交叉校验，冲突 `localResolved=false` 不记战绩；好友局用例证明胜负不再反转）；真实 GT_VS_FRIEND 日志仍值得补一份夹具                                                         |
| Q8  | `BG_POOL_COPIES_BY_TIER` 与当前版本是否一致、T7 缺项  | 对照当前版本重建                                                 | 完成（15/15/13/11/9/7/5，T1 16→15，Wiki 单一来源）；**待真机核对**                                                                                                                          |
| Q9  | 双 TypeScript 别名归一                                | 要完成（typescript-eslint 8.70 仍只支持 TS < 6.1，归一到 6.0.x） | 完成（`typescript@6.0.3` 单包，`@typescript/native` 别名删除；`tsc` 由 TS 7 原生 0.8 s 变为 TS 6 8.2 s，可接受；typescript-eslint 支持 TS ≥ 7.1 后再升）                                    |

---

## 8. 需要 Windows 真机验证的事项

本机无 Electron 二进制，以下无法用代码证据结案：

1. `lean` 运行时拓扑：Electron 43 主进程 `require()` ESM 共享模块、`npm run dist` 打进 asar 后 `dist/main → ../shared` 路径、渲染层 `<script type="module">` 经 file:// 引用 `../../shared/*.js`（`node_modules/electron` 声明 `node >= 22.12.0`，`.test-dist` 在 Node 26 上跑通 1102 用例，22.12 与 asar 内行为无证据）。
2. `bgSimPro.worker.js` 在 asar 内经 `new Worker(path.join(__dirname, …))` 加载（E-03）。
3. 2026-09-03 新增的 23 项计数器与悬浮层重设计（玻璃面板 / 75 s 回合预算条 / 拉绳时点）从未真机渲染。
4. 战棋模拟输入的 `HERO_POWER` / `BATTLEGROUND_QUEST_REWARD` 两个 CARDTYPE 只有合成夹具证据，需真机战棋 Power.log 复验。
5. `npm run smoke` 与打包 smoke。
6. Q6（侧车 `m_draftDeck` 影响度量数据）/ Q7（真实好友局日志）/ Q8（份数表）。
7. **2026-09-09 批次新增的真机项**：C# 侧车 A-02 / A-03 / A-08–A-13 / A-19 / A-21 / A-26 与 `build-sidecar.ps1` 目录语义（本机无 csc / PowerShell，仅括号配平与两遍自审）；`clear-matches` 的 `dialog.showMessageBox` 交互；M-03 跟屏 TTL 与 PowerShell 探测；M-13 smoke 覆盖面（watcher / 托盘 / 热键）；M-23 `will-frame-navigate` / `will-attach-webview`；O-08 `.panel { contain: paint }` 是否裁切伸出面板的元素；L-15 `product.db` 与 C–Z 安装目录探测；B-27 Duo 过滤需真实 Duo 日志；R-02 / O-02 兜底横幅在真实 IPC 失败下的表现；T-02 `pending-matches.json` 跨启动重投。
8. **2026-09-10 收口新增**：A-18 设置页开关的显示与写回（`set-obs-allow-remote` → `obsAllowRemote` → ObsClient 重连）；R-28「加载更早」带游标翻页在真实战绩页的行为（两页之间新落库一局不重叠 / 不漏）；D-22 `decks.json.wal` 在真实用户目录的追加 / 压缩与备份包收录；E-06 `onAsync` 包装后 22 个按钮的失败提示仍能显示（渲染层无 DOM 测试）。

---

## 9. 建议修复顺序

2026-09-09 批次已按原第一至第四批全部完成，2026-09-10 §4 残项收口（§10）。剩余顺序：

1. **Windows 真机**：§8 全部，其中 Q6 度量数据、B-25 份数、C# 侧车缓存最优先；本次收口新增的真机项见 §8 第 8 条。
2. **CI 首跑**：推送 `master` 后确认 `.github/workflows/ci.yml` 在 GitHub 上通过。

---

## 10. 已核实完成并从台账移除的条目（2026-09-09 合并时）

以下条目在旧文档中记为未修或待办，本次逐条到代码核实为已完成，不再跟踪（证据摘要，详情见 git 历史）：

- 架构：`buildState()` 网络刷新外移到 `flushState`（但见 M-12 残留）；`onAppReady` 拆为 `mainBoot/` 六步（89 行）；`tracker.ts` 3172→1291（+6 Ops）、`appMatches.ts` →399（+9 节）、`overlayConstructed` / `overlayBg` 分节；`cloudStats.getConstructedCardStats` 拆助手。
- 单源：超几何 `src/shared/hypergeom.ts` 单实现（主进程与渲染层均 import）；`src/main/types.ts` 两行 re-export；VM 类型别名化。
- 修复：`collate.ts` 固定 zh 定序替换卡名排序；`hsPath` 全 `path.win32`；`unhandledRejection` / `uncaughtException` 兜底（smoke 例外）；`@firestone-hs/*` 精确 pin；`logWatcher` tick 失败去重留痕；`powerLog.handleLine` 逐行隔离；9 处 `@deprecated` 清零；热键 / 自启失败透出到状态页（ctx 字段 + VM + 渲染 + 双语 i18n）；`refresh-archetypes` 半自动刷新脚本；战棋模拟输入补全（英雄技能 / 任务奖励 / 手牌 / 血宝石，代码侧完成，真机待验）；调度数据按对阵职业 + 先后手四级切片（`cloudParse.ts:604-887` + `mainCloud.ts:184-260` + 徽章 + 测试）；计数器 31→54。
- 工程：lint 1203→47 warn；提交信息恢复规范式；`typeContract` 工程与第四个 tsconfig 删除；测试夹具抽到 `test/fixtures/`；`UPDATE_REPO` 清空与 CI 移除均按 2026-09-03 裁决落地（旧 ROADMAP 裁决表 D1 / D3 两行与此相反，已更正）。
- 上一轮 A1–A5 / A7 / B1 / B2 / P4-3 / P3 修复抽查仍在位。

### 2026-09-09 修复批次（10 模块并行分支合并到 `review-fixes`）

按裁决 Q1–Q9 与 §4 全部条目修复；每条附测试（1102 → 1386+ 用例）。下面按模块列「做了什么」，证据在对应 commit 与 `src/main/test/*`。

- **L（日志采集与解析）**：L-01 调度期 `SHOW_ENTITY` 只揭示本地手牌 → 双名局交叉校验，冲突则 `localResolved=false` 不记战绩（好友局 PlayerID=2 用例证明胜负不再反转）；L-02 每文件独立 pending + 失败次数 / 时间预算，超限 `seekTo(size)` 降级并经 `hs.logIngestError` 透出状态页（与 L-20 解析异常计数共用）；L-03 `PLAYING → CONCEDED` 只在前态可覆盖时写入；L-04 / L-05 `log.config` 行内替换保留注释与未知 section，读失败非 ENOENT 中止并上报 `logConfigError`；L-06 / L-24 Decks 交错不再逐行 `anchoredLogTime`、`push` 改循环；L-07 终态实体按软上限 + 回合宽限回收；L-08 / L-16 追赶期观战守卫改为 `LogWatcher` 显式 `spectate-guard` 事件 → `tracker.setSpectateGuard`，`powerCatchupFinal` 不再默认 true；L-09 / L-10 竞技场回显窗与 catchup / 实时时间戳分离；L-11 单次正则；L-12 / L-14 counts / gameMeta 值未变不重发；L-13 四个解析入口剥 BOM；L-15 安装目录候选扩到 C–Z 五种布局 + `product.db` 兜底；L-17 `closePending` 防御分支补齐；L-18 战棋补发单出口；L-19 块栈深度上限 64；L-21 战棋 `gameOver.oppName` 只认 `NEXT_OPPONENT_PLAYER_ID`（tracker 侧同改）；L-22 `detachSession` 3 s 宽限；L-23 `localPlayer` 永不解析时弱启发 + `GameVM.localUnresolved` 透出；L-25 行长按 UTF-8 字节；L-26 注释 / 遮蔽变量归位；L-27 `.tmp` 启动清理（只删非本进程且超 1 h）+ `.corrupt-*` 上限 5 + 删 `Atomics.wait`；L-28 合成局跳过 `dropStaleBrawlDeck`；L-29 日期锚按批 `stat`；E-13 夹具 DSL 支持时间戳。
- **T（Tracker 核心）**：T-01 合成重连快照手牌只按断线前快照恢复 `gained`；T-02 / T-04 落库失败战绩 spill 到 `pending-matches.json`（限次 40 / 限长 200 / `matchRecordKey` 去重 / 可重试与永久失败分类），启动重投，`hs.pendingMatchWrites` 状态页透出；T-03 重连快照 15 min TTL + 局结束丢弃；T-05 `replayDeckHistory` 共享；T-06 / T-07 / T-19 / T-20 `gameVM` / `deckVM` 纯读、每帧一次；T-08 `DeckIndex` 单写端、读端 `!` 清零；T-09 重连快照键表 `as const satisfies` + 循环；T-10 `onPower` / `handleGameEvent` 拆命名方法 + `ZONE_PIPELINE` 顺序测试；T-11 `src/shared/cardMarkers.ts` 单源、`markers: TrackedMechanic[]`；T-12–T-18、T-21、T-22、T-24、T-25 逐条落地；T-23 构筑热路径不写 `bg.*`，`bgPoolSeen/Counted` 迁入 `BgSession`。
- **C（计数器 / 奥秘 / 卡池）**：C-01 表级不变量「有声明式规则的 id 不走名称兜底」+ 夹具真名 + DMF_002 / WON_057 / HERO_07at 回归；C-02 武器进墓地记 `died`（原负例改正例）；C-03 额外回合与翻边共用 `rollTurnCounters`；C-04 / C-22 三态显示、singleton / 对手不可得名单单源到 `src/shared/counters.ts`；C-05 `countersVM` 拆分 + 按卡组签名记忆化；C-06 / C-10 生成脚本 `excludeSelf` 按 kind 置默认、离线 `--cards` / `--dry-run` / 报表、幂等，`genPoolGenerated.ts` 用当日 HSJSON 重生成（418→452 条，61 条行为变化）；C-07 `SECRET_MANUAL_ONLY_IDS` 派生触发条件；C-08 / C-09 / C-11 / C-13 / C-15 / C-17–C-21 / C-23 逐条；C-12 六张规则表登记 `src:` + `verified:`，`fixtures/ruleCards.json`（1063 张）+ `ruleTables.test.ts` 锁 id 存在 / 类型 / 系列 / 机制；B-25 `BG_POOL_COPIES_BY_TIER` 重建为 15/15/13/11/9/7/5（T1 16→15，wiki 2026-09-09 抓取，单一来源）并补 T7、表外等级不再按 T1 估；C-16 死方法删除。
- **B（酒馆战棋）**：B-01 basic 回退跑满 `FULL_BASIC_ITERS` 并标 `proFallback`；B-02 手动重摆 / 最佳站位随请求带 `myExtras` / `oppExtras`（显式入参优先，否则按 tracker 快照补齐，经 sanitize）；B-03 榜单按 `#` 前昵称归一匹配 + 真实响应形状夹具；B-23 分页 ≤8 页 + CN 区 + 索引缓存；B-04 / B-05 自动流与交互流独立 job 槽、超时只放弃等待不 terminate 热 worker；B-06–B-12、B-14–B-22、B-24 逐条（IPC handler 正文抽到 `bgManualSim.ts` 可注入测试；B-13 IPC 层 fail-close 返回 `unsupported:<reason>`，并修正校验器双重解析把被拒异常洗掉的缺陷；B-17 `TAG_RACE_INT` 与 `reference-data.Race` 自动断言）；B-27 Duo 守卫（需真实 Duo 日志）；`gameSession.BgSession.bgSimUnsupportedReason` 加 `'mega-windfury'`。
- **M（主进程生命周期 / IPC / 设置）**：M-01 + Q1 删除首启一次性清空战绩与 `history-wiped-v1` 标记全部语义；新增 `clear-matches` IPC（确认框默认取消 → flush → `COPYFILE_EXCL` 备份 `matches.pre-clear-<ts>.json`（含 WAL）→ 备份失败即放弃 → `clearAll` → revision++ → 广播）+ 设置页按钮 + 双语；M-02 `whenReady().then(onAppReady).catch` 显式提示后退出；M-03 跟屏只在炉石进程状态变化 / display 事件或 60 s TTL 到期且悬浮层需要显示时 spawn PowerShell；M-04 i18n 字典出帧（按窗口语言变化经 `'i18n'` 通道下发，preload 合回，渲染层契约不变）、metaStats / cloud.archetypes / session / arenaSeason 按修订键记忆化；M-05–M-29 逐条（M-17 `registerAppIpc` 拆 8 个注册函数；M-24 `pos` 拆 `posPx` / `posRatio` 与 O-12 对齐；M-29 排序统一 `collate.compareKey`）；启动同步 I/O（Firestone 解包、Arena.log 修复）挪到开窗后的 `runDeferredStoreBoot`，并改用 D / A 组的异步实现。
- **D（卡牌数据 / 云端 / 战绩存储）**：D-01 + Q2 `MAX_RECORDS=2000` 滚动，被挤出记录先原子追加到 `matches.archive.jsonl`（fsync）再写 WAL `trim` 移出内存，归档失败则不裁剪不覆盖（5200 条 / 升级 5000→2000 用例），`page/summary/CSV` 只基于活动集，归档文件入备份白名单；D-02 / D-09 元素级损坏先备份 `.corrupt-<ts>` 再重写，根级损坏禁止 compact 覆盖，`hs.storeIssues` 状态页透出，`DeckLibrary` / `QualityStore` 同改；D-03 卡库下载成功先入内存再 best-effort 落盘；D-04 `updatedAt` 只在新鲜路径累进；D-05 跨原型聚合按剥前缀 id 累加、`mergeExternal` 加权合并；D-06 解包异步分阶段；D-07 `cloud-cache/` 按 14×TTL 淘汰；D-08 `load()` single-flight + `signal` 可取消 + 64 MB 上限；D-10 `summary()` 记忆化、分页常量单源；D-11–D-21、D-23–D-36 逐条（D-17 `src/shared/cardId.ts` 成唯一归一实现，主进程行内正则清零；D-29 `clearAll` 快照→WAL→内存三步、WAL 失败回滚）；D-22 `list()` 返回快照，`persist` 全量原子重写按「写盘成功再改内存」不变量刻意保留（规模上界已注释）；L-27、C-24、M-26 由本组落地。
- **A（竞技场 / 侧车 / 主播集成）**：A-01 + Q6 侧车帧无进行中轮次或空快照只计数不建轮（`applyAuthoritativeCardIds` 默认不建轮，日志路径显式 `createRun`），指纹按 run 复位，影响度量 `hs.memReader.arenaDeckFrameStats`（有无轮次 × 快照 × scene）状态页一行 + 60 s 汇总日志，供真机评估 Q6；A-04 / A-06 / A-07 侧车 `undergroundActive` 回写未知 mode、直播三选一 `fallbackWhenUnknown`、混模式按每局 gameType 分账、`knownNormal` 优先级修正（原固化错误行为的用例改写）；A-05 `get-arena-runs` 按 `arenaRevision + matchesRevision + 云表版本` 记忆化（`arenaRuns.ts`），赛季摘要同源供 `buildState`（M-08 / A-30，渲染层副本删除）；A-14 修复改异步读 + 跨文件重放重置；A-15 排序键修正；A-16 / A-17 Twitch 心跳 / 空闲超时 / 指数退避 / `authfail` 透出；A-18 `allowRemote` 拒连透出 + `obsAllowRemote` 设置项（默认 false，设置页 UI 待补）；A-20 侧车编译异步 + 60 s 超时；A-22 重放与卡库就绪顺序无关；A-23 / A-24 / B-26 / A-27 / A-28 / A-29 逐条；A-25 `clearCompletedRuns` 先备份 `arena.pre-clear-<ts>.json`；C# 侧车 A-02 / A-03 / A-08–A-13 / A-19 / A-21 / A-26（缓存 mono 根域函数与模块信息、退避重扫、完整 JSON 转义、hops / visited / 探测预算、EOF 无条件退出、删零读取字段，脚本 `-OutputPath` 目录语义）**代码完成、未真机验证**（括号配平核对）。
- **R（渲染层 · 主窗口）**：R-01 删除 `types.d.ts` 371 行旧手抄声明（`--skipLibCheck false` 下 TS2300 86→0）；R-02 `main().catch` + 全局 `unhandledrejection` / `error` → 顶部横幅（`shared/fatal.ts`，悬浮层共用）；R-03 备份按钮就地复位；R-04 弹层请求序号 + 区块独立 class；R-05 facet 保留当前值；R-06 / R-07 竞技场 / 卡组 / 卡组库 / 组卡器 / 战绩全部 IPC 调用补拒绝分支与提示；R-08 / O-11 `withTileLoader` try/finally 槽位（`src/shared/scopedSlot.ts`）；R-09–R-13、R-15–R-17、R-19、R-20、R-22–R-27 逐条；R-14 渲染层 `shared/*` 副本改 import `src/shared/*`，时长分桶单源 `matchDurationBucket`；R-18 名次墙走 `summary.bg.places`（主进程已填）；R-21 `setArenaMode` 三态返回；D-10 渲染层缓存上限 = 活动集上限；O-09 / O-10 弹层 try/catch 与 `.pop-pin-hint` 穿透白名单。
- **O（渲染层 · 悬浮层）**：O-01 删 `lastContentFp`，早退分支 `invalidateOverlayFps(['hand','arena'])`；O-02 启动 / 未处理异常兜底行；O-04 / O-06 / O-20 指纹漏项补齐并抽成 `src/shared/overlay.ts` 纯切片，`overlayFp.test.ts` 表驱动「改字段 → 指纹必变」；O-05 退出重摆清对手盘、对手列按模式门控；O-07 计数徽章按 `(id,value)` 决策 none / values / rebuild，原位改 `.counter-val`；O-08 进度条 `transform: scaleX`、有限次闪烁、`.panel { contain: paint }`（弧形舞台除外，**需真机核对裁切**）；O-12 `OverlayPixelPos` / `OverlayRatioPos` 类型 + schema 量纲（M-24）；O-13–O-19、O-21、O-22 逐条。
- **E（工程 / 构建 / 测试体系）**：E-01 + Q3 `.github/workflows/ci.yml`（ubuntu 单作业、master push / PR、concurrency 取消、15 min 上限、`npm ci --ignore-scripts` → lint → lint:baseline → format:check → test → build）+ `scripts/pre-push.sh` 可选钩子；E-02 `build.files` 否定模式后置并用 `app-builder-lib` FileMatcher 复现打包过滤做构建期断言；E-03 三棵产物树「源文件 ↔ 产物」一一对应 + worker 入口 + 相对 import 可解析；E-04 / E-05 `.test-dist/shared` 一并清理、`npm test` 不再写 `dist/shared`；E-06 lint 账本机器生成 / 比对（`scripts/lint-baseline.mjs`）；E-07 `UPDATE_REPO` 由环境变量 / `package.json hearthmate.updateRepo` 决定；E-08 / E-14 `RankMedal` / `RankDetail` / `BgMinionTraits` / `CardLiteVM` 单源；E-11 删除 17 个源码文本锁；E-12 `npm start` 侧车步骤非 Windows 跳过、测试 glob 递归；E-15 / E-16；E-10 `scripts/unused-exports.mjs`。

- **第二波（跨组收尾）**：R-18 `summary().bg.places`；R-21 `setArenaMode` 三态；D-06 / A-14 调用侧改异步；`arenaModeShouldApplyOnMatch` 删除；`build:sidecar` 传目录；备份白名单加归档与 spill 文件；T-23 `bgPoolSeen/Counted` 迁 `BgSession`；`'mega-windfury'` 入会话联合类型；L-16 显式 `spectate-guard`；C-23 `poolRules` 不再二次导出；A-18 `obsAllowRemote` 设置项；渲染层单源化（Q5）+ T-11 / C-04 / C-22 / D-17 渲染侧 + R-24 收尾 + L-23 UI。
- **工程收口**：Q9 TypeScript 归一为单包 6.0.3；E-06 `prefer-const` / `no-useless-assignment` 清零升 error、账本刷新（24 warn）；E-09 `noUnusedLocals` / `noUnusedParameters` 三工程开启（第一波已删净死委托，仅剩 2 处测试未用 import）；R-01 `typecheck:dts` 接入 `build` / CI / pre-push；`toolchainConfig.test.ts` 锁住这些配置。`npm run unused-exports` 全仓口径仍报零 import 269 / 仅测试 import 322 个导出（主进程内部结构与测试入口居多），未删。
- **合并方式**：10 个模块各一个 git worktree 分支并行修复（Opus 5 子代理），主协调者逐分支审阅 diff 后依次合并到 `review-fixes` 并解决冲突（`mainIpcHandlers` 按 M 组分组结构承载 A / B 正文；赛季摘要、`tileLoader`、`errorText`、`makeScopedSlot`、`MATCH_PAGE_SIZE` 各去重为一份）。

### 2026-09-10 §4 残项收口（f3ca8b8，随后 `review-fixes` 合回 `master`）

- **A-18**：设置页 OBS 段新增「允许连接非本机 OBS 地址」开关（`data-setting="obsAllowRemote"`，走既有声明式绑定）+ 双语提示（说明默认只连 loopback、密码会发往该地址）；`settingsSchema.test` 锁 index.html 与两份 locale。
- **O-03**：`isBattlegroundsType` → `src/shared/matches.ts`（`powerLog` 只再导出）；`STREAMER_MASK_SHOW_MS` 与 `streamerMask{WithinWindow,MainVisible,BgVisible,TimerDelay}` → `src/shared/streamer.ts`（`streamerMode` 只再导出）；`boardCardToSimMinion` / `boardToSimPayload` → 新文件 `src/shared/bgSimPayload.ts`（`bgSimSanitize` 只再导出，`trackerBg` 与测试入口不变）。`overlayHud` 删本地 `STREAMER_MASK_SHOW_MS` 与手写显隐表达式，`overlayBg/combat` 删 `toSimPayload` 副本，`appMatches/charts` 两处前缀判断改调用；渲染层指向 `src/main` 的「同口径」注释 5 → 0。
- **R-28**：`MatchStore.page(offset, limit, filter, before?)` 增游标：`before` = 客户端已持有的最旧记录键（`recordMatchesKey` 同时接受 `source:` / `legacy:` / 旧记录 `ts:`），命中则严格取其之前的 `limit` 条，两页之间追加新局不再重叠 / 错位；未命中（已归档 / 已清空 / 键漂移）回退到原「尾部倒数 offset」。`parseMatchPageQuery` 增 `before`（`parseMatchKey` 限长 128）、`preload` / `types.d.ts` 贯通，`paging.ts` 每次「加载更早」带 `matchRecordKey(matchesCache[0])`。`exportCsv.test` 覆盖命中 / 回退 / 筛选内定位 / `ts:` 游标 / 指向最旧一条返回空页。
- **D-22**：`DeckLibrary` 改增量写盘——`save` / `update` / `remove` 只把一条 `put` / `remove` 操作 fsync 追加到 `decks.json.wal`（每条前置换行，半行可恢复），成功后才改内存（不变量不变、追加失败即抛错）；累计 `MAX_DECK_WAL_OPS`(50) 条整体压成快照并清空 WAL，压缩失败只记 `persist-failed`（数据已在 WAL）；读失败仍拒写且不压缩。启动重放 WAL（坏行跳过并重写为合法行）；`decks.json.wal` 入备份白名单。`deckLibrary.test` 覆盖「首条不重写快照 / 三次操作三行 / 到阈值压缩 / 压缩后 remove 只进 WAL / 半行与校验不过的行被跳过清理」，写失败用例改为让 WAL `openSync` 抛错。
- **E-06**：`renderer/src/shared/dom.ts` 新增 `onAsync(el, type, handler)`（显式 `void` Promise，`null` 目标不注册），22 处 `addEventListener(..., async)` 改经它注册；`trackerOpp` 逗号表达式改语句块；`trackerCs.handleGameEvent` 把不消费的 7 类事件显式列出（不再 `default`）。`no-misused-promises` / `no-unused-expressions` / `switch-exhaustiveness-check` 升 error，账本块清空（lint 0 error / 0 warn），`lint-baseline` 空账本可解析，`toolchainConfig.test` 锁三条规则为 error。
- 门禁：`npm test` 1394/1394、lint 0 / 0、`lint:baseline` 通过、`format:check` 通过、`build`（含 `typecheck:dts`）通过、`audit --omit=dev` 0。

### 2026-09-12 修复批次（N01–N17 正确性销项）

对照 [ROADMAP.md](ROADMAP.md) 阶段 0–3 最小集与 N16 文案。工作区原有未提交竞技场改动一并保留。本机 Windows 核验：`npm test` 1509/1509、`format:check` 通过、lint / baseline 0、`npm run test:e2e` 逻辑项 + 可选 `--smoke` 通过。未在 Node 22.12.0 重跑，未查询远端 CI。

- **N01**：IPC `hero-dbf-for-class` 走 `heroDbfForClass` + `cardsDb.get`，不搜可收藏索引；组卡器取消当前卡组 `heroDbf` 兜底与 `searchCards('HERO_08')`。错误：`no-class` / `cards-unavailable` / `hero-missing`。
- **N02**：`MatchStore.deckStats(deckCode)` 只聚合活动集，缓存键含 `active` 与上限；卡组库 / 对阵图走 `get-deck-stats`，不再读战绩页 `getMatchesSummary` / 分页缓存。
- **N03**：`decodeArenaDeckstring` 返回完整度；不完整不提交、保留 pending（容量 16）；`retryPendingArenaDecks` 为卡库就绪 / 刷新 / 语言切换统一补偿。非重抽 contains 不裁短权威牌组；重抽须 `beginRedraft()` 才整表替换。
- **N04**：Windows 四处门禁——目录占位写失败、`path.posix` / `path.win32` 导入解析、源码 CRLF 归一、侧车超时用受控适配器。
- **N05**：`settingWrite` 每键序号；乱序旧失败为 `stale` 不覆盖；pending 不回写控件；失败回退并保留错误文案。
- **N06**：`builderDraftRev` / `builderCodeRev`；加减牌 / 换职业 / 格式使旧码过期，复制前重编码。共享 `builderDraftProblems` 区分草稿、可编码与合法卡组。
- **N07**：`clearAll` 用 journal + 归档 / 快照 / WAL / pending 备份；失败 `rollback()`，启动 `recoverInterruptedClear()`；UI 展示步骤与备份路径。
- **N08**：卡组库 `idle | loading | ready | error`；失败保留旧缓存；在途去重；`#btn-decklib-retry`。
- **N09**：计数器下拉 `aria-label` = 名称 + 我方/对手；每行 `display: contents`；fieldset + 搜索；导入 / 组卡 / 卡组库持久 label；设置组折叠。未做屏幕阅读器与 DPI 真机验收。
- **N10**：README 恢复须同时处理 snapshot + WAL + archive + pending + journal；`npm run verify-restore`。恢复向导 UI 仍属阶段 5。
- **N11**：战绩页范围说明；CSV = 活动集 2000，分享图 = 当前筛选；卡组对阵旁标注活动集。CSV 双模式仍属阶段 5。
- **N12**：`npm run test:e2e` 覆盖 N01 / N02 / N05 逻辑与可选 smoke；侧车握手不兼容杀进程、stdin EOF。真实 preload / IPC 旅程与 N03 行为测试未做。主窗全标签 DOM 旅程未做。
- **N13**：未重写 `mainContext`；已隔离卡组统计与竞技场补偿入口。`npm run perf-baseline` 记录 2000 条 append / summary / deckStats。未约定运行时退化阈值。
- **N14**：`RuleTable` 可选 `gameBuild` / `fetchedAt` / `support`；`npm run rule-diff`。各表尚未逐条补 build；云端 UI 未做新的逐端点核查。
- **N15**：地下竞技场夹具 BattleTag 改为 `PlayerOne#1001` / `PlayerTwo#1002`；README 不写真实映射。
- **N16**：README 中英改为界面文案与卡牌名**联动切换**；写明 Ubuntu 常规门禁与 `windows-verify.yml`、2000 条活动集、恢复四文件、`verify-restore`、`test:e2e`。未做独立 `cardLocale`。
- **N17**：相关源文件与既有走样文件 Prettier 收口；`format:check` 全绿。

#### 2026-09-12 复核修正

- **问题 1（N03 回归）**：侧车 `applyMemoryArenaDeck` 改为 `clearRedrafting: false`；重抽期仍整表替换（`replace` 默认 `!!run.redrafting`），清标志只由 Arena.log `finishContains` 负责。新增 `applyMemoryArenaDeck：地下重抽侧车帧不清除 redrafting，第二帧整表替换收敛到 30 且不含旧牌`。修前第一帧即把 `redrafting` 清成 `undefined`；修后通过。
- **问题 2**：`ensureDeckStats` 失败写入 `deckStatsFailed`，同一 `matchesRevision` 不再自动重发；`deckRecordText` 用 `decklib.recordFailed`。新增 `N02：ensureDeckStats 失败有记忆，locale 含 decklib.recordFailed`。
- **问题 3**：重建 N01–N17 问题表；写明 2026-09-12 审查稿未提交，本表为重建。
- **问题 4**：ROADMAP 阶段 1 的 N12 拆成已做逻辑项 / 未做 preload·IPC·N03；REVIEW 中 N12 描述与此对齐。
- **问题 5**：`clearAll` 成功后保留 `pending-matches.pre-clear-<ts>.json` 并列入 `lastClearBackups`；`runClearMatches` 透出 `copied`，`attachClearDiagnostics` 合并全部持久备份。新增 `N07：clearAll 成功后保留 pending-matches.pre-clear 并列入 lastClearBackups`、`attachClearDiagnostics：合并 result.backups 与 extra.backups`。
- **问题 6**：加回 `P2-36：假侧车忽略 SIGTERM 时超时后 SIGKILL 能真正杀掉`（Windows skip）。`scripts/run-tests.mjs` 无「0 skip」守卫，未改。
- **门禁（本机 Windows）**：`npm test` **1514 tests / 1513 pass / 0 fail / 1 skip**；lint / baseline **0 error / 0 warn**；`format:check` 通过；`npm run build` 通过；`npm run test:e2e` 输出 `E2E_OK logic N01 N02 N05` 与 `E2E_OK electron --smoke`。

---

## 11. 复核记录（台账可信度说明）

| 项                       | 数                                                                                                                                                                                                                                                                                                                                              |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 原始发现（10 份附录）    | 约 250 条                                                                                                                                                                                                                                                                                                                                       |
| 剔除的误报               | 3 条：状态页指纹漏 `showSession`（`state.session` 本身随开关在对象与 null 间切换）；`DMF_516` 抽牌池 `{}`（现行卡文即整副牌库）；`diedAfterMyLastTurn` 注释矛盾（实现与注释一致）                                                                                                                                                               |
| 部分误报（保留其余部分） | `clampAllPicks` 空操作（`rarityOf` 构造时已注入）；`playHp/playAtk` 收录未进场随从（解析器侧已限 `ZONE=PLAY`）；`get`/`getByAlias` 混用的 bug 面（完整卡库下不可触发）；token 索引「死键」（实测 85% 有效）；`guardPopLeave` 死代码（祖先链会投递 mouseleave）；rank 形状漂移的后果段（`medalFromRaw` 已归一）；嵌套 `node_modules` glob 不命中 |
| 降级                     | 约 15 条（如 06-P1-1 损坏后覆盖有 `.corrupt` 备份→P2；分页 500→实际 200→P2；worker 冷启动实测 1.1 s 不构成循环→P2；站位搜索实测 48–75 ms→P3；重连快照需复合前提→P2）                                                                                                                                                                            |
| 升级 / 新增 P1           | D-02、B-02、B-03、A-05、R-03、R-04、O-02                                                                                                                                                                                                                                                                                                        |
| 证伪的既有文档说法       | 「buildState 无网络副作用」（M-12）；「types.d.ts 单源化完成」（R-01）；「渲染层删掉 ~40 个手工副本」（O-03 / R-14）；「安全审计：错误被吞罕见」（§3.2）；旧 ROADMAP D1 / D3 状态行；「计数器 28 项 / i18n 819 键 / lint 1168 warn / 测试 1067」等过时数字                                                                                      |
| 已实测复现的条目         | 标 🔬 者，共约 45 条                                                                                                                                                                                                                                                                                                                            |
| 2026-09-09 修复批次核实  | 主协调者逐分支审阅全部 diff（含对照任务单核对每条是否真做、抽查测试断言是否真实）、逐次合并解决冲突并复跑全量门禁；审阅中纠正的问题：B 组校验器双重解析把被拒异常洗掉、M / A 各写一份赛季摘要记忆化、O / R 各建一份 `tileLoader` 与 `errorText`、M / T 在 `buildState` 重复取 `gameVM`（均已在合并时去重）                                      |
| 行号可靠性               | 附录 06 原有 8 处越界行号已按复核更正；其余附录抽核命中                                                                                                                                                                                                                                                                                         |

外部证据来源（复核期间取得）：HearthstoneJSON 当前卡库（enUS + zhCN，35 807 张）用于卡文 / 类型 / 名称启发式命中面；暴雪战棋榜 `leaderboardsData?region=US&page=1` 实际响应用于 `accountid` 形状；`simulate-bgs-battle@1.1.737` 与 `reference-data@3.0.204` 源码用于引擎行为（伤害区间 p10/p90、`applyDamageCap=false` 不封顶、`heroPowers` 优先、`Race` 枚举一致、worker 冷启动耗时）。
