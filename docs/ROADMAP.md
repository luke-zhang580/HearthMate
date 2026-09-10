# HearthMate 路线图（滚动维护，只记最新状态）

> 2026-09-09 重写：与 [REVIEW.md](REVIEW.md)（唯一的审阅台账）配套。本文只记「现在做什么、按什么顺序、哪些已裁决」；问题的证据与修法在 REVIEW.md 按编号查（L/T/C/B/M/D/A/R/O/E-xx）。
> 原则不变：**纯本地日志优先**；云统计与只读内存侧车可关；不注入、不改内存、不自动操作。

## 当前状态（2026-09-10，`master` 已合入 `review-fixes` 并已推送）

- 版本 0.9.0；TS 非测试 58.3k 行 + 测试 43.8k 行（108 文件 / 1394 用例）+ C# 侧车 2.6k 行。`review-fixes`（2026-09-09 审阅台账的全部修复：10 个模块分支 + 第二波跨组收尾 + 工程收口 + 2026-09-10 §4 残项收口）**已合回 `master` 并已推送**（`origin/master` reflog：2026-09-10 03:20:09 update by push）；`fix/*` / `wave2/*` 分支与 `hm-wt/*` 工作树已清理。
- 门禁实跑：`npm test` 1394/1394、lint 0 error / 0 warn（账本清零）、`lint:baseline` 通过、tsc 单包 6.0.3（`noUnusedLocals` / `noUnusedParameters` 开启）0 错误、`typecheck:dts` 0 错误、format 通过、build 通过（含产物结构与打包面断言）、`audit --omit=dev` 0 漏洞。CI 已恢复（`.github/workflows/ci.yml`）；`master` 已于 2026-09-10 03:20 推送，该次 push 应已触发 CI，但**运行结果未在本机核实**（本机无 GitHub 凭据）。2026-09-10 新增 `.github/workflows/windows-verify.yml`：恢复 1486d9b 砍掉的 Windows 真机验证（单测 / build / `build:sidecar` csc 编译 / `npm run dist` / 便携版与 NSIS 静默装卸 smoke / 侧车清单与握手校验）。仓库保持私有、Windows runner 按 2 倍计费，故只在 `workflow_dispatch`、每周一次 `schedule` 与 `push tags v*` 触发，不进每次 push。
- 2026-09-09 审阅（2 条 P0、32 条 P1、约 120 条 P2、其余 P3）**已全部修复**，最后 5 条 P3 残项（D-22 / A-18 / R-28 / O-03 / E-06）于 2026-09-10 收口，REVIEW.md §4 已清空；只剩真机事项（§8）。七个系统性主题（§3）各自的「机制」已落地：备份先行与损坏三态回调、`AppState` 降级通道与渲染层全局兜底、单源 import + 源码锁、每帧记忆化与启动 I/O 后移、指纹切片纯函数化、规则表来源登记与夹具不变量、竞技场模式由侧车回写。
- **未在 Windows 真机验证**（REVIEW.md §8）：原有的 `require(esm)` / asar / worker / 23 项计数器 / smoke，加上本批次的 C# 侧车缓存改动、手动清除战绩对话框、跟屏 TTL、`contain: paint`、Q6 侧车影响度量、B-25 份数表。**下次 Windows：起一局构筑 + 一局战棋 + 一局好友局 + `npm run dist` 打包 smoke，并读状态页新增的几行（日志摄入 / 挂起战绩 / 存档问题 / 侧车帧统计）。**

## 裁决记录

| #   | 事项                 | 裁决与现状                                                                                                                                                                                                                                                                                |
| --- | -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D1  | CI                   | 2026-09-09 **改为 Q3 = b**：GitHub Actions 免费额度内最小工作流（ubuntu 单作业、master push / PR、concurrency 取消、`npm ci --ignore-scripts` → lint → lint:baseline → format:check → test → build → typecheck:dts）；本地 `git config core.hooksPath scripts/githooks` 可选启用 pre-push |
| D2  | docs 治理            | 只保留 ROADMAP.md + REVIEW.md 两份滚动维护；旧审阅文档已合并并删除，历史见 git                                                                                                                                                                                                            |
| D3  | 更新检查源           | 维持「收费即弃用」，但 E-07 已把 `UPDATE_REPO` 改为可配置（环境变量 `HEARTHMATE_UPDATE_REPO` > `package.json hearthmate.updateRepo`，缺省空 = 不检查）；更新链路与测试因此不再是死代码                                                                                                    |
| D4  | 热键/自启失败透出    | 已完成；同一通道本批次扩到 `logIngestError` / `pendingMatchWrites` / `storeIssues` / `twitchAuthError` / `obsRemoteBlocked` / `httpOverlayTokenReset` / `localUnresolved` / `arenaDeckFrameStats`                                                                                         |
| D5  | 战棋模拟输入补全     | 代码侧已完成；**Q4 = 做**：手动重摆 / 最佳站位随请求带 extras（B-02），手牌只收随从（B-06）；真机日志复验待办                                                                                                                                                                             |
| D6  | 静态数据维护         | 半自动刷新已完成；本批次加规则表 `src:` / `verified:` 登记与 `ruleTables.test.ts` 报警（C-12）、`build-genpool` 离线与幂等（C-10）；`data/archetypes.json` 仍是补丁 36.2 快照                                                                                                             |
| D7  | uncaughtException    | 续命维持；`whenReady().then(onAppReady)` 已加 catch（显式提示后退出，M-02）                                                                                                                                                                                                               |
| Q1  | 升级即清空战绩       | **删除**；改为设置页「清除战绩」按钮：确认框 → 先备份 `matches.pre-clear-<ts>.json` → 失败即放弃 → 清空（M-01）                                                                                                                                                                           |
| Q2  | 战绩上限语义         | **2000 条滚动**：最旧记录先追加到 `matches.archive.jsonl` 再移出活动集，归档失败不裁剪；活动集之外的历史靠归档文件与备份（D-01）                                                                                                                                                          |
| Q5  | `src/shared/overlay` | **逐步 import**：渲染层手抄副本清零，无生产消费者导出 151 → 0；2026-09-10 最后三个函数搬进 `src/shared`，渲染层不再有指向 `src/main` 的「同口径」注释（O-03）                                                                                                                             |
| Q6  | 侧车 `m_draftDeck`   | **保留非选秀读取**，代码侧不再建幽灵轮次，并用 `hs.memReader.arenaDeckFrameStats` 记录影响（A-01）；**真机跑一段时间后再裁决是否去掉**                                                                                                                                                    |
| Q7  | 好友局本地玩家认定   | **修**（L-01）：调度期揭示交叉校验，冲突不记战绩                                                                                                                                                                                                                                          |
| Q8  | 战棋随从池份数       | **对照当前版本重建**：15/15/13/11/9/7/5（T1 16→15，Wiki 单一来源），待真机核对（B-25）                                                                                                                                                                                                    |
| Q9  | 双 TypeScript 别名   | **已归一为单包 `typescript@6.0.3`**（typescript-eslint 8.70 上限 TS < 6.1）；`tsc` 由 TS 7 原生 0.8 s 变 TS 6 8 s，可接受；typescript-eslint 支持 TS ≥ 7.1 后再升                                                                                                                         |

## 待办（按优先级；编号见 REVIEW.md §4 / §8）

### P0：Windows 真机验证（REVIEW.md §8）

- [ ] 一局构筑 + 一局战棋 + 一局好友局（GT_VS_FRIEND，本地 PlayerID=2）+ `npm run dist` 打包 smoke；确认 `require(esm)` / asar / worker 加载。
- [ ] C# 侧车：A-02 / A-03 / A-08–A-13 / A-19 / A-21 / A-26 的缓存与退避在真机的行为（带宽、每帧耗时、退避是否生效）；`build-sidecar.ps1` 目录语义。
- [ ] 状态页新行是否按预期出现 / 隐藏：日志摄入（L-02 / L-20）、挂起战绩（T-02）、存档问题（D-02 / D-09）、侧车帧统计（Q6）、Twitch / OBS 拒连、本地玩家未判定（L-23）。
- [ ] Q6 数据：跑几局后按 `arenaDeckFrameStats` 决定是否去掉非选秀 `m_draftDeck` 读取；Q8：核对 `BG_POOL_COPIES_BY_TIER`。
- [ ] `clear-matches` 对话框、M-03 跟屏 TTL、M-13 smoke 覆盖面、M-23 `will-frame-navigate`、O-08 `contain: paint` 裁切、L-15 `product.db` 探测。
- [ ] 2026-09-10 收口项（REVIEW §8 第 8 条）：A-18 开关写回、R-28 带游标「加载更早」、D-22 `decks.json.wal` 追加 / 压缩 / 备份、E-06 `onAsync` 后按钮失败提示。
- [ ] 推送 `master` 让 CI 首跑。

### P1：残项（REVIEW.md §4）

无——A-18 / O-03 / E-06 / R-28 / D-22 已于 2026-09-10 收口（REVIEW §10）。

### P2：可选改进

- [ ] `npm run unused-exports` 全仓口径零 import 269 / 仅测试 322 个导出：按模块逐步收敛（第一批已做 `src/shared/overlay.ts`）。
- [ ] 最小 electron 假模块，让 `registerAppIpc` 可逐条 invoke（REVIEW §5 ③）；渲染层 jsdom 起步。
- [ ] 云端 API 防御层剩余一半：`readCacheStale` 只用于 `arena-meta-patch`，其余端点无过期降级；无端点格式漂移的主动探测 / 告警。
- [ ] 计数器：23 项「未做」按需补（清单见 REVIEW §6）。
- [ ] `mainWindows.ts` 模块级 `export let` 收进 AppContext；CsHost / BgHost 面宽。

## 明确非目标（维持）

收藏/成就/开包跟踪（扩大 ToS 风险面）· 云端回放库与对局上传 · Twitch 观众交互扩展 · 佣兵等退役模式 · 注入/写内存/自动操作。

## 维护提醒

- 炉石大补丁后：`npm run fetch-related`、`npm run refresh-archetypes`（人工合并草稿）；核对奥秘表 / poolRules / genpool / `BG_POOL_COPIES_BY_TIER` / `STANDARD_SETS` 新卡与轮换；改任一规则表后 `node scripts/build-rule-fixture.mjs` 重生成夹具，否则 `ruleTables.test` 报警。
- lint 账本：目前为空（2026-09-10 全部清零升 error）；若再降级某规则记账，warn 实测下降后 `npm run lint:baseline:write` 刷新，`npm run lint:baseline` 高于账本即失败。
- typescript-eslint 支持 TS ≥ 7.1 后：把 `typescript` 升到 7 并撤掉 `eslint.config.mjs` 头注释里的条件说明。
- 修复 REVIEW.md 中任一条后：删除该行并在其 §10 追加；不要留「已修」状态行。
