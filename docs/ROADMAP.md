# HearthMate 路线图（滚动维护，只记最新状态）

> 更新于 **2026-09-20**。本文只写「现在在哪、下一步做什么、已经定过什么」。
> 问题清单、待真机清单与已知差异在 [REVIEW.md](REVIEW.md)，两份文档是 docs 下仅有的滚动台账。

## 1. 当前状态

项目同时存在两条线，**Electron/TypeScript 版仍是生产版本**，Rust/Tauri 版是正在对齐中的重写。

| 线                    | 分支                | 位置                                                  | 门禁（本机实跑，Linux aarch64 4 核）                                                                                                   |
| --------------------- | ------------------- | ----------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Electron / TypeScript | `master`            | `src/main`、`src/renderer`、`src/shared`              | `npm test` **2019 / 2019**；`lint` / `lint:baseline` 0 error 0 warn；`format:check` 通过；`build`（含 `typecheck:dts` 与产物清单）通过 |
| Rust / Tauri v2       | `feat/rust-rewrite` | `crates/{hm-core,hm-data,hm-memory,hm-app,hm-golden}` | `cargo test --workspace --all-features` **1026 / 1026**（1 项手动基准 ignored）；`cargo fmt --check`、`cargo clippy -D warnings` 通过  |

两条线共用 `src/renderer`、`src/shared`、`locales/`、`data/`：重写只换 `window.api` 桥，前端不重写。

**Rust 版的对齐度**：49 条 IPC 命令全部登记并与前端 shim 的入参表逐条对拍；其中 1 条（`simulate-bg-battle`）
按裁决恒返回 `unsupported`，另有 4 条与 Electron 版存在行为差异。
金标对拍 `power` 域 421/421，`rules` / `deckstring` / `cards` / `cloud` / `matches` / `arena` / `time` / `counters` 各域全过。
逐项差异见 [REVIEW.md §3](REVIEW.md)。

**没有验过的**：Windows 真机的一切——跟窗、穿透、托盘、热键、内存读取、安装包、真实对局日志。
本机无 Windows、无炉石、无显示器，这一类结论一律不写进「已验证」。清单见 [REVIEW.md §4](REVIEW.md)。

## 2. 下一步

按依赖顺序，前一项不结案不开下一项。

1. **Windows 真机复验**（阻塞项，只能在真机做）。按 [REVIEW.md §4](REVIEW.md) 逐条走，
   每条记录版本、输入样本、预期、实际、日志或截图、操作者；「未观察到问题」不算结案。
   优先级：侧车与内存读取 → 跟窗与穿透 → 日志追赶与真实对局 → 系统集成 → 安装包。
2. **真实日志金标扩样**。当前只有一份真实地下竞技场日志与一份战棋 Duo 夹具，
   标准天梯局 / 观战局 / 断线重连 / 跨日会话全靠合成 DSL。这些是后续任何重构（含删 `src/main`）的唯一安全网。
3. **决定是否删除 `src/main`**。出口条件不变：§4 清单在 Windows 真机跑通。在此之前 TS 实现不动。
4. **§2 之后**：[REVIEW.md §2](REVIEW.md) 的未修复项与 §5 的界面待办按需排期，不阻塞上面三项。

## 3. 已完成的批次（不再跟踪，留作索引）

以下批次的问题条目已全部销项，原始审阅文档于 2026-09-20 并入 [REVIEW.md](REVIEW.md) 后删除，原文见 git 历史。

| 批次                    | 时间               | 内容                                                                 |
| ----------------------- | ------------------ | -------------------------------------------------------------------- |
| 十模块审阅 + 对抗复核   | 2026-09-09         | L / T / C / B / M / D / A / R / O / E 编号，裁决 Q1–Q9               |
| §4 残项收口             | 2026-09-10         | D-22 / A-18 / R-28 / O-03 / E-06                                     |
| N01–N17 正确性批次      | 2026-09-12         | 组卡英雄、卡组统计、竞技场解码完整度、设置写序、存储事务等           |
| 对抗审阅 X-01–X-07      | 2026-09-12         | 竞技场权威牌组自愈、夹具匿名化、清除内存挂起队列等                   |
| UI 改版三档 + 普通/专家 | 2026-09-13 ~ 09-15 | 设计令牌、皮肤引擎、`uiMode` 与 16 条收口                            |
| A01–A16                 | 2026-09-16         | 设置事务、皮肤换图顺序、备份完整性、语言回退等                       |
| R01–R06                 | 2026-09-17         | WAL 读失败拒压、坏档备份失败拒写、站位候选去重等                     |
| B01–B19                 | 2026-09-19         | 云表格式、留牌舞台、奥秘/任务判定、备牌递减等（B10/B19 不采纳）      |
| 全量审阅整改（WP-A~H）  | 2026-09-19         | 日志落盘、真跟窗、广播分片、Rust 侧车、规则表外置、渲染层 DOM 测试等 |
| Rust 重写波次 0 / 1 / 2 | 2026-09-19         | 五个 crate、金标脚手架、49 命令、引擎与存储装配                      |
| 文档整并与遗留修复      | 2026-09-20         | 见 [REVIEW.md §1](REVIEW.md)                                         |

## 4. 已有裁决（沿用）

改动这些需要重新拍板，不要在实施中顺手推翻。

| #   | 事项                 | 裁决                                                                                                                                                                                                                                                                 |
| --- | -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D1  | CI                   | GitHub Actions 免费额度内：`ci.yml` 覆盖全部分支（lint → baseline → format → test → build → dts，另加 Electron 内置 Node 作业与覆盖率产物）；`rust.yml` ubuntu 跑 fmt/clippy/test、windows 真编译并出 msi/nsis；`windows-verify.yml` 只在 dispatch / 每周 / tag 触发 |
| D2  | docs 治理            | 只保留 `ROADMAP.md` + `REVIEW.md` 两份滚动台账；`ui-design/`、`rust/00`~`02`、`侧车协议v2.md` 是规格与记录，不是台账。新一轮审阅的结论直接并进 `REVIEW.md`，不再新开编号文档                                                                                         |
| D3  | 更新检查源           | 「收费即弃用」；`UPDATE_REPO` 可配置（`HEARTHMATE_UPDATE_REPO` > `package.json hearthmate.updateRepo`，缺省空 = 不检查）                                                                                                                                             |
| Q1  | 升级即清空战绩       | 删除；改设置页「清除战绩」按钮：**渲染层 modal 二次确认**（唯一一道）→ 先备份 → 失败即放弃 → 清空                                                                                                                                                                    |
| Q2  | 战绩上限语义         | 2000 条滚动；最旧记录先追加到 `matches.archive.jsonl` 再移出活动集，归档失败不裁剪；归档可查（摘要 / 分页 / CSV 均有「含归档」档）                                                                                                                                   |
| Q5  | `src/shared/overlay` | 逐步 import；已拆为 `shared/overlay/{geometry,counters,bg,pop,fp}`，`src/shared/overlay.ts` 保留为再导出桶                                                                                                                                                           |
| Q6  | 侧车 `m_draftDeck`   | 保留非选秀读取，不建幽灵轮次，用 `arenaDeckFrameStats` 记录影响；**真机跑一段时间后再裁决是否去掉**                                                                                                                                                                  |
| Q8  | 战棋随从池份数       | T1–T7 = 15/15/13/11/9/7/5（Wiki 单一来源）；**待真机核对**                                                                                                                                                                                                           |
| Q9  | TypeScript           | 单包 `typescript@6.0.3`（typescript-eslint 8.70 上限 TS < 6.1）；支持 TS ≥ 7.1 后再升                                                                                                                                                                                |
| U1  | 普通 / 专家模式      | 「显示内容」只两档（简洁 / 标准）；设置深链**就地露出**那一组而非提示切模式；`defaultSettings` 必须与 `uiModeShowPatch('normal')` 逐键一致                                                                                                                           |
| U2  | 对手手牌逐张         | 普通 / 专家**两档都显示**——普通模式收敛的是推断辅助类信息，对手手牌是对局事实类                                                                                                                                                                                      |
| U3  | 留牌舞台             | 普通 / 专家都显示，战棋与竞技场不加隐藏门禁（B10 的「补门禁」建议不采纳）                                                                                                                                                                                            |
| U4  | 卡图铺法             | auto 100% 贴右等比；`.shade` 站点必须咬住 `--art-w`                                                                                                                                                                                                                  |
| U5  | `minimizeToTray`     | 缺省 `true`，但**只改 `defaultSettings`**，不加 v3→v4 迁移；`mainWindowCloseShouldHide` 要求托盘实例真的存在                                                                                                                                                         |
| U6  | 设计令牌旧名         | 只保留仍被 `var()` 引用的；旧名「永久保留」口径已作废                                                                                                                                                                                                                |
| R1  | 战棋战斗模拟         | **Rust 版不移植**（不引 Node / V8 / QuickJS）。`simulate-bg-battle` 恒 `unsupported`，悬浮层沿用既有 fail-close 展示                                                                                                                                                 |
| R2  | 用户数据格式         | Rust 版与 Electron 版**向后兼容**：settings / matches + WAL + archive / arena / decklib / quality / 卡库快照 / 云缓存全部沿用现有格式与路径                                                                                                                          |
| R3  | 迁移路线             | Tauri v2 + 保留前端（可行性评估的路线 A）；迁移期功能冻结，不并行大改                                                                                                                                                                                                |
| R4  | 提交历史             | 已推送的提交不 rebase、不 amend（B19）；信息不符的那次在后续提交里写清楚                                                                                                                                                                                             |

## 5. 明确非目标

收藏 / 成就 / 开包扫描、云端对局上传、Twitch 观众交互扩展、佣兵等退役模式、注入 / 写内存 / 自动操作，继续维持非目标。

跨归档全历史查询、界面与卡牌语言独立切换、新计数器扩展、公开发行签名与品牌图标，可另行按实际用途排序，
本轮不当作已授权必须实施的扩展，也不以此阻塞核心修复。

## 6. 维护提醒

- 大补丁后审核规则表 / 卡池 / 战棋份数 / 支持列表与原型库；夹具更新需要外部差异证据。
- 工具链升级单独立项，验证 eslint / TypeScript / Electron / Tauri 兼容性与 Windows 行为，不在修业务时顺手升全部依赖。
- 持久化变更采用带版本的向前迁移，旧数据先备份；回退方案必须包含数据形态，不能只回退代码。
- 业务修复先写能复现旧行为的测试，再改代码，确认测试从红变绿；格式与文档改动不需要镜像测试。
- 两条线都动到的改动（`locales/`、`src/shared`、`src/renderer`）要同时跑 npm 与 cargo 两套门禁，
  **顺序是先 npm 后 cargo，且 `npm run build` 之后必须补一次 `npm run stage:tauri`**：
  `build` 的 clean 步骤会连 `dist/tauri` 一起删掉，而 `tauri::generate_context!` 在**编译期**校验该目录，
  缺了就是 `hm-app` 直接编译失败（报错是 proc macro panicked，看不出跟 npm 有关）。
