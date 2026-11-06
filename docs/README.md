# docs 文档索引

本目录的文档分四类：**台账**（只有 ROADMAP 一份，滚动维护）、**规格 / SOP**（随实现更新）、**执行清单与证据**、**归档**（固定版本的审阅快照与执行流水，只读）。约定沿用 [ROADMAP](ROADMAP.md) §4 D2 与 R25-11：每条未完成项只有一个主记录，历史成功不覆盖最新失败。

## 先看哪里

- 项目现在在哪、下一步做什么、还剩哪些问题：[ROADMAP.md](ROADMAP.md) §1–§3。
- 架构与 crate 分工：[rust/00-架构与阶段.md](rust/00-架构与阶段.md)；构建、出包与升级：[rust/02-装配现状与出包.md](rust/02-装配现状与出包.md) 与根目录 [README](../README.md) 的「开发」一节。
- 新扩展 / 大补丁上线：[rust/03-补丁日与规则维护.md](rust/03-补丁日与规则维护.md)。
- 在 Windows 真机上做验收：[Windows真机验收计划-2026-10-11.md](Windows真机验收计划-2026-10-11.md)。

## 文档一览

| 文档 | 类型 | 内容 | 维护方式 |
| --- | --- | --- | --- |
| [ROADMAP.md](ROADMAP.md) | 台账 | 当前状态、下一步、未完成项（§3）、已有裁决（§4）、明确非目标（§5）、维护提醒（§6） | 随工作更新；完成项从 §3 删掉，细节写提交说明；不记逐批流水 |
| [card-support-questions.md](card-support-questions.md) | 台账附件 | 全卡支持中无法从日志或权威资料确定的规则（Q1–Q22）及证据，每题五栏，文首有状态索引 | 结论确定后写在对应 Q 下并回写 ROADMAP §3.14；批次验证记录不写在这里 |
| [../bug.md](../bug.md) | 延期缺陷 | 用户决定择期修复的 B001 / B002 | 修复后删除对应条目 |
| [Windows真机验收计划-2026-10-11.md](Windows真机验收计划-2026-10-11.md) | 执行清单 | §0–§8 清单与准备，§9–§16 执行记录 | 结果填在条目的「结果」栏；新缺陷转入 ROADMAP §3 |
| [acceptance/wave-b-2026-10-14/](acceptance/wave-b-2026-10-14/INDEX.md) | 证据包 | 波次 B 缺陷 #7–#15 的脱敏日志、截图与索引 | 冻结 |
| [侧车协议v2.md](侧车协议v2.md) | 规格 | `HmReader` / 进程内内存读取的 JSON 协议（握手、帧、`diag`、`hsWindow`、`assemble`） | 协议字段变化时同步，并在 `crates/hm-memory` 升 `schema` |
| [rust/00-架构与阶段.md](rust/00-架构与阶段.md) | 规格 | 已定取舍、crate 划分与依赖方向、契约、事件与命令、金标口径、模块映射 | 架构变化时更新；§2.2 事件清单受 xtask 检查 |
| [rust/01-前端桥.md](rust/01-前端桥.md) | 规格 / 记录 | 宿主桥职责、Tauri 与 Electron 差异、状态流 Channel、装配与 CSP | r15 后实现在 hm-ui，文首注明仍适用的章节 |
| [rust/02-装配现状与出包.md](rust/02-装配现状与出包.md) | 规格 | 命令落地表、Windows 出包、候选补验、用户升级说明、与 Electron 版的差异 | 增删命令时同步 §2（受 xtask 检查） |
| [rust/03-补丁日与规则维护.md](rust/03-补丁日与规则维护.md) | SOP | 录真实日志、上线当天检查清单、要更新的文件与验证、金标扩样、回退 | 每次补丁维护后补充 |
| [rust/main-window-switch.md](rust/main-window-switch.md) | 记录 | 主窗切到 WASM、装配口径、CSP、回退方式（§4）与真机核对清单 | 冻结；代码注释引用 §4 |
| [rust/ts-test-ledger.md](rust/ts-test-ledger.md) | 记录 | TS 用例 → Rust 落点台账（TS 已在 r15 删除） | 冻结；代码注释引用其 G 编号与章节 |
| [ui-design/](ui-design/README.md) | 规格 | UI-DESIGN-SPEC v2.0、SCREENS、令牌与图标参考、v1 画板与截图、v3 原型与设计说明（2026-11-06 批准，待实施） | 视觉规范变化时更新 |
| [archive/](#归档) | 归档 | 已结案的审阅快照与执行流水 | 只读 |

## 归档

| 文档 | 内容 |
| --- | --- |
| [2026-11-06-工作区缺陷审阅.md](archive/2026-11-06-工作区缺陷审阅.md) | 2026-11-06 工作区缺陷审阅报告兼整改清单（**整改中**：状态列持续更新，收口后冻结） |
| [2026-11-06-技术债改进计划.md](archive/2026-11-06-技术债改进计划.md) | 2026-11-06 技术债、多余防御性代码与不可达代码的改进计划（**整改中**：状态持续更新，收口后冻结；裁决见 ROADMAP §4 D13） |
| [2026-10-整体审阅执行记录.md](archive/2026-10-整体审阅执行记录.md) | 原 ROADMAP §1 的 R25 逐批记录（10-18 ～ 10-29）、原 §3.12 RR 处理表、原 §3.13 审阅判断与 R25 逐项执行记录 |
| [2026-11-全卡支持执行记录.md](archive/2026-11-全卡支持执行记录.md) | 原 ROADMAP §3.14 首批至 R17 的逐批记录、R18 / R19 小结，以及原问题清单里的批次验证小节 |
| [2026-11-全卡支持证据索引.md](archive/2026-11-全卡支持证据索引.md) | 全卡支持的来源数据摘要、各批冻结候选与主收据的 SHA-256、关键计数（证据原件在本机 `target/`） |
| [review-remediation-2026-11-03.md](archive/review-remediation-2026-11-03.md) | 2026-11-03 非 UI 审阅整改清单 R01–R19、U01 与集中验证记录 |
| [dev-session-exit-2026-11-03.md](archive/dev-session-exit-2026-11-03.md) | 开发会话以退出码 101 结束的原因与修复（`Cargo.lock` 未同步 + Tauri CLI 的失败分类） |
| [review-implementation-2026-10-15.md](archive/review-implementation-2026-10-15.md) | 2026-10-15 Rust 重写分支审阅与实施方案（RR-01～RR-07） |
| [对抗性审阅-2026-10-11.md](archive/对抗性审阅-2026-10-11.md) | 2026-10-11 首个完整 Rust 版本的对抗性审阅（A01～A11、W01～W10） |
| [ui-design-REVIEW-CRITIC-2026-09-12.md](archive/ui-design-REVIEW-CRITIC-2026-09-12.md) | 对 FINAL-SPEC v1.0 的独立评审（规范已由 v2.0 取代） |

更早删除的 `REVIEW.md`、两份改进计划和两份独立审阅见 git 历史（删除前最后一版 `0130d221`）。

## 维护约定

- **只有 ROADMAP 是台账。** 新一轮审阅只把未完成项并入 ROADMAP §3；用户明确要求留存的固定版本审阅报告放进 `archive/`，文首写明基线与用途。
- **整改中的审阅报告或改进计划可以直接放在最终归档路径**，免得收口时再搬一次：文首写明基线、用途和「整改中」，期间只更新各条的状态，不改写发现正文；收口后改为「已冻结」，没修完的项并入 ROADMAP §3（或用户同意延期的进 `bug.md`）。每条尽量对应 ROADMAP 已有编号，不重复登记同一问题。
- **卡牌支持问题清单的写法。** `card-support-questions.md` 每题固定五栏：问题 / 已证实事实 / 当前口径 / 未决及所需证据 / 关联 B 编号。状态词只用五个：**已验收**（已实现且验收，没有未决项）、**部分验收**（已修，但仍有待确认项）、**待核实**（没有实现，只缺证据）、**待用户裁定**（需要用户拍板）、**已裁定**（用户已拍板口径，待实现或验收；验收后改为已验收）。文首状态索引与各题状态保持一致；批次流水移到归档执行记录。
- **逐批流水不进现行文档。** 每批的命令输出、失败重试与收据清单写进提交说明，必要时整份放进 `archive/`；ROADMAP 只保留结论、关键数字、剩余项和主收据路径。
- **证据留在本机忽略目录。** 日志与收据放 `target/`（如 `target/project-review-20261025/`、`target/card-support-20261103/`），不随仓库分发；文档只引用路径与 SHA-256。
- **不要改名或移动被代码引用的文档与章节。** 代码注释与 xtask 测试直接引用：`rust/00` §0.1 / §1 / §2.2 / §2.3 / §3 / §5.2、`rust/01` 文首、`rust/02` §2（xtask 校验）、`rust/03` §3、`rust/main-window-switch.md` §4、`rust/ts-test-ledger.md` 的 G 编号与 §0.4 / §6.2 / §8、`侧车协议v2.md`、`Windows真机验收计划-2026-10-11.md` §4、`ROADMAP.md` §3.8 / §5、`ui-design/tokens.css` 与 `ui-design/prototype/boards/*.html`（xtask 扫描）。
- **改动后自检。** 改 `rust/00` 或 `rust/02` 后运行 `cargo test -p xtask ipc_command_count_and_event_list_match_docs`；改 `ui-design/tokens.css` 或画板后运行 `cargo test -p xtask deleted_vars_never_reappear`。纯文档改动不会触发 `rust.yml`，这两项只能在本地跑。
- **表格不做空格对齐。** 单元格前后各留一个空格、分隔行写 `| --- |`；对齐填充会让长表格的体积成倍增加。
