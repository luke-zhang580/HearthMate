# HearthMate 路线图（滚动维护，只记最新状态）

> 2026-09-09 重写：与 [REVIEW.md](REVIEW.md)（唯一的审阅台账）配套。本文只记「现在做什么、按什么顺序、哪些已裁决」；问题的证据与修法在 REVIEW.md 按编号查（L/T/C/B/M/D/A/R/O/E-xx）。
> 原则不变：**纯本地日志优先**；云统计与只读内存侧车可关；不注入、不改内存、不自动操作。

## 当前状态（2026-09-09，基线 `cce267f`）

- 版本 0.9.0；TS 非测试 51.8k 行 + 测试 35.0k 行（89 文件 / 1102 用例）+ C# 侧车 2.4k 行；`origin/master == master`，无未推送提交。
- 门禁实跑：`npm test` 1102/1102、lint 0 error / 47 warn、tsc（TS 7.0.2 与 6.0.2）0 错误、format 通过、build 通过、`audit --omit=dev` 0 漏洞。无 CI（见 D1）。
- 2026-09-09 全量审阅 + 6 轮对抗式复核：确认 **2 条 P0、32 条 P1、约 120 条 P2**，集中在七个主题（REVIEW.md §3）：破坏性数据操作无保护、失败路径静默、「单源」靠注释维持、每帧全量重建与主线程同步 I/O、隐式跨模块不变量、规则表无报警机制、竞技场模式是脆弱的隐式状态。
- 既有结构性工作已完成并移出台账（REVIEW.md §10）：god-file 拆分、`src/shared` 单源工程、超几何单源、热键 / 自启失败透出、战棋模拟输入补全（代码侧）、调度数据按对阵职业切片、计数器扩到 54 项。
- **未在 Windows 真机验证**（REVIEW.md §8）：`require(esm)` / asar / `<script type="module">` 跨目录引用、worker 在 asar 内加载、23 项新计数器与悬浮层重设计、战棋 `HERO_POWER` / `BATTLEGROUND_QUEST_REWARD` 真实日志形态、smoke。**下次 Windows 起一局构筑 + 一局战棋 + `npm run dist` 打包 smoke 是最高优先的验证项。**

## 裁决记录

| #   | 事项              | 裁决与现状                                                                                                                                                                                                        |
| --- | ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D1  | CI                | 2026-09-03：仓库私有 = 非免费 → **CI 已移除**（恢复版留存于 `ca826d8`，`git checkout ca826d8 -- .github` 可取回）。待重议：1102 用例无自动执行入口，`eslint.config.mjs:2` 仍写「CI 门禁」（REVIEW E-01 / Q3）     |
| D2  | docs 治理         | 只保留 ROADMAP.md + REVIEW.md 两份滚动维护；旧审阅文档已合并并删除，历史见 git                                                                                                                                    |
| D3  | 更新检查源        | 2026-09-03：收费即弃用 → **`UPDATE_REPO` 已清空**，设置页开关呈禁用态，404 静默逻辑保留备用（REVIEW E-07：整条链路与 8 个测试用例目前是死代码，要么可配置化要么下线）                                             |
| D4  | 热键/自启失败透出 | **已完成**（ctx 字段 + VM + 状态页 + 双语 i18n）                                                                                                                                                                  |
| D5  | 战棋模拟输入补全  | **代码侧已完成**（英雄技能 / 任务奖励 / 手牌 / 血宝石，全部日志可得，无需侧车）；真机日志复验待办。**新发现**：手动重摆 / 最佳站位的 IPC 路径完全没接这些输入（REVIEW B-02，待裁决 Q4）；手牌未按随从过滤（B-06） |
| D6  | 静态数据维护      | **已完成**半自动刷新（`refresh-archetypes` 草稿 + 对账）；`data/archetypes.json` 仍是补丁 36.2 快照，大补丁后需人工跑一遍（REVIEW §6）                                                                            |
| D7  | uncaughtException | **续命**（维持）。但 `onAppReady` 抛错会被续命策略接成无窗口僵尸进程（REVIEW M-02），需在 `whenReady().then()` 加 catch                                                                                           |

## 待办（按优先级；编号见 REVIEW.md §4）

### P0（数据安全，先做）

- [ ] M-01 首启一次性清洗：先备份、标记先于动作原子写、失败即放弃；并裁决 Q1「升级即清空全部战绩」是否保留
- [ ] D-01 战绩 5000 条破坏性截断：归档或分页层限量；裁决 Q2
- [ ] D-02 / D-09 `matches.json` 元素级损坏静默丢弃无备份；内容损坏后 compact 覆盖无提示无恢复入口
- [ ] T-02 + T-04 退出时挂起战绩丢弃；永久失败无限重试
- [ ] A-01 / A-25 侧车帧凭空建竞技场轮次；`clearCompletedRuns` 无备份

### P1（用户可见错误行为）

- [ ] 启动兜底三处：M-02（主进程 `onAppReady`）、R-02（主窗 `main()`）、O-02（悬浮层 `main()`）+ 渲染层全局 `unhandledrejection`
- [ ] 日志解析：L-01 本地玩家认定交叉校验（并补断言胜负的好友局用例）；L-02 catchup 失败隔离与透出；L-03 CONCEDED 守卫；L-21 战棋 oppName
- [ ] Tracker：T-01 合成快照手牌「获得」标记
- [ ] 竞技场模式：A-04 + A-06 + A-07（侧车 `undergroundActive` 回写 `run.mode`、`pickArenaMemoryDeck` 优先级、混模式时间窗）；同改 `arenaLive.test.ts:87`
- [ ] A-05 `get-arena-runs` 按 revision 缓存（实测 189 ms/次）
- [ ] 卡池：C-01 表级不变量（精确规则表内 id 禁走名称兜底）+ fixture 补真实卡名
- [ ] 战棋：B-01 + B-04 + B-02 同一链路（占位迭代、`activeJobId`、extras；裁决 Q4）；B-03 榜单昵称归一（用真实响应夹具重写测试）
- [ ] 渲染层：R-03 备份按钮永久禁用；R-04 卡图弹层并发重复区块；O-01 主播模式退出残留；O-04 + O-05 + O-06 指纹漏项；R-01 删除 `types.d.ts:317-687` 并对项目 `.d.ts` 跑 `--skipLibCheck false`
- [ ] 数据 / 云端：D-03 写盘失败不丢数据；D-04 `updatedAt` 倒退；D-05 构筑聚合 `CORE_` 归一；D-07 云缓存淘汰；D-08 卡库下载 single-flight + 可取消
- [ ] 主进程：M-03 每 8 秒 PowerShell（改为状态变化触发 + TTL）；M-04 每帧整份 state（先把 i18n 摘出单独通道）
- [ ] 侧车：A-02 + A-03 + A-08（缓存 rootFn / ProcMem / 模块信息，选秀重扫加退避）
- [ ] 工程：E-02 `files` 否定模式移到末尾 + 构建期断言；E-01 / Q3 决定 CI 或 pre-push hook

### P2（性能、结构债，按 REVIEW.md §9 第三、四批）

- [ ] 主线程与每帧：C-05 `countersVM` 记忆化；T-06 + T-07 + M-11 + M-19 重复 VM 计算；B-12 战棋 VM 深拷贝；O-07 计数徽章原位更新；D-06 + M-09 + A-14 启动同步 I/O 后移；L-06 + L-07 catchup 与实体表
- [ ] 单源：O-03 + R-14（裁决 Q5）；D-17 卡牌 id 归一单源；T-11 / C-04 死副本清理；R-16 `COUNTER_MODE_IDS` 三份
- [ ] 不变量：T-08 `DeckIndex` 封装；T-09 快照字段表单点化；O-12 `OverlayPos` 拆类型；B-13 IPC 层 fail-close
- [ ] 规则表：C-12 来源字段 + 一致性测试；C-06 `excludeSelf` 按 kind；C-07 两份「仅手动」表派生；C-10 `build-genpool` 离线 fixture 与 diff 报表
- [ ] 集成：A-16 + A-17 Twitch 心跳 / 退避 / 透出；A-18 OBS `allowRemote` 入口或提示；A-09 侧车 JSON 转义；A-10 + A-11 + A-21 侧车防御（跳数上限、visited、EOF 退出）
- [ ] 工程：E-03 `verify-production-build` 结构断言（含 worker 入口）；E-04 prune `.test-dist/shared`；E-05 `tsc -b`；E-06 eslint 账本机器化 + `prefer-const` / `no-useless-assignment` 升回 error；E-09 + E-10 死委托与无消费者导出；M-17 + M-18 + D-27 上帝对象与一行谓词包装
- [ ] lint 47 warn 还债（22 条 `no-misused-promises` 单独立项）

### P3（测试与真机）

- [ ] 渲染层最小行为测试：面板指纹切片抽纯函数做表驱动测试（REVIEW §5 ①）；jsdom 起步锁布局纯函数与排序
- [ ] 最小 electron 假模块，让 `registerAppIpc` 可逐条 invoke（§5 ③）
- [ ] 夹具：卡库真实卡名、Power.log 时间参数、好友局胜负断言、`PLAYING → CONCEDED`、BOM、持久 I/O 故障、元素级损坏、5000 截断去向
- [ ] 删除 `appSplit` / `testBuild` 源码文本锁（E-11）
- [ ] `overlayCounters.test.ts` 437 行单 test 按助手分组拆分（0 LOC）
- [ ] Windows 真机验证清单（REVIEW §8）

### 产品向（依裁决）

- [ ] 云端 API 防御层剩余一半：`readCacheStale` 只用于 `arena-meta-patch`，其余端点无过期降级；无端点格式漂移的主动探测 / 告警
- [ ] 计数器：23 项「未做」按需补（清单见 REVIEW §6）；修 C-02 / C-03 口径
- [ ] `mainWindows.ts` 9 个模块级 `export let` 收进 AppContext（REVIEW-09-02 S3）；CsHost / BgHost 面宽（S4）

## 明确非目标（维持）

收藏/成就/开包跟踪（扩大 ToS 风险面）· 云端回放库与对局上传 · Twitch 观众交互扩展 · 佣兵等退役模式 · 注入/写内存/自动操作。

## 维护提醒

- 炉石大补丁后：`npm run fetch-related`、`npm run refresh-archetypes`（人工合并草稿）；核对奥秘表 / poolRules / genpool / `BG_POOL_COPIES_BY_TIER` / `STANDARD_SETS` 新卡与轮换。
- typescript-eslint 支持 TS ≥7.1 后：撤销双 TypeScript 别名恢复单包（`eslint.config.mjs` 头注释）。
- 修复 REVIEW.md 中任一条后：删除该行并在其 §10 追加；不要留「已修」状态行。
