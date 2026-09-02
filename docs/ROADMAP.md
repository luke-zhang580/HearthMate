# HearthMate 路线图（滚动维护，只记最新状态）

> 重建于 2026-09-02（旧 ROADMAP 随 `8ce6488` 删除；历史内容用 `git show 8ce6488^:docs/ROADMAP.md` 查）。
> 详细审阅与证据见 [REVIEW-2026-09-02.md](REVIEW-2026-09-02.md)。
> 原则不变：**纯本地日志优先**；云统计与只读内存侧车可关；不注入、不改内存、不自动操作。

## 当前状态（2026-09-02）

- 版本 0.9.0；83k 行 TS + 2.4k 行 C# 侧车；单测 1069 全绿（Linux/Windows 均可跑）；lint 0 error / 1168 warn（还债清单）。
- 远端已迁 GitHub（luke-zhang580/HearthMate）：CI 工作流已恢复（Windows 双 Node 矩阵 + 打包 smoke + 侧车校验），`UPDATE_REPO` 已配置（更新检查开关默认仍关闭，用户自选开启）。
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

- [x] D1 CI 恢复
- [x] D3 UPDATE_REPO 配置
- [ ] D4 热键/自启注册失败透出到状态页
- [ ] D5 侧车读取战棋手牌/英雄技能/任务奖励 → 模拟输入补全（读不到即维持现有 fail-close）
- [ ] D6 archetypes.json 等静态数据刷新脚本

### P2（低成本高收益）

- [ ] 超几何单源化（现有 `f1e675a` 数值平价绊线兜底；单源化需 IPC 契约调整）
- [ ] `buildState()` 副作用外移（main.ts:392,416 的网络刷新触发挪出快照构建）
- [ ] 9 处 `@deprecated` 别名清理
- [ ] lint warn 分批还债（配置注释里已声明策略）

### P3（结构性，多日工程）

- [ ] tracker.ts（2868 行）按职责再拆；appMatches.ts（1989 行）分节；main.ts onAppReady（380 行）拆步
- [ ] mainWindows.ts 模块级可变 `let` 收进 AppContext（REVIEW S3）
- [ ] 渲染层最小行为测试（jsdom 起步，先锁布局纯函数与排序）

### P4（产品向）

- [ ] 云端 API 防御层：static.zerotoheroes.com 快照兜底 + 格式探测（把"寄生风险"降为"过期降级"）
- [ ] 计数器广度按"日志可得"逐卡扩表（现 28 项 vs Firestone ~113）
- [ ] 调度数据按对阵职业切片（上游 JSON 已含 matchupInfo）

## 明确非目标（维持）

收藏/成就/开包跟踪（扩大 ToS 风险面）· 云端回放库与对局上传 · Twitch 观众交互扩展 · 佣兵等退役模式 · 注入/写内存/自动操作。

## 维护提醒

- 炉石大补丁后：跑 `npm run fetch-related` 与静态数据刷新脚本（D6 落地后）；核对奥秘表/池规则新卡。
- typescript-eslint 支持 TS ≥7.1 后：撤销双 TypeScript 别名恢复单包（eslint.config.mjs 头注释）。
