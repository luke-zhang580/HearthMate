# HearthMate 路线图（滚动维护，只记最新状态）

> 重建于 2026-09-02（旧 ROADMAP 随 `8ce6488` 删除；历史内容用 `git show 8ce6488^:docs/ROADMAP.md` 查）。
> 详细审阅与证据见 [REVIEW-2026-09-02.md](REVIEW-2026-09-02.md)。
> 原则不变：**纯本地日志优先**；云统计与只读内存侧车可关；不注入、不改内存、不自动操作。

## 当前状态（2026-09-02）

- 版本 0.9.0；83k 行 TS + 2.4k 行 C# 侧车；单测 1101 全绿（2026-09-02 轮新增 15 用例，2026-09-03 计数器 / 悬浮层批再增 19）（Linux/Windows 均可跑）；lint 0 error / ~1180 warn（还债清单）。
- **2026-09-03 计数器扩表 + 悬浮层重设计**（82ca366 / 4955315 / 后续 overlay 提交）：计数器 31→54（对标 Firestone 81 项 impl，只收纯日志可得者）；奥秘候选带触发提示；我方手牌来源提示；悬浮层玻璃面板 / 职业色带 / 75s 回合预算条 / 计数器色调徽章。**悬浮层未在真机渲染**（本机无显示器，只过了 tsc / 类型契约 / prettier / i18n 扫描），新计数器仅合成夹具验证——下次 Windows 真机起一局构筑复核这两项。
- **2026-09-03 精简重构分支 `lean/2026-09-03`**（工作树 /home/vpsadmin/HearthMate-lean，领先 master 42 提交、+3.6k/−7.2k 行，未合入）：死代码/死再导出/14 个死 locale 键清理；测试目录关 no-floating-promises（lint warn 1,203→47）；测试夹具抽到 test/fixtures/（测试 −1.7k 行，89 文件）；13 处文件内去重与 CSS 死规则；**src/shared/ 单源化**——overlayCounters/bgTribes/types 及 stats/deckLibrary/arenaPickScore/bgSim 的镜像类型搬入独立 ESM 工程（references 引用、主进程经 require(esm) 加载），渲染层删掉 ~40 个手工副本与 59 个镜像接口（types.d.ts 1,465→687），typeContract 与第四个 tsconfig 删除，超几何单源化（P2 项关闭）。门禁：npm test 1102/1102、lint 0 error、build 绿。拆分已随 HM-E 完成（tracker 3172→1291、appMatches 1950→403、main.ts onAppReady 392→96、overlay* 分节）。
- 远端已迁 GitHub（luke-zhang580/HearthMate），经证实为**私有仓库**（匿名 API 404、带凭据 fetch 成功）。**2026-09-03 裁决**：N1/N2 放弃、cursor 分支不处理 → 按 D1/D3 原始条件分支执行：私有=非免费，CI 工作流已删除（恢复版留存于 git 历史 `ca826d8`，仓库公开后一条 `git checkout ca826d8 -- .github` 可取回）；`UPDATE_REPO` 清空（设置页更新开关呈禁用态；404 静默逻辑保留备用）。远端 `cursor/deep-review-*` 分支按裁决不合并、留置。
- **本地未推送提交积压中**（本机无 GitHub 凭据），推送后 CI 才有第一次运行。
- 功能域成熟度与竞品对照：见 REVIEW §2/§6。安全审计无 Critical/High：见 REVIEW §4。

## 裁决记录（2026-09-02，负责人）

| #   | 事项              | 裁决                                                                         |
| --- | ----------------- | ---------------------------------------------------------------------------- |
| D1  | CI 重建           | GitHub Actions 免费额度内重建 → **已恢复** `.github/workflows/ci.yml`        |
| D2  | docs 治理         | 新建本 ROADMAP，只记最新状态，滚动维护                                       |
| D3  | 更新检查源        | GitHub releases API 免费 → **已配置** `UPDATE_REPO`                          |
| D4  | 热键/自启失败透出 | 修复（HsVM + 状态页 + i18n）                                                 |
| D5  | 战棋模拟侧车补全  | **完整加上**（手牌/英雄技能/任务奖励入模拟输入，fail-close 不变）            |
| D6  | 静态数据维护      | 增加自动/半自动刷新脚本                                                      |
| D7  | uncaughtException | **续命**——保证记牌器继续可用，不突然终止（现状维持：记日志续命，smoke 例外） |

## 进行中 / 待办（按优先级）

### P1（裁决已批，本轮实施）

- [x] D1 按条件分支终局：仓库私有=非免费 → CI 移除、保持无 CI 现状（2026-09-03 裁决）
- [x] D3 按条件分支终局：收费即弃用 → UPDATE_REPO 清空；404 静默逻辑保留备用
- [x] D4 热键/自启注册失败透出到状态页
- [x] D5 战棋模拟输入补全——调研结论：**全部日志可得，无需侧车**（HERO_POWER/BATTLEGROUND_QUEST_REWARD 是日志符号类型，我方手牌本就在跟踪）；英雄技能/任务奖励/我方手牌/血宝石已入引擎。证据说明：HERO_POWER 与 BATTLEGROUND_QUEST_REWARD 两个 CARDTYPE 目前**只有合成夹具证据**（oppSummoned.test 的 HERO_POWER 也是同一合成助手拼的构筑行，仓库无任何真日志夹具），只能证明解析器认得该字符串，不能证明真机战棋 Power.log 如此标注——两者并列**均待真机日志复验**，读不到时缺省不影响旧行为；heroPower.used 取 HERO_POWER 实体 EXHAUSTED tag 镜像（「本回合已用」语义，同侪复审修正——累计次数语义会让引擎战斗内效果凭空触发），tag 缺失时 false 安全向
- [x] D6 refresh-archetypes 半自动刷新（草稿+对账；cloudId/规范名/核心卡重叠三级匹配）
- [x] D7 复核：smoke 不兜底；logWatcher tick 失败留痕（去重告警）；逐行隔离已有（powerLog.handleLine）

### 已裁决关闭（2026-09-03）

- ~~GitHub 仓库可见性~~：**放弃**——仓库维持私有，CI 移除、UPDATE_REPO 清空（见上）。
- ~~发版流程~~：**放弃**——不建发版作业；更新检查链路保留在代码中呈禁用态。
- ~~cursor/deep-review-* 分支~~：**不处理**——留置远端，不合并。

### P2（低成本高收益）

- [x] 超几何单源化（lean 分支 284e004：src/shared/hypergeom.ts 单实现，appSplit 平价锁改单源锁）
- [x] `buildState()` 副作用外移 → flushState（build 无网络副作用，触发节奏不变）
- [x] 9 处 `@deprecated` 别名清理（生产者/消费者/测试三端同步删）
- [ ] lint warn 分批还债（配置注释里已声明策略）

### P3（结构性，多日工程）

- [x] tracker.ts / appMatches.ts / main.ts onAppReady / overlay* 拆分（lean 分支 HM-E，2026-09-04）
- [ ] mainWindows.ts 模块级可变 `let` 收进 AppContext（REVIEW S3）
- [ ] 渲染层最小行为测试（jsdom 起步，先锁布局纯函数与排序）

### P4（产品向）

- [ ] 云端 API 防御层：static.zerotoheroes.com 快照兜底 + 格式探测（把"寄生风险"降为"过期降级"）
- [x] 计数器广度按"日志可得"逐卡扩表：2026-09-03 对标 Firestone 81 项 impl 新增 23 项（31→54，逐项对照表见 [COUNTERS-VS-FIRESTONE-2026-09-03.md](COUNTERS-VS-FIRESTONE-2026-09-03.md)）；余下的（附魔标签 / 内存 / 法术目标类：Kil'jaeden、Tyrande、Eliza、Protoss 减费、Sea Shanty、Bolner、英雄技能伤害等）日志不可得或需 CARD_TARGET，明确不做
- [ ] 新计数器 / 悬浮层重设计真机复验（Windows 起一局构筑：地标冷却 0→>0 计数、己回合受伤、洗入牌库、回合预算条与拉绳时点）
- [ ] 调度数据按对阵职业切片（上游 JSON 已含 matchupInfo）

## 明确非目标（维持）

收藏/成就/开包跟踪（扩大 ToS 风险面）· 云端回放库与对局上传 · Twitch 观众交互扩展 · 佣兵等退役模式 · 注入/写内存/自动操作。

## 维护提醒

- 炉石大补丁后：跑 `npm run fetch-related` 与静态数据刷新脚本（D6 落地后）；核对奥秘表/池规则新卡。
- typescript-eslint 支持 TS ≥7.1 后：撤销双 TypeScript 别名恢复单包（eslint.config.mjs 头注释）。
