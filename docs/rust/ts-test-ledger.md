# 悬浮层 / 共享 TS 用例 → Rust 落点台账

> r15-test-ledger（2026-10-08），供 r15-del-ovl-ts（S2：删悬浮层 TS + 共享 TS）与 r15-de-npm 删 `src/test/**` 时逐条核对。
> 依据：`impl/r15/IMPL-BRIEF-r15.md` §2.2–§2.5、§7（用户裁定 U1–U7）；r14 各包报告的「TS 用例 → Rust 落点」表；
> r13 `w3-test-port.md`（体例）；`r15-del-main-ts.md` §4（主窗那一半的台账）。
> 基线：int/r14 `0ba42029`。行号的口径：
>
> - 悬浮层 55 个文件（§2）按 int/r14；
> - 47 个非 w4 认领文件（§4）按 prep `e474d390`（主窗 TS 删除后的形状），只有 `ciWorkflows` / `uiSizeBudget` / `overlayEngineTrial` / `cascadeSmokeSummary` 四个按 int/r14（这几份在 prep 之后才改过或新增）；
> - Rust 行号按本包头提交。
>
> 用例名比行号可靠：r15-rebase-main 合并 prep 后行号会动，核对时以用例名为准。
>
> **r15 现状（2026-10-10，wp15/ledger，基线 `d207e510`）：TS 用例已于 r15 全部删除。** 预备栈先删 / 收窄主窗与悬浮层专用用例
> （`5ba26201` / `3240f9fa`，悬浮层那一半的删除记录见 §9），de-npm 第 0 步 `69dee951` 删掉其余 44 个用例文件（删前 45 个文件、
> grep 词法计数约 429 条顶层 `test(`），npm 清单随 `3b299438` 删除，`src/test/**` 已无法运行。唯一残留的
> `src/test/hmUiBootJs.test.ts`（r15b 新增、不在 `69dee951` 的删除清单里；4 条用例已由 hm-browser TSPORT-B-01～03 接替，§10）
> 已于 `1627d598` 删除，`src/test/` 目录已不存在。§0 的条数是删前的规约口径，保留作历史；`a559ba34` 之后改动的 16 个文件逐用例去向见 §10。

## 0. 结论

### 0.1 悬浮层 53 条缺口（规约 §2.4）

| 类  | 条数 | 处置                                                                                                              |
| --- | ---- | ----------------------------------------------------------------------------------------------------------------- |
| L   | 16   | 16 条补登记。其中 6 条（G01 / G08 / G09 / G11 / G12 / G14）的既有用例只覆盖了一部分 TS 断言，缺的点本包补成新用例 |
| V   | 5    | 补原生用例 4 条（G17 / G18 / G19 / G21），核实已覆盖 1 条（G20）                                                  |
| D   | 6    | 删前：原生 3 条（G23 数据 + 源码锁、G25 / G26 源码锁），D2 探针待补 3 条（G22 / G24 / G27，G27 另有源码锁）。现状：这几条源码锁已全删（A10 W-ovl / L3）；原生留 G23 数据、G25 判定 + 行为、G26 取词键、G27 判定；DOM 半边 G23 → hm-browser `A10-W-01`、G26 → `A10-W-21`（G25 的弹层 / 图例收起另有 `A10-W-24`）；D2 探针：G27 → hm-browser `A10-W-29`、G25 DOM 终态 → `A10-W-30`（hb-pg `f1531bac`）；G22 / G24 无 hm-browser 场景，行为由 hm-ui 单测覆盖、指向见 §3.1 现状列（NEW-r15c-ledger-01）。逐条见 §2.3 |
| R   | 1    | 登记随功能删（G28），附理由；同一条 TS 用例里的 `counterBadgeTitle` 另有宿主落点                                  |
| C   | 23   | 只登记现状：12 条文本层、11 条依赖层叠。U4 = A，交 r15-css-locks。G36 的逻辑半边本包已补原生                      |
| X   | 2    | 只登记；r15-contract-rs 已合入（`f67726ae`，Race 夹具 + 两条用例）                                                    |

另外：

- 表内只落 D2 的 19 条，登记见 §2.7，同交 r15-css-locks 分流；
- D2 探针原待补 **4 条**：P-G16b、P-G22、P-G24、P-G27；另建议 1 条 P-G25（§3）。现状（r15d 回写）：P-G27 / P-G25 已由 hm-browser `A10-W-29` / `A10-W-30` 落地（hb-pg `f1531bac`，经 `ca11583f` 合入）；P-G16b 由 `A10-W-25` 销项；P-G22 / P-G24 无场景，行为由 hm-ui 单测覆盖（§3.1 现状列，NEW-r15c-ledger-01）；G26 的 DOM 半边当初未单列探针，已由 hm-browser 场景 `A10-W-21` 补上（§2.3）；
- 对等审计（w4-parity-audit-a / b / c）的 P3，按 r14-ovl-fix-a / b / c 核对后只剩 C-46 余项未修，登记为「已知、r16」（§6.1）。

### 0.2 非 w4 认领的 47 个文件（457 条，规约 §2.5）

| 状态       | 工具 17 个 | 共享层 25 个 | 锁类 5 个 | 合计    |
| ---------- | ---------- | ------------ | --------- | ------- |
| 已有       | 55         | 103          | 1         | **159** |
| 已有·名    | 8          | 28           | 0         | **36**  |
| 部分       | 15         | 18           | 0         | **33**  |
| 运行期     | 9          | 2            | 1         | **12**  |
| 随删       | 32         | 56           | 2         | **90**  |
| 待迁·css   | 4          | 25           | 55        | **84**  |
| 待迁·xtask | 29         | 3            | 0         | **32**  |
| D2         | 0          | 6            | 5         | **11**  |
| 合计       | 152        | 241          | 64        | **457** |

条数与规约 §2.5 一致。规约的条数是按 prep 数的：prep 删掉了 12 个文件里的主窗用例（例如 `rendererShared` 29 → 19），那部分的台账在 `r15-del-main-ts.md` §4.3；另外 `ciWorkflows` / `uiSizeBudget` 用的是 int/r14 的条数（各比 prep 多 1 / 2 条）。

删 `src/test` 之前**必须先落地**的是「待迁」两类（127 条）：

- 待迁·css 84 条归 r15-css-locks；
- 待迁·xtask 原 43 条（r15-xtask-finish 销 11 条：下面 8 条 + Q1 188 / E-13 346 / IR2-B-11 382，余 32 条；表里已改）里，与 TS 无关、只是用例写在 TS 里的 Rust / 文档 / 配置锁有 8 条（toolchainConfig 337 / 421 / 529、rustLintAttrs 35、proxyPacHint 87、uiSizeBudget 409、buildManifest 331、installerHardening 271），漏迁就是静默丢锁；其余 35 条是工作流锁（ciWorkflows 13 条等）、test-floor / pre-push、golden-diff 的 git 端到端、U3 = B 的 smoke 包，以及几条扫描面要从 TS 换成 hm-ui 的锁。

### 0.3 本包新增的 Rust 用例：16 条

hm-ui 14 条、hm-core 2 条。全部只追加在已有 `#[cfg(test)] mod tests` 的末尾，生产代码零改动。清单见 §5。

### 0.4 r15 删除之后（2026-10-10 补）

- TS 用例总数：0（删前口径见上；残留文件 `hmUiBootJs.test.ts` 已于 `1627d598` 删除，见文首）。
- `a559ba34` 之后改动的 16 个文件（审阅切换闸门 A1）：逐用例 37 条，(a) 有理由删除 9、(b) 已有等价 15、(c) 新移植 13（xtask
  `locks::ts_port_ci` 8 条用例承接 8 条、hm-browser 场景 TSPORT-B-01～04 承接 5 条），另有 1 处只改注释不计。明细见 §10（r15d：#10 / #11 原记 b，所指用例已随 `9e79072f` 删，改 a）。
- 删前仍「待迁·xtask」、`69dee951` 删 TS 时没有落点的 13 条工作流 / 配置锁（ciWorkflows 8 条、toolchainConfig Q1 / IR-G2-03 / Q2
  3 条、installerHardening E1-11 183 / IR2-J-16 240 2 条）：已由 tsport-c（`7594620a`，报告 `impl/r15/reports/tsport.md`「tsport-c」节）
  移植为 `xtask/src/locks/ts_port_wf.rs` 16 条用例（E1-01 拆 3 条、Q2 拆 2 条），§4.2 / §4.3 对应行已改「已有」。唯一残项：
  IR2-H-08（ciWorkflows 334）的 TS 原文还读 `crates/hm-data/tests/matches_volume.rs`，锁基准单页 `PAGE = 200`（`:147`）与三个探针；
  tsport-c 只移植了工作流半边（`ts_port_wf.rs:533`），`.rs` 源码锁超出该包读取面未移植，全仓无替代。被锁的是 `#[ignore]` 基准参数、
  不是出货行为 → 待定（登记 r16：在 `matches_volume.rs` 内自锁 `PAGE` 或并进 `ts_port_wf`）。
- 删 TS 后**仍无落点**的（NEW-r15c-ledger-02、NEW-r15c-denpm-05 / -07，r15d 补列）：
  - goldenDiffCheck 7 条 git 端到端（§4.2 goldenDiffCheck 458 / 492 / 533 / 569 / 689 / 757 / 883，另 4 条「部分」的端到端半边）：
    `golden_diff.rs` 只有纯函数单测，`audit_history` / `judge_merge` 无临时仓端到端；原兜底的 `scripts/xtask-parity.sh` 两版对跑随
    de-npm 删除；分界标记字面量 `RAW_STRICT_MARKER` / `DIFF_STRICT_MARKER`（`golden_diff.rs:50` / `:52`）原由 `constants_match_js`
    锁，`d942cc46` 删 JS 对拍时一并删了。理由：xtask 化时按「靠两版对跑」留空，对跑退场后没人接；golden-diff 是发版门禁工具
    → 待定（登记 r16：新建 `xtask/tests/golden_diff_audit.rs`，见 §4.2 goldenDiffCheck 表后的建议）。
  - notices IR-G3-04 模板占位分支（§4.2 licenseNotices 177）：`notices_problems`（`notices.rs:584`）的占位分支无单测；运行期
    `cargo xtask notices --check` 只对仓库现有声明生效，现有声明不含占位时该分支走不到 → 待定（登记 r16）。
  - D1-10 渲染层不写死全角标点（§4.3 · 189）：TS 扫描面是渲染层源码，随 TS 删；hm-ui 源码字符串的同类扫描未建 → 待定（登记 r16，
    可并入 `crates/hm-ui/src/source_gate_tests.rs`）。
  - IR-G1c-05 race.* 覆盖卡库全部种族（§4.3 rendererR5Units 43）：只有战棋白名单那一半有锁（`xtask/src/locks/dom_i18n.rs:51`
    `every_bg_tribe_has_race_copy`）；卡库里可收集卡的其余种族无覆盖锁，缺键时竞技场协同标签回退原 slug
    （`crates/hm-data/src/arena/draft_view.rs:423`），不致命 → 待定（登记 r16）。
  - verify-restore 的 `EXPECTED` 清单（IR-C-10，§4.2 verifyRestore 23 / 42）：原由 `expected_files_match_js` 与 JS 版对拍锁，
    `d942cc46` 删后一度无用例断言；r15d（d-size `f80224e3`）已补回 → 已有：`verify_restore.rs:266 expected_list_is_locked`
    （逐项锁清单）、`:283 expected_matches_hm_data_sources`（核对 hm-data 用户目录文件名真源）。
- 悬浮层引擎开关 `overlayEngine` 的宿主侧删除（§4.2 overlayEngineTrial、§9）：`wp15/ovl-engine-rm` `030ce782` 已合入，
  `crates/hm-app/src/windows.rs:65` 的 `OVERLAY_PAGE` 现为 hm-ui 悬浮层页 `overlay.html`。

## 1. 记号

| 状态       | 含义                                                                                                                    |
| ---------- | ----------------------------------------------------------------------------------------------------------------------- |
| 已有       | Rust 用例已覆盖，核到了断言                                                                                             |
| 已有·名    | 按用例名或模块定位到 Rust 用例，没有逐断言核对                                                                          |
| 部分       | Rust 覆盖了其中一部分，另一部分的去向写在说明里                                                                         |
| 随删       | 断言对象只存在于 TS / npm 里，删掉后就不存在了；理由写在说明里，有 Rust 对应物的一并写出                                |
| 待迁·css   | CSS / 文案 / HTML 文本层的源码锁。U4 = A，交 r15-css-locks 迁成 `cargo test -p xtask` 原生用例                          |
| 待迁·xtask | 工作流 / 配置 / Rust 源码 / 文档锁，或工具逻辑的端到端，xtask 侧还没有对应；默认交 r15-xtask-finish，别的包在说明里写明 |
| 运行期     | 没有单测，由 xtask 子命令在 CI / pre-push 上对仓库实物执行兜底                                                          |
| D2         | 只能在浏览器里验证（DOM / 层叠 / 焦点 / 多窗口），落 D2 或真机                                                          |

**新增** = 本包新写的 Rust 用例（§5）。

## 2. 悬浮层 55 个文件（233 条）：53 条缺口逐条销项

范围与方法见规约 §2.2：`src/test/{overlay*,bg*,cardRowTipDom,soloPanelSurfaceSkin,r7UiBOverlayDom}.test.ts` 去掉 `overlayEngineTrial`，共 55 个文件、233 条叶用例。
其中 180 条在 r14 各包的「TS 用例 → Rust 落点」表里能对上（161 条落原生 / 宿主用例，19 条只落 D2），出处见 §2.8。下面是剩下的 53 条。

TS 行号按 int/r14 `0ba42029`，与规约用的 `78bad444` 相同（两者之间只改了 `bg/tiles.rs`、`stage/mod.rs` 两个 Rust 文件）。

### 2.1 L：已有 Rust 用例，补登记（16）

核对时发现 6 条的既有用例只覆盖了 TS 断言的一部分（G01 / G08 / G09 / G11 / G12 / G14）。本包把缺的那几个点补成新用例（§5），所以这 16 条现在都是完整覆盖。

| #   | TS 用例（文件:行）                                                            | Rust 用例                                                                                                                                                                                                                                                                                                                                                                                                                               | 核对结论                                                                                                                                                                                             |
| --- | ----------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| G01 | `overlayCounters:622` 回合计时预算：75 s 拉绳、最后 20 s 预警、进度封顶       | `crates/hm-ui/src/overlay/deck/turn.rs:458 timer_tone_progress_and_tick_alignment`；**新增** `:613 budget_tone_and_progress_boundaries_match_ts`                                                                                                                                                                                                                                                                                        | 既有用例只取 10 / 55 / 75 秒，新增的补上 54.9 / 74.9 两个边界、`TURN_BUDGET_SEC` = 75，以及 -5 / NaN 归 0                                                                                            |
| G02 | `overlayCounters:652` oppHandSource：偷来的牌优先                             | `crates/hm-core/src/opp_panel.rs:754 opp_hand_source_prefers_stolen`；`crates/hm-ui/src/overlay/opp/hand.rs:592 markers_and_stolen_source`                                                                                                                                                                                                                                                                                              | 五个断言 1:1                                                                                                                                                                                         |
| G03 | `overlayCounters:597` counterHostNeedsRefit                                   | `crates/hm-ui/src/overlay/geometry.rs:1716 small_helpers`（1717–1719 三行）                                                                                                                                                                                                                                                                                                                                                             | 三个断言 1:1（Rust 签名是 `(count, height)` 元组）                                                                                                                                                   |
| G04 | `overlayCounters:746` spareFoldKey / overlayFoldFamily                        | `crates/hm-contract/src/overlay.rs:278 spare_fold_key_and_family`                                                                                                                                                                                                                                                                                                                                                                       | 六个断言 1:1                                                                                                                                                                                         |
| G05 | `overlayCounters:763` autoExpandKeys：专家 / 锁定态只展开没展开过的键         | `crates/hm-core/src/overlay_vm.rs:367 auto_expand_expert_and_locked_only_fresh_keys`                                                                                                                                                                                                                                                                                                                                                    | 1:1                                                                                                                                                                                                  |
| G06 | `overlayCounters:788` autoExpandKeys：备牌与我方手牌两族永不自动展开          | `overlay_vm.rs:407 auto_expand_never_reopens_spare_or_hand_families`                                                                                                                                                                                                                                                                                                                                                                    | 1:1                                                                                                                                                                                                  |
| G07 | `overlayCounters:807` autoExpandKeys：普通模式进入对局时展开一次              | `overlay_vm.rs:434 auto_expand_normal_mode_on_leaving_wait`                                                                                                                                                                                                                                                                                                                                                                             | 五段 1:1                                                                                                                                                                                             |
| G08 | `overlayFp:304` turnTickDelayMs：对齐整秒、跨秒恰好翻转                       | `turn.rs:458`；**新增** `turn.rs:629 tick_delay_matches_ts_vectors_and_never_drifts`                                                                                                                                                                                                                                                                                                                                                    | 既有用例用的是小数值起点；新增的照搬 TS 的真实量级起点，补上差 1 ms、起点 0 等同缺省、逐跳累加 5 跳不漂移                                                                                            |
| G09 | `overlayFp:295` turnProgressScale：0–100 → 0–1，非有限归 0                    | `geometry.rs:1716 small_helpers`（1751–1753）；**新增** `geometry.rs:1909 turn_progress_scale_ports_ts_vectors`                                                                                                                                                                                                                                                                                                                         | 既有用例只有 50 / 250 / NaN；新增的补 0 / 100 / 140 / -5                                                                                                                                             |
| G10 | `overlayFp:447` oppCreatedLinkKeySet / cardLinkedToOppSet                     | `crates/hm-core/src/deck_panel.rs:1285 link_keys_in_both_directions`（第二段，1320–1349）                                                                                                                                                                                                                                                                                                                                               | TS 的输入（CORE_A / B / VAN_C / D）与五个断言 1:1，含空 id 不联动                                                                                                                                    |
| G11 | `overlayPanelsIrDom:404` UI-07 `data-halo`，浅色预设按钳制后的值判            | `crates/hm-ui/src/overlay/phase.rs:486 calib_halo_and_font_scale`（阈值）；`crates/hm-contract/tests/skin.rs:902 panel_alpha_clamp_and_literal_css_floor`、`:2033 skin_frame_vm_matches_the_injector`（象牙 .4 → .55）；**新增** `phase.rs:588 halo_follows_the_clamped_light_alpha`                                                                                                                                                    | 规约要求核实是否含浅色钳制分支。既有用例里两段是分开测的（判光晕只给数、钳制只测钳制），新增的把「钳制 → 判光晕」接起来，并用源码锁锁住 `data-halo` 读的是皮肤 VM 里钳过的 `panel_alpha`。不转 V     |
| G12 | `overlayR5Dom:323` IR-F-15 `--overlay-font-scale`                             | `phase.rs:486`（`font_scale_var`）；**新增** `phase.rs:610 font_scale_var_writes_js_numbers`                                                                                                                                                                                                                                                                                                                                            | 新增的锁注入串（1.15 / 0.9 / 1、坏值按 1）、`13 × 1.15 → 15 px` 同源，以及 `--overlay-font-scale` 写的是 `font_scale_var(s.overlay_font_scale)`                                                      |
| G13 | `overlayR5Dom:614` IR-G1c-03 卡组胜率切片名（卡组侧）                         | `deck_panel.rs:1457 meta_notes_cover_sample_and_cloud_slices`                                                                                                                                                                                                                                                                                                                                                                           | 渲染整句断言「传说-钻石 · 过去 7 天」，切片名已本地化、不含 slug；`cloud_slice_label`（`deck_panel.rs:576`）表外原样                                                                                 |
| G14 | `overlayR5Dom:684` IR-G1c-04 `wrSliced=false` / 样本少 / 留牌胜率按自己的切片 | `deck_panel.rs:1457`（① 切片命中、② 回落总表）；`crates/hm-core/src/overlay_stage.rs:822 tip_carries_name_keep_line_source_note_and_sample`（④ 留牌格）；**新增** `deck_panel.rs:2056 unreliable_wr_line_marks_low_sample`（③）                                                                                                                                                                                                         | ③「wrReliable=false 胜率行标样本少」此前没有用例（代码在 `deck_panel.rs:431`），已补                                                                                                                 |
| G15 | `overlayStageLowSampleDom:24` 三选一段与调度段                                | 宿主 `crates/hm-data/src/arena/draft_view.rs:1213 offer_tip_parts_follow_ts_order_and_number_formats`、`:1272 stage_note_and_list_sub_differ_when_context_missing`；hm-ui `overlay/arena/stage.rs:624 low_sample_head_rows`、`:524 stat_cells_carry_tone_class_and_shape`（▲▼）、`:566 offer_stage_package_cells_and_redraft_line`（舞台下方注记）；`overlay/stage/mulligan.rs:345 low_sample_and_no_data_cells_match_ts_dom`（调度段） | 规约写的 `stage::tests::low_sample_head_rows` 实际在 `overlay::arena::stage::tests`。三选一段的 ○ / 样本少 / 样本量 / 2.4k 压缩 / ▲▼ / 注记，以及调度段的 ○ / 5.2k / 12 / 无数据不挂 ○，都能逐条对上 |
| G16 | `overlayColdReportDom:41` IR-F-01 首帧必发                                    | `crates/hm-ui/src/overlay/hit.rs:374 lock_sync_follows_ts_branches`（首帧未锁、无指针 → `Recompute(None)`）；`:423 observed_attributes_match_ts_filter`                                                                                                                                                                                                                                                                                 | 前半句 1:1。后半句「面板变化后矩形跟着更新」是 DOM 行为，探针见 §3.3 P-G16b，真机 O02                                                                                                                |

### 2.2 V：疑似已覆盖，核实或补原生用例（5）

| #   | TS 用例                                                                           | 结论                                                                                                                                                                                                                                    | Rust 用例                                                                                                                                                                                                                                                          |
| --- | --------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| G17 | `overlayCounters:884` DECK_KNOWN_SOURCE_I18N 五个取值一个不缺                     | **补原生**。`decorate_known` 的 `match` 对枚举穷尽，少一支编不过，但线上字面量全集和键名形状此前没有断言                                                                                                                                | **新增** `crates/hm-core/src/deck_panel.rs:2081 deck_known_source_covers_five_wire_literals`：五个变体序列化成 `copied / dredge / joust / reveal / shuffledByMe`，各自落到 `overlay.deckKnown.<字面量>`                                                            |
| G18 | `overlayFp:327` turnTimerShouldRun：局外 / 关计时 / 无起点都停                    | **补原生**。hm-ui 没有同名纯函数：秒表组件 `TurnClock` 只在 `TurnModel.clock` 为真时挂上（`turn.rs` `TurnLine` 的 `clock_on`），卸载时清定时器，所以门控就是 `turn_model` 的 `clock` 位。既有 `turn_model_three_modes` 只覆盖了部分组合 | **新增** `turn.rs:650 clock_gate_ports_turn_timer_should_run`：TS 的六个向量逐条                                                                                                                                                                                   |
| G19 | `overlayEntryDom:228` 教练行 F2-02：热键说成「显示 / 隐藏整个悬浮层」并带实际按键 | **补原生**。既有 `deck/waiting.rs:376 waiting_card_content_and_signature` 用的是测试字典，插值对、措辞没锁                                                                                                                              | **新增** `crates/hm-ui/src/overlay/deck/waiting.rs:469 coach_line_names_the_toggle_overlay_hotkey_with_real_dict`：真字典下第三行带 `Ctrl+Shift+H`、说「整个悬浮层」、不说锁定；留空走 `noHotkey`；`tools.lockHint` / `tools.lockedToast` 不说「Alt+H / 热键解锁」 |
| G20 | `overlayHudDom:223` B2-21 兆示 / 延系 / 拉法姆按协同出现，字段缺省按 0            | **核实已覆盖**，登记                                                                                                                                                                                                                    | `crates/hm-core/src/counters/badges.rs:1204 b2_21_herald_kindred_rafaam`：无协同不出、有协同 2 / 「野兽 火焰」/ 3/9、Always 缺省 0 / 0 / 0/9，三段 1:1                                                                                                             |
| G21 | `overlayR5Units:172` IR-F-11 竞技场局奥秘标题不写「(全卡池)」                     | **补原生**。宿主 `opp_panel.rs:1750 live_secrets_title_count_and_float_gate` 锁了竞技场局接 `overlay.secretsArenaNote` 这个键，没锁两份字典里的措辞                                                                                     | **新增** `crates/hm-ui/src/overlay/hud/secrets.rs:597 arena_secret_note_says_arena_pool_in_both_locales`。TS 用例末尾那条「overlayHud.ts 注释不再说狂野全集」是 TS 注释锁，随删                                                                                    |

### 2.3 D：DOM 行为（6）

| #   | TS 用例                                                              | 处置                                                                                                                                                                                                                                                                                      | 落点                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| --- | -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| G22 | `overlayHandHighlightDom:157` ① 我方手牌逐张成行、⑦ 费用变化原位改写 | **无 hm-browser 场景，单测覆盖**（§3.1 P-G22 现状列）。① 的数据面已有：`crates/hm-ui/src/overlay/deck/hand.rs:303 hand_row_maps_source_cost_and_turn`（「2←4」、宝石角标、标记、键值表）、`:338 drawn_card_has_no_mark_and_shows_entry_turn`、`:263 hand_keys_follow_card_identity`（行键 = 卡 id + 同 id 第几张；原 `hand_rows_are_keyed_for` 已随 A10 L4 `6ea8f926` 删）。⑦「同一节点、文本原位变」只有 DOM 能证 | ⑦ 的行为锁：`hand.rs:288–293`（卡 id 序列不变只改费用 → 键原样、`changed=false`，keyed `<For>` 据此保节点）；DOM 节点同一性无 hm-browser 场景（NEW-r15c-ledger-01）。原探针交 r15-d2-ovl。说明：`HandRow` 是 `move \|\| row.get().map(...)`，按 tachys `reactive_graph/mod.rs:60-74`，闭包自己的依赖变了会走 `value.rebuild(&mut state)` 原位改；只有父级换闭包时才「新建 + 卸旧」（`:77-83`）。所以预期探针能过                                                                                                                                                                                                                                                                                                                                                                                           |
| G23 | `overlayHandHighlightDom:370` 调度舞台评分块带 `data-card-id`        | **原生** + **D2**（数据 + hm-browser 场景）                                                                                                                                                                                                                                               | 数据一半：`crates/hm-ui/src/overlay/stage/mulligan.rs:492 cell_card_id_is_the_host_card`（三格 `card_id` 取自宿主）。DOM 一半：原 **新增** 的源码锁 `widget_root_carries_card_id_around_the_stats` 已在 A10 W-ovl 删除，由 hm-browser cascade-smoke 场景 `A10-W-01`（`crates/hm-browser/src/smoke/wovl.rs:407 w01`）替代：真 DOM 里每格评分块的 `closest('[data-card-id]')` 是 `#mulligan-options` 直接子节点 `section.mulligan-card-widget`，`data-card-id` 依次等于宿主下发的卡牌 id。悬停容器表登记 `#mulligan-options` → `.mulligan-card-stats` 由 `geometry.rs:1030 d1_02_hover_containers_hit_blocks_are_in_the_whitelist` 锁 |
| G24 | `overlayHudDom:293` IR2-H-17 / R7-X2 秒表每跳只改文本节点            | **无 hm-browser 场景，单测覆盖**（§3.1 P-G24 现状列）。模块头说明 `turn.rs:1-7`，观察面常量 `hit.rs:50 OBSERVED_ATTRS`                                                                                                                                                                                        | 不重发 `overlay_set_ignore`：`crates/hm-ui/src/overlay/hit.rs:52`（矩形集合变化才发）+ `geometry.rs:1869 ignore_send_dedup`；文本跳秒不改矩形集合。characterData / childList 计数无场景（NEW-r15c-ledger-01）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| G25 | `overlayPanelsIrDom:235` IR-F-06 锁定翻转收起大图 / 图例 / 工具弹层  | **原生**（判定 + 行为用例），DOM 终态由 hm-browser `A10-W-30` 锁（§3.3 P-G25）                                                                                                                                                                                                                             | 判定 `phase.rs:584 lock_flip_ignores_first_frame`（首帧与解锁不收）；热键一路 `crates/hm-ui/src/overlay/hotkey.rs:243 toggle_lock_reacts_by_flip_direction`（`hotkey_reaction`：按翻转前的锁定值当场收工具弹层 / 图例 / 卡牌大图 / 自绘说明，解锁方向亮工具条）；设置回推路径在「刚锁上」那一帧收。原 **新增** 源码锁 `lock_paths_collapse_floating_pops` 已删（A10 L3 `ffd6b641`，抽纯函数改行为用例），「三者真的 hidden」的 DOM 终态由 hm-browser `A10-W-30`（`crates/hm-browser/src/smoke/wovl_pg.rs:238 w30`，hb-pg `f1531bac`）锁                                                                                                                                                                               |
| G26 | `overlayPanelsIrDom:438` UX-3 锁定角标本地化说明，窗壳 `data-locked` | **原生**（取词键）+ **hm-browser 场景**（DOM 半边，`A10-W-21`）                                                                                                                                                                                                                           | `crates/hm-ui/src/overlay/tools.rs:671 lock_badge_keys_exist_in_both_dictionaries`：取词键 `overlay.lockBadge.{tip,aria}` 两份字典都有、非空。原 **新增** 源码锁 `lock_badges_and_data_locked_follow_ux3` 已删（A10 L3 `ffd6b641`，标记写法类反向锁）：卡组 / 对手 / 战棋三块面板各恰好一枚 `button.lock-badge`、开标签挂 `data-tip` / `aria-label`、`html[data-locked]` 随锁定而独立窗摘掉，这一半 DOM 终态由 hm-browser cascade-smoke 场景 `A10-W-21`（`crates/hm-browser/src/smoke/wovl_lock.rs:266 w21`，hb-lock-l5）锁：推帧锁定后三块面板各恰好一枚 `button.lock-badge`、露出个数 = 显示中的面板数，`data-tip` / `aria-label` 取自 `overlay.lockBadge.{tip,aria}` 且随切语言换词，`html[data-locked]` 随锁定 / 解锁翻转，点角标只写一次 `clickThroughLocked: false`                                                                                                                                                                                                |
| G27 | `cardRowTipDom:23` 卡名没截断不出 tip、悬停期间摘 title、截断才出    | **原生**（判定）+ **hm-browser 场景**（`A10-W-29`，§3.3 P-G27）                                                                                                                                                                                                                                           | `crates/hm-ui/src/overlay/tip.rs:782 name_tip_only_when_truncated_and_title_is_restored`（`truncation_hides`：`data-tip-overflow` 只在内容真被截断时放行；`title_to_restore`：暂存的原生 `title` 只在锚点此刻没有 `title` 时装回），另 `:753 native_title_writes_on_the_anchor_only_restash`。原 **新增** 源码锁 `name_tip_only_when_truncated_and_title_is_stashed` 已删（A10 L3 `ffd6b641`，抽纯函数改行为用例）。量宽（`scrollWidth <= clientWidth`）与悬停只能在浏览器里测，由 hm-browser `A10-W-29`（`crates/hm-browser/src/smoke/wovl_pg.rs:178 w29`，hb-pg `f1531bac`）测                                                                                                                                                      |

### 2.4 R：随功能删（1）

| #   | TS 用例                                                                         | 理由                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| --- | ------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| G28 | `overlayFp:264` countersPatchPlan（none / values / rebuild）+ counterBadgeTitle | TS 每帧算「全同 / 只数值变 / 集合或顺序变」再决定整建还是原位改。hm-ui 的徽章是按 id 的键控列表，每枚徽章的各字段是独立 Memo（`crates/hm-ui/src/overlay/badges.rs` 模块头第 9 行与 `Badge` 组件）：集合不变只改 `.counter-val` / 提示，结构上不存在「三选一」的决策，所以纯函数随功能删。「只数值变不重建」由 D2 framemut 判（w4-d2 §4 的每帧 DOM 变更数 ≤ TS）。同一条 TS 用例里的 `counterBadgeTitle`（「疲劳 · 2\n下次伤害」）不随删，落在宿主 `crates/hm-core/src/counters/badges.rs:1562 label_tip_and_tone_of_a_badge` |

### 2.5 C：CSS / 文案源码锁（23），只登记现状

U4 = A（2026-10-08 用户裁定）：文本层的 CSS / 文案锁由 **r15-css-locks** 迁成 `cargo test -p xtask` 原生用例（`wp15/r15-css-locks`），依赖层叠的登记为 D2。本包不迁移，只把每条读什么、是否依赖层叠列出来，供 r15-css-locks 分流。

「层叠」= 用例经 `cascade()` / `allSamples()` 在 happy-dom 里对 overlay.html 精简 body 算计算样式；「文本」= 只读 CSS / locales 原文做正则或算术。

| #   | TS 用例（文件:行）                                                | 读什么                                          | 层叠 / 文本 | 备注                                                                                                                                                                                            |
| --- | ----------------------------------------------------------------- | ----------------------------------------------- | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| G29 | `overlayDimRowsContrast:476` IR2-F-08 奥秘浮窗已排除行 ≥3:1       | overlay.css + tokens.css 经 `allSamples()` 采样 | 层叠        | 算术部分可用令牌值重算                                                                                                                                                                          |
| G30 | `overlayDimRowsContrast:500` IR2-F-09 战棋行尾场均 ≥3:1           | 同上                                            | 层叠        | 同上                                                                                                                                                                                            |
| G31 | `overlayDimRowsContrast:525` 反证：修前的 .5 / .32 确实 <3:1      | 同上 + overlay.css / tokens.css 原文            | 层叠        | 反证锁，与 G29 / G30 同迁                                                                                                                                                                       |
| G32 | `overlayPlacement:65` D-8 锁定态拖柄淡出、拉伸把手收起            | overlay.css                                     | 文本        | 选择器那一半已有 `geometry.rs:1006`                                                                                                                                                             |
| G33 | `overlayPlacement:138` UI-06 面板高度上限按缩放前坐标写           | overlay.css                                     | 文本        | 算法那一半已有 `geometry.rs:1052 ui06_base_scale_and_effective_scale`                                                                                                                           |
| G34 | `overlayPlacement:417` IR-F-02 独立面板窗整窗兜底可拖             | overlay.css                                     | 文本        |                                                                                                                                                                                                 |
| G35 | `overlayPlacement:430` IR-F-03 独立面板窗的设置提示文案           | locales                                         | 文本        |                                                                                                                                                                                                 |
| G36 | `overlayR5Units:38` IR-F-12 告警行正文不硬截                      | components-overlay.css + locales                | 文本        | 逻辑那一半本包已补原生：**新增** `crates/hm-ui/src/overlay/deck/mod.rs:542 alert_text_is_never_hard_truncated`（英文三条长告警整句进 `.txt`）。剩 CSS 那一半（nowrap + ellipsis + min-width:0） |
| G37 | `overlayR5Units:146` IR-F-19「右下角」/ 三条解锁路径文案          | components-overlay.css + locales                | 文本        | 与 G19 的锁定提示断言有重叠（G19 只锁「不说 Alt+H」）                                                                                                                                           |
| G38 | `overlayR5Units:249` IR-F-14 推荐胶囊高度随 vh                    | overlay.css + components-overlay.css            | 文本        |                                                                                                                                                                                                 |
| G39 | `overlayR5Units:292` IR-F-10 收口 chip 上限整行宽                 | overlay.css                                     | 文本        |                                                                                                                                                                                                 |
| G40 | `overlayR7Units:252` IR2-F-15「上次战斗」标题行对齐               | `cascade()`                                     | 层叠        |                                                                                                                                                                                                 |
| G41 | `overlayR7Units:259` IR2-F-16 独立竞技场窗胜率格 ≥34px            | `cascade()`                                     | 层叠        |                                                                                                                                                                                                 |
| G42 | `overlayR7Units:307` IR2-F-10 / F-23 解锁态工具条常显、锁定态锁标 | `cascade()` + locales                           | 层叠        |                                                                                                                                                                                                 |
| G43 | `overlayR7Units:353` NEW-overlay HUD 图标描边                     | `cascade()`                                     | 层叠        |                                                                                                                                                                                                 |
| G44 | `overlayR7Units:406` IR2-F-10 / F-23 静止态图标与开锁角标 ≥3:1    | skin 令牌对比度                                 | 文本        | 纯算术，可直接复用 hm-contract skin 对比度函数                                                                                                                                                  |
| G45 | `overlayR7Units:431` R9-X1 默认态 HUD 胶囊恒有 `--hm-chip-bg` 底  | `cascade()`                                     | 层叠        |                                                                                                                                                                                                 |
| G46 | `overlayR7Units:481` R9-X1 HUD 胶囊单色图标 ≥3:1                  | tokens.css + skin 令牌                          | 文本        | 纯算术                                                                                                                                                                                          |
| G47 | `overlayR7Units:527` IR2-F-11 次级小字 9px 兜底公式               | `cascade()`                                     | 层叠        |                                                                                                                                                                                                 |
| G48 | `overlayR7Units:542` IR2-F-12 未知牌「?」宝石用正文色             | `cascade()` + tokens.css                        | 层叠        | 对比度那一半可算术                                                                                                                                                                              |
| G49 | `overlayR7Units:563` IR2-F-20 底栏单行不折、奥秘行卡名留 6 字     | `cascade()`                                     | 层叠        |                                                                                                                                                                                                 |
| G50 | `overlayR7Units:582` IR2-F-21 战棋今日一行英文数量位置            | locales                                         | 文本        |                                                                                                                                                                                                 |
| G51 | `overlayR7Units:591` IR2-F-17 / F-13 文案                         | locales                                         | 文本        |                                                                                                                                                                                                 |

另：`overlayR7Units:271` IR2-F-24 与 `:287` IR2-F-22 两条的非 CSS 那一半已有落点（`tools.rs:587 tool_buttons_match_overlay_html`、`stage/hand_markers.rs:1298 handle_label_follows_window_tracking`），CSS 那一半都用 `cascade()`，同样交 r15-css-locks 分流。

小计：文本 12 条（G32–G39、G44、G46、G50、G51），层叠 11 条（G29–G31、G40–G43、G45、G47–G49）。

### 2.6 X：外部真源对拍（2）

本包只登记。r15-contract-rs 已交稿（`wp15/r15-contract-rs` `9520d4e7`，待合入）：把 reference-data 3.0.211 的 `Race` 表固化成夹具 `crates/hm-core/tests/fixtures/reference-data-race.json`，用例在新的集成测试 `crates/hm-core/tests/bg_tribes_reference.rs`。合入前，现有 `crates/hm-core/src/bg/tribes.rs:134 race_ints_round_trip` 只是 Rust 内部往返。

| #   | TS 用例                                                                                    | 落点（r15-contract-rs）                                                                                   |
| --- | ------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------- |
| G52 | `bgTribes:49` B-17：Rust `BG_TAG_RACE_INT` 与 `@firestone-hs/reference-data` Race 逐值一致 | `b17_tag_race_ints_match_reference_data`                                                                  |
| G53 | `bgTribes:66` CR-16 / B3-17：ABERRATION 进白名单，TAG_RACE 整型 126                        | `cr16_aberration_is_126_and_unmapped_tribes_have_no_int`（宿主那一半；`tribesForDisplay` 那一句属渲染层） |

升级 reference-data 时用 `refresh_fixture_from_race_js`（设 `HM_REFDATA_RACE_JS`）刷新夹具（规约风险 13）。

### 2.7 表内只落 D2 的 19 条

规约 §2.3 把这 19 条与 C 类并列交 U4。U4 = A 后同样交 r15-css-locks 分流（文本层迁 xtask、层叠留 D2）。

| 文件                     | 条数 | 用例                                                                                                                                                                                                                             | 现落点（出处）                                                                                              |
| ------------------------ | ---- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `overlayUiLocks`         | 10   | D2-06 战棋英雄名对比度、浅色底片名单、D2-04 HUD 胶囊折行、D2-08 环境行换行、IR-F-10 环境区单列、UI-07 不用 backdrop-filter、UX-3 + IR2-G-04 锁定角标是 `<button>`、UI-18 forced-colors、D2-23 文字弹层定宽、D1-13 低样本不降透明 | 全是 CSS / HTML 源码锁，D2 截图（w4-frame §6.2）。其中「锁定角标是 button」：取词键有原生（G26），DOM 那一半由 hm-browser 场景 `A10-W-21` 锁（本包当初补的原生源码锁已在 A10 L3 删除） |
| `overlayPanelToneSkin`   | 4    | IR2-F-01 深面板上可读（按组合参数化）、镜像组合不回退、令牌与 A / B 段逐字相同、反证                                                                                                                                             | D2 contrast-sweep `fix5e-*`（w4-shell 表 125 行）                                                           |
| `soloPanelSurfaceSkin`   | 3    | IR-H2-02-r1 独立窗面色继承、IR-H2-02-r2 卡名 ≥4.5:1（参数化）、石板 + 浅色不回退                                                                                                                                                 | D2 contrast-sweep `fix5e-*solo*`（w4-shell 表 130 行）                                                      |
| `overlayDimRowsContrast` | 2    | 450 IR2-F-08 卡组 / 对手已用尽行、555 核算用的宿主节点与 overlay.html 一致                                                                                                                                                       | 层叠采样，D2                                                                                                |

### 2.8 其余 180 条：r14 各包表内的出处

逐条表在 r14 各包报告里，删 TS 时按下面的出处核对，本台账不重复抄。

| 出处                     | 文件                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| w4-frame                 | `overlayFrameDom` 8 / 8；`overlayR7Dom` 的 frame 部分                                                                                                                                                                                                                                                                                                                                                                  |
| w4-stage                 | `overlayOppHandMarkersDom` 5 / 5、`overlayOppHandDenseDom` 5 / 5                                                                                                                                                                                                                                                                                                                                                       |
| w4-zoom                  | `overlayCardPopPoolDom`                                                                                                                                                                                                                                                                                                                                                                                                |
| w4-opp-b                 | `overlayGraveDom`、`overlayBoardDom`                                                                                                                                                                                                                                                                                                                                                                                   |
| w4-opp-a                 | `overlayOppDom`、`overlayOppGuessDom`、`overlayOppHeaderDom`、`overlayOppArchetypeCloudDom`                                                                                                                                                                                                                                                                                                                            |
| w4-deck                  | `overlayDeckDom`、`overlayDeckArenaWrDom`、`overlayIngestAlertDom`、`overlaySessionRecapDom`、`overlayTodayBgSplitDom`、`overlayWaitingDom`、`overlaySoloWaitingDom`、`overlaySoloSettleDom`、`overlayProb`（宿主）                                                                                                                                                                                                    |
| w5-bg                    | `bgOverlayDom`、`bgPinsDom`、`bgOfferDom`、`overlayBg*`                                                                                                                                                                                                                                                                                                                                                                |
| w5-arena                 | `overlayArenaAssistDom`                                                                                                                                                                                                                                                                                                                                                                                                |
| w4-tools                 | `overlayNextDeck*`、`overlayTipDom`、`r7UiBOverlayDom`                                                                                                                                                                                                                                                                                                                                                                 |
| w4-shell                 | `overlaySkin*`、`overlaySoloEntryDom`、`overlayModules`                                                                                                                                                                                                                                                                                                                                                                |
| 多包                     | `overlayR7Dom` 7 / 7：分属 frame、tools、badges、opp-a / opp-b、arena                                                                                                                                                                                                                                                                                                                                                  |
| 有缺口文件里没缺的那部分 | `overlayCounters`、`overlayFp`、`overlayR5Units`、`overlayR7Units`、`overlayPlacement`、`overlayDimRowsContrast`、`overlayPanelsIrDom`、`overlayR5Dom`、`overlayHandHighlightDom`、`overlayHudDom`、`bgTribes`、`overlayColdReportDom`、`overlayEntryDom`、`overlayStageLowSampleDom`、`cardRowTipDom` 的其余用例，见 w4-badges / w4-geom / w4-deck / w4-opp-a / w4-opp-b / w4-stage / w4-tools / w4-zoom / w5-bg 各表 |

## 3. D2 探针清单（交 r15-d2-ovl）

### 3.1 总表

| 探针   | 对应缺口   | 必需 / 建议 | 判据一句话                                                                       | 现状（r15d 回写，`7160783b`） |
| ------ | ---------- | ----------- | -------------------------------------------------------------------------------- | --- |
| P-G16b | G16 后半句 | 必需        | 冷启动不碰鼠标就上报含 `#deck-panel` 的矩形，面板变化后再报一次新集合            | 销项：hm-browser `A10-W-25`（`crates/hm-browser/src/smoke/wovl_hit.rs:315 w25`：首帧即发；关 / 开面板、拖动后宿主最后矩形 = DOM） |
| P-G22  | G22 ⑦      | 必需        | 只改费用的两帧之间，`[data-my-hand]` 行是同一节点，宝石与右端文本原位变          | 无场景。行为由 hm-ui 单测锁：`crates/hm-ui/src/overlay/deck/hand.rs:288–293`（`hand_keys_follow_card_identity`：卡 id 序列不变只改费用 → 键原样、`changed=false`，keyed `<For>` 据此保节点） |
| P-G24  | G24        | 必需        | 秒表空转 5 s：每秒 characterData ≤ 2、childList 0，没有新的 `overlay_set_ignore` | 无场景。`crates/hm-ui/src/overlay/hit.rs:52`（矩形集合变化才发 `overlay-set-ignore`）+ `crates/hm-ui/src/overlay/geometry.rs:1869 ignore_send_dedup`（值不变不重发）；文本跳秒不改矩形集合 |
| P-G27  | G27        | 必需        | 短名悬停不出 `#hm-tip` 且 `title` 暂摘、移开装回；长名（截断）悬停出 tip         | 已落：hm-browser `A10-W-29`（`crates/hm-browser/src/smoke/wovl_pg.rs:178 w29`，hb-pg `f1531bac`） |
| P-G25  | G25        | 建议        | 钉住大图 / 开图例 / 开工具弹层后推锁定帧，三者全 hidden；无翻转的帧不收          | 已落：hm-browser `A10-W-30`（`wovl_pg.rs:238 w30`，同上） |

NEW-r15c-ledger-01（P3，验收方定级）：P-G22 / P-G24 没有 hm-browser 场景，也没有 D2 结果记录；验收方核定行为未失去覆盖，缺的是台账指向，
现状列即该指向。节点同一性、MutationObserver 计数这类 DOM 级判据仍只能由场景或真机证，日后补场景按 §3.3 判据写。

### 3.2 共同约定

- 两个构建都跑：`--build wasm` 与 TS 对照 `shots-r14-ovl-ts`。TS 那边就是原 TS 用例的行为，用来确认探针本身没写错。
- 计数口径沿用 `keep/ovl-framemut.mjs`：MutationObserver 记 childList + attributes + characterData，排除替身字体 link。
- 夹具是静态 VM（w4-d2 §5-5）：涉及「两帧之间只改一处」的探针，用 tauri 替身直接推两帧手写 `state`（或热帧），不要依赖设置联动重算。
- 「推帧」= 替身向本窗口 Channel 发一帧；「等两帧」= 两次 `requestAnimationFrame` 之后再读 DOM。
- 替身要记下 `overlay_set_ignore` 的每次调用参数，P-G16b / P-G24 都要读它。

### 3.3 逐条

**P-G16b：冷启动上报与面板变化后更新（overlayColdReportDom:41 后半）**

1. 夹具：构筑对局，有卡组，`clickThroughLocked: false`；页面加载后不发任何指针事件。
2. 等两帧，读替身记下的最后一次 `overlay_set_ignore`：`rects` 非空，且有一项与 `#deck-panel.getBoundingClientRect()` 四舍五入后相等（`hit.rs` `rounded_rect` 口径）。
3. 推一帧让卡组面板消失（例如 `deck` 置空且不在预览，或热键收起卡组面板）；等两帧。
4. 判据：之后又有一次新的 `overlay_set_ignore`，其 `rects` 不再含原 `#deck-panel` 那一项。真机 O02 复核。

**P-G22：我方手牌费用原位改写（overlayHandHighlightDom:157 ⑦）**

1. 夹具：构筑对局，`deck.hand` 三张（H1 / H2 / H3），H2 `cost: 3`、`baseCost: 5`、`costDelta: "down"`。
2. 记下 `n = document.querySelector('#deck-body .row[data-my-hand][data-card-id="H2"]')`，开始 framemut 计数。
3. 推一帧，只把 H2 改成 `cost: 2`（`baseCost` 仍 5）；等两帧。
4. 判据：
   - `document.querySelector(同一选择器) === n`；
   - `n.querySelector('.gem').textContent === '2'`，`n.querySelector('.cnt').textContent === '2←5'`，`.gem` 的 class 含 `cost-down`；
   - 这一帧内 `#deck-body` 子树的 childList 记录为 0。

**P-G24：秒表每跳只改文本（overlayHudDom:293）**

1. 夹具：构筑对局，我方回合，`settings.showTimer: true`，`game.turnStartedAt = now − 10 000`，`matchStartedAt = now − 120 000`。
2. 等秒表出现，然后 5 s 内不推任何帧；对 `<html>` 子树开 MutationObserver（childList、attributes、characterData、subtree）。
3. 判据：
   - 每秒 characterData 记录 ≤ 2（`[data-part="turn"]`、`[data-part="match"]` 两个文本节点）；
   - childList 记录 = 0；
   - attributes 只允许 `#turn-progress` 的 `style`（`--p`）、`#turn-elapsed` 的 `data-sig` / `data-tip-kv` / `title`，以及跨预警档时 `#turn-elapsed` 与 `.turn-progress` 的 `class`；
   - 窗口内替身没有收到新的 `overlay_set_ignore`（`style_moves_rects` 判 `#turn-progress` 的 style 写入不会挪矩形，不重采）。
4. TS 构建同样跑一遍作基线（TS 用例原样的判据）。

**P-G27：卡名截断才出 tip（cardRowTipDom:23）**

1. 夹具：卡组面板两行，一行短名（如「火球术」），一行长名「炎术士弗林·烈焰吞噬者」；面板宽度取出厂值，确保长名被省略号截断（先断言 `scrollWidth > clientWidth`，否则探针不作数）。
2. 短名：指针移到 `.name` 中心，等 400 ms（> 350 ms 显示延迟）。判据：`#hm-tip` 仍 hidden；该 `.name` 当前没有 `title` 属性。指针移出后，`title` 等于卡名。
3. 长名：同样悬停 400 ms。判据：`#hm-tip` 显示，文本含完整卡名。
4. 对照：一个没有 `data-tip-overflow` 的 `data-tip` 节点（如工具条按钮）照常出 tip。

**P-G25（建议）：锁定翻转收起浮层（overlayPanelsIrDom:235）**

1. 夹具：构筑对局，`clickThroughLocked: false`，卡组两张牌。
2. 三轮，每轮先推一帧解锁，再分别：点卡组面板 `[data-tool="legend"]` 开图例；点 `[data-tool="adjust"]` 开 `#deck-tools-pop`；点一行卡牌钉住大图（`#card-pop.is-pinned`）。然后推 `clickThroughLocked: true` 帧，等两帧。判据：对应浮层 hidden。
3. 锁定热键：钉住大图后，替身先发 `overlay-hotkey {action:"toggle-lock"}`、不推帧。判据：大图当场 hidden。
4. 反例：钉住后推一帧仍 `clickThroughLocked: false`。判据：大图仍显示。

## 4. 非 w4 认领的 47 个文件（457 条）

### 4.1 范围

规约 §2.5 的三组：工具 17 个（152 条）、共享层 25 个（241 条）、锁类 5 个（64 条）。汇总见 §0.2。
条数按 r15-rebase-main 合并 prep 之后的形状数：prep 已删掉的主窗用例不在这里（见 `r15-del-main-ts.md` §4.3），int/r14 在 prep 之后新增的 `ciWorkflows` 1 条、`uiSizeBudget` 2 条、`overlayEngineTrial` 8 条、`cascadeSmokeSummary` 2 条都算在内。

### 4.2 工具 17 个（152 条）

去向总原则（规约 §2.5、§3.1）：JS 脚本有 xtask 对等的，TS 用例落到对应的 xtask 单测；JS 删掉后 TS 用例随之删除。
xtask 侧只有纯函数单测、没有端到端用例的地方，原来靠 `scripts/xtask-parity.sh` 两版对跑兜底。de-npm 删掉 parity 之后，这部分就是缺口，表里记为 **待迁·xtask**。

#### `goldenDiffCheck.test.ts`（22）→ `xtask/src/tasks/golden_diff.rs`

| TS 行 | TS 用例                                             | 状态       | Rust 落点 / 说明                                                                                                                                                           |
| ----- | --------------------------------------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 92    | EN-13c：仓库里的 BLESS.allow 可解析且无语法错误     | 运行期     | `cargo xtask golden-diff --audit`（rust.yml / pre-push）每次都解析仓库清单，语法错就红。没有单测，建议在 golden_diff tests 里补一条读 `fixtures/golden/BLESS.allow` 的用例 |
| 99    | EN-13c：BLESS.allow 语法                            | 已有       | `golden_diff.rs:1407 bless_allow_syntax`                                                                                                                                   |
| 122   | EN-13c：审计计划——无金标变动跳过                    | 已有       | `:1432 plan_skips_docs_and_flags_offenders`                                                                                                                                |
| 133   | EN-13c：审计计划——清单没随本次提交等算越界          | 已有       | 同上                                                                                                                                                                       |
| 161   | EN-13c：raw 行放行 JSON 比对管不到的文件            | 已有       | `:1465 raw_does_not_cover_modified_comparable_json`；`:1432`（events.jsonl）                                                                                               |
| 177   | IR-G-01：raw 不放行修改过的 vm.json / records.json  | 已有       | `:1465`                                                                                                                                                                    |
| 228   | EN-13c：规则编译与手工模式同口径                    | 已有       | `:1488 rule_compile_matches_subtrees`                                                                                                                                      |
| 238   | A1-04：数组长度变化记在数组自身路径上（旧口径）     | 已有       | `:1498 diff_paths_legacy_and_elementwise`                                                                                                                                  |
| 268   | IR2-B-08：逐下标比公共前缀                          | 已有       | 同上                                                                                                                                                                       |
| 301   | IR2-B-08：路径为空的规则判语法错误                  | 已有       | `:1612 empty_path_rule_is_a_syntax_error_when_strict`                                                                                                                      |
| 314   | r13-xtask ⑤：reordered 只放行纯重排                 | 已有       | `:1535 reordered_rule_allows_pure_permutation_only`                                                                                                                        |
| 458   | IR-G-01：raw 新口径只对新提交生效                   | 待迁·xtask | 临时 git 仓端到端（strictSince 分界）。原锁分界标记字面量的 `constants_match_js` 已随 `d942cc46`（删 JS 对拍）删，`RAW_STRICT_MARKER` / `DIFF_STRICT_MARKER`（`golden_diff.rs:50` / `:52`）现无用例锁；x0-xtask-a §6 写明「未平移，靠两版对跑」                                    |
| 492   | IR2-B-08：逐下标求差 / 空路径判错只对新提交生效     | 待迁·xtask | 同上                                                                                                                                                                       |
| 533   | A3-01：跨多轮 bless 逐提交审计                      | 待迁·xtask | 同上（git 端到端）                                                                                                                                                         |
| 569   | A3-01：清单没随提交改 / 删清单 / 工作区未提交都越界 | 待迁·xtask | 同上                                                                                                                                                                       |
| 628   | A3-01 / IR-G2-02 / IR2-B-01：push 审全部历史        | 部分       | `:1683 waive_and_excludes`（`resolve_audit_excludes` 的 push 分支：不按 before、不排除其它分支）；git 端到端部分待迁                                                       |
| 689   | IR2-B-01 红测：越界提交先推到 X 再合进 Y            | 待迁·xtask | git 端到端                                                                                                                                                                 |
| 757   | IR2-B-01 红测：strictSince 之前的旧基线分支上的 raw | 待迁·xtask | git 端到端                                                                                                                                                                 |
| 795   | IR2-B-01：AUDIT.waive 登记理由                      | 部分       | `:1683`（解析、简写 / 缺理由报错）；「判 waived 不计 bad」的审计结论属 git 端到端，待迁                                                                                    |
| 851   | IR-G2-02 红测：push 按 before 取范围不粘滞          | 部分       | `:1683`（push 不按 before）；端到端待迁                                                                                                                                    |
| 883   | A3-01：合并提交交给原提交审                         | 待迁·xtask | git 端到端                                                                                                                                                                 |
| 948   | r13-xtask ⑤：审计里 reordered 只放行纯重排          | 部分       | `:1535`（判定本身）；「历史提交审计结论不变」属端到端，待迁                                                                                                                |

建议：r15-xtask-finish 新建 `xtask/tests/golden_diff_audit.rs`，在临时目录里 `git init` 造提交，平移上面 7 条端到端和 4 条「部分」里的端到端那一半。xtask 已经依赖 git 子进程（`golden_diff.rs` 用 pickaxe 查历史），不用加依赖。（r15d：TS 与 xtask-parity 均已删，表中 7 条「待迁·xtask」与 4 条「部分」的端到端半边至今无落点，见 §0.4，登记 r16。）

#### `toolchainConfig.test.ts`（22）

| TS 行 | TS 用例                                                                         | 状态       | Rust 落点 / 说明                                                                                                                                                                                    |
| ----- | ------------------------------------------------------------------------------- | ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 48    | Q9：TypeScript 单包，devDependencies 无 npm: 别名                               | 随删       | `package.json` 在 de-npm ① 删除                                                                                                                                                                     |
| 60    | Q9：typescript 声明范围落在 typescript-eslint 的 peer 上界内                    | 随删       | 同上                                                                                                                                                                                                |
| 83    | Q9：@types/node 主版本与 .nvmrc / engines / CI 一致                             | 随删       | 同上，`.nvmrc` 一并删除                                                                                                                                                                             |
| 105   | Q9：eslint.config.mjs 头注释                                                    | 随删       | `eslint.config.mjs` 随 TS 删除                                                                                                                                                                      |
| 115   | E-06：prefer-const / no-useless-assignment 升 error 并退出账本                  | 随删       | eslint                                                                                                                                                                                              |
| 125   | E-06：no-misused-promises 等升 error                                            | 随删       | eslint                                                                                                                                                                                              |
| 141   | docs/12 §5：no-unused-vars 等升 error                                           | 随删       | eslint                                                                                                                                                                                              |
| 162   | E-09：三个根 tsconfig 开 noUnusedLocals / Parameters                            | 随删       | tsconfig ×6 在 de-npm ① 删除                                                                                                                                                                        |
| 170   | E-09：test 变体靠 extends 继承                                                  | 随删       | 同上                                                                                                                                                                                                |
| 188   | Q1：pre-push 与 CI 的门禁口径逐条一致                                           | 已有       | `xtask/src/tasks/pre_push.rs` `ci_gates_are_covered`（r15-xtask-finish）：rust.yml / ci.yml 的每条 cargo fmt / clippy / test 与本地一步逐字相同或登记 CI 专属；CI 的 i18n / 金标 / 声明审计本地都有 |
| 206   | Q1：CI 在所有分支 push 上触发，push 与 PR 归并到同一 concurrency 组             | 已有       | `xtask/src/locks/ts_port_wf.rs:583 q1_ci_runs_on_every_branch_push_and_pull_request`（tsport-c `7594620a`） |
| 221   | IR-G2-03：rust.yml 的 concurrency 组用 github.ref_name 兜底                     | 已有       | `ts_port_wf.rs:616 ir_g2_03_push_and_pr_runs_share_one_concurrency_group`（另按触发器扫全部工作流） |
| 230   | Q2：CI 与仓库里不再有任何 Electron 面                                           | 已有       | `ts_port_wf.rs:662 q2_no_electron_surface_in_ci_or_repo`、`:716 q2_ci_dependency_resolution_stays_locked` |
| 256   | docs/12 §6-E：.prettierignore 只按目录划线                                      | 随删       | U5 = A：`.prettierignore` 删除                                                                                                                                                                      |
| 280   | WP-H：.nvmrc / engines / README 的 Node 版本同源，.gitignore 覆盖三类产物       | 随删       | Node 版本源退场；`.gitignore` 的 node_modules / .test-dist / dist/renderer 行在 de-npm ③ 清理                                                                                                       |
| 307   | R-01：typecheck:dts 门禁接入 build / CI / pre-push                              | 随删       | 作业在 CI 步骤 3 删除                                                                                                                                                                               |
| 315   | R-01：tsconfig.dts.json 保持 skipLibCheck=false                                 | 随删       | 同上                                                                                                                                                                                                |
| 337   | IR2-A-09：docs/rust 的命令数 = IPC_COMMANDS 长度，事件清单 = 宿主发射的全部通道 | 已有       | `xtask/src/repo_locks.rs` `ipc_command_count_and_event_list_match_docs`（r15-xtask-finish 迁）                                                                                                      |
| 378   | IR2-D-06 / D-07 / D-09：README 与设置提示的功能声明跟实现同口径                 | 待迁·css   | 文案锁（README / locales），U4 = A                                                                                                                                                                  |
| 421   | IR2-B-02：计数器模式清洗只剩 hm-core 一份                                       | 已有       | `repo_locks.rs` `counter_mode_sanitizer_has_a_single_definition`（r15-xtask-finish 迁；扫描跳过 target）                                                                                            |
| 529   | IR2-A-04：命令回包类型化棘轮 `Result<Value, ()>` 只减不增                       | 已有       | `repo_locks.rs` `ipc_commands_stay_typed`（r15-xtask-finish 迁；`types.d.ts` 那句随 TS 删）                                                                                                         |
| 560   | IR2-A-11：渲染层抄的上限 / 范围常量与宿主同值                                   | 随删       | TS 副本随删；hm-ui 侧抄的悬浮层白名单由 `crates/hm-ui/src/overlay/host.rs:217 whitelist_matches_host_constants` 锁                                                                                  |

#### `buildManifest.test.ts`（13）

| TS 行 | TS 用例                                                         | 状态 | Rust 落点 / 说明                                                                                                                                                                              |
| ----- | --------------------------------------------------------------- | ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 82    | E-10：unused-exports 可被 import，按文件分组                    | 随删 | `unused-exports.mjs` 随 TS 删                                                                                                                                                                 |
| 130   | E-03：两棵构建树覆盖全部 tsconfig 输出                          | 随删 | wp14/r14-xtask-verify 的 `build_trees_and_expected_products_follow_js` 平移过，但 S2 后没有 TS 产物树，§3.1 规定 TS 专属段不移植                                                              |
| 155   | E-03：相对 import 抽取（CJS / ESM / 动态）                      | 随删 | 同上（`import_specifiers_and_resolution_follow_js`）；hm-ui 产物的相对引用由 `xtask/src/tasks/stage_tauri.rs:703 relative_imports_must_resolve_inside_the_stage` 锁                           |
| 211   | E-03：resolveRelativeImport 按 posix / win32 归一               | 随删 | 同上                                                                                                                                                                                          |
| 246   | E-04：prune 覆盖三棵树                                          | 随删 | `prune-test-dist.mjs` 随 TS 删                                                                                                                                                                |
| 268   | E-04：prune 端到端                                              | 随删 | 同上                                                                                                                                                                                          |
| 303   | E-05：npm test 只写 .test-dist                                  | 随删 | 同上                                                                                                                                                                                          |
| 331   | C3-21：npm run build 末尾自带 stage:tauri                       | 已有 | `repo_locks.rs` `bundling_stages_the_frontend`：`before{Build,Dev}Command` 先 build-ui 再 stage（npm / xtask 写法都认），build.rs 有 `warn_if_stage_is_stale`；`build:prototype` 那句随 U7 删 |
| 346   | E-13：零匹配 / 零用例必须失败                                   | 已有 | `cargo xtask min-tests`（别名 test-floor）：`min_tests.rs` `tally_reads_top_level_libtest_summaries` / `zero_match_and_shortfalls_fail`；接进 CI 归 r15-de-npm                                |
| 382   | IR2-B-11：用例数下限跟着实测走（≥ 实测 × 0.95，落后 10% 即红）  | 已有 | `min_tests.rs` `floors_follow_measurements` / `config_rules` / `repo_floor_file_is_valid`（下限文件 `xtask/min-tests.json`）                                                                  |
| 432   | Q4：run-tests.mjs 传 --test-timeout                             | 随删 | node:test 运行器专属                                                                                                                                                                          |
| 478   | Q3：npm test -- --coverage 产出 lcov                            | 随删 | CI 步骤 3 删除该作业                                                                                                                                                                          |
| 504   | E-12：typecheck:dts 独立存在；Electron 时代的脚本与配置一个不剩 | 随删 | TS 一半随删；Electron 那一半并入 toolchainConfig 230 的工作流锁                                                                                                                               |

#### `uiSizeBudget.test.ts`（13，int/r14 行号）→ `xtask/src/tasks/ui_size.rs` / `build_ui.rs`

两边读同一份跨语言向量：r15-xtask-finish 已从 `src/test/fixtures/` 搬到 `xtask/fixtures/ui-size-vectors.json`（`ui_size.rs` 的 `vectors()` 与 `uiSizeBudget.test.ts` 都改读新路径）。

| TS 行 | TS 用例                                                     | 状态 | Rust 落点 / 说明                                                                                                                                      |
| ----- | ----------------------------------------------------------- | ---- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| 164   | R12-X1 向量：预算文件校验                                   | 已有 | `ui_size.rs:1320 vectors_validate`                                                                                                                    |
| 173   | R12-X1 向量：产物断言                                       | 已有 | `:1337 vectors_artifacts`                                                                                                                             |
| 183   | R12-X1 向量：wasm 残留绝对路径                              | 已有 | `:1362 vectors_leak`                                                                                                                                  |
| 196   | R12-X1 向量：超上限红 / 预警 / 提示下调                     | 已有 | `:1389 vectors_evaluate_and_lower`                                                                                                                    |
| 209   | R12-X1 向量：--update 下调并追加 history                    | 已有 | `:1443 vectors_update`                                                                                                                                |
| 224   | R13-X7 向量：max − last.gz > step 预警；基线无预算文件跳过  | 已有 | `:1494 vectors_stale_and_base_missing`                                                                                                                |
| 241   | R13-X7：--base 比较锁全字段，仓库预算对自身无改动           | 已有 | `:1471 vectors_base`、`:1581 repo_budget_is_valid_and_round_trips`                                                                                    |
| 261   | R12-X1 向量：--base 新旧比较                                | 已有 | `:1471 vectors_base`                                                                                                                                  |
| 275   | R12-X1 向量：命令行                                         | 已有 | `:1556 vectors_cli`                                                                                                                                   |
| 284   | R12-X1：仓库预算文件合法，写回字节一致                      | 已有 | `:1581 repo_budget_is_valid_and_round_trips`                                                                                                          |
| 329   | R12-X1：build:ui 的路径前缀映射                             | 已有 | `build_ui.rs:372 remap_prefixes_dedupe_and_sort`、`:321 rustflags_are_appended_like_cargo_reads_them`、`:343 trunk_env_maps_target_dir_and_rustflags` |
| 409   | R12-X1：映射经环境变量传，`.cargo/config.toml` 无 rustflags | 已有 | `repo_locks.rs` `cargo_config_has_no_rustflags`（r15-xtask-finish 迁）                                                                                |
| 422   | R12-X1：measure.mjs 不再自带 600 KB 预算                    | 随删 | `measure.mjs` 退场；U3 = B 改写成 Rust smoke 时注意不要再自带体积预算                                                                                 |

#### `ciWorkflows.test.ts`（13，int/r14 行号）→ 工作流锁（6 条已迁 `xtask/src/locks/ts_port_ci.rs`，8 条未迁）

13 条全读 `.github/workflows/*.yml` / `.github/dependabot.yml`，与 TS 渲染层无关。xtask 侧当时没有工作流锁（r15 起由 `locks::ts_port_ci` / `locks::ts_port_wf` 承接）。规约 §2.5 定的去向是「新的 `xtask no-npm` / 工作流锁」，r15-xtask-finish 新建，r15-de-npm 改工作流时同步改判据。

| TS 行 | TS 用例                                                        | 状态       | 说明                                                      |
| ----- | -------------------------------------------------------------- | ---------- | --------------------------------------------------------- |
| 20    | E1-02：每个 uses: 钉 40 位 SHA，行尾注释写版本                 | 已有       | `ts_port_wf.rs:184 e1_02_every_uses_pinned_to_commit_sha_with_version_comment`（tsport-c） |
| 48    | E1-02：dependabot 每周检查 github-actions                      | 已有       | `ts_port_wf.rs:216 e1_02_dependabot_checks_github_actions_weekly` |
| 58    | A3-06：upload-artifact 允许覆盖同名产物                        | 已有       | `ts_port_wf.rs:261 a3_06_every_upload_artifact_step_overwrites` |
| 71    | A3-02：windows 装包不传 /D=，安装目录读注册表                  | 已有       | `ts_port_wf.rs:288 a3_02_windows_install_reads_install_dir_from_registry` |
| 101   | E1-05：cfg(windows) 代码进 lint 门禁（交叉 clippy）            | 已有       | `ts_port_wf.rs:349 e1_05_cfg_windows_code_goes_through_cross_clippy_gate` |
| 123   | E1-01：release 拆成只读 build 与 publish                       | 已有       | `ts_port_wf.rs:378 e1_01_write_permission_never_shares_a_job_with_build_code`、`:441 e1_01_release_splits_readonly_build_and_publish`、`:236 e1_02_run_scripts_take_expressions_via_env_only` |
| 152   | 跑 cargo 的作业先装 rust-toolchain.toml 钉的工具链             | 已有       | `ts_port_ci.rs:124 cargo_jobs_install_pinned_toolchain_first`（tsport-a，§10.1） |
| 181   | r13 w3-switch：装配前先装 wasm32 与钉版 trunk，先出 hm-ui 产物 | 已有       | `ts_port_ci.rs:176 ui_assembling_jobs_install_wasm32_and_pinned_trunk_first`（npm / xtask 两种写法都认） |
| 231   | R12-X1：windows 作业在 release 档 build:ui 后跑体积门禁        | 已有       | `ts_port_ci.rs:254 package_job_size_gate_runs_after_release_build_ui`（r15b 起在 package 作业） |
| 249   | R13-X7：体积门禁带 --base                                      | 已有       | `ts_port_ci.rs:279 package_job_size_gate_compares_with_previous_release_head` |
| 284   | E1-04：发版先断言 ci / rust 全部作业已绿                       | 已有       | `ts_port_ci.rs:353 release_ci_gate_lists_every_gate_workflow_job`（r15b 加 cascade-smoke-rs.yml） |
| 318   | IR2-B-01：发版前按全部历史重跑金标审计                         | 已有       | `ts_port_wf.rs:488 ir2_b_01_release_reruns_full_history_golden_audit` |
| 334   | IR2-H-08：#[ignore] 基准有工作流跑且不进门禁                   | 部分       | 工作流半边 `ts_port_wf.rs:533 ir2_h_08_ignored_benchmarks_run_off_the_gates`；`matches_volume.rs` 的 `PAGE = 200` 与三探针源码锁未移植（§0.4） |

r15b 另加 1 条「NEW-GW-01：Rust 版真层叠冒烟必过——钉 Chrome for Testing」→ `ts_port_ci.rs:443 rust_cascade_smoke_pins_chrome_for_testing`（§10.1）。
原标「待迁·xtask」的 8 条（20 / 48 / 58 / 71 / 101 / 123 / 318 / 334）随 `69dee951` 删除时没有 xtask 落点，已由 tsport-c（`7594620a`）
移植到 `xtask/src/locks/ts_port_wf.rs`；334 只移植了工作流半边，残项见 §0.4。

#### `licenseNotices.test.ts`（11）→ `xtask/src/tasks/notices.rs`

| TS 行 | TS 用例                                                  | 状态       | Rust 落点 / 说明                                                                                                      |
| ----- | -------------------------------------------------------- | ---------- | --------------------------------------------------------------------------------------------------------------------- |
| 81    | E1-12：声明缺失 / 不同步 / 空壳判失败                    | 运行期     | `cargo xtask notices --check`（CI 步骤 1 切换后）。判定函数 `notices_problems`（`notices.rs:584`）没有单测，建议补    |
| 129   | E1-12：仓库声明与 Cargo.lock 同步，列出关键 crate        | 运行期     | 同上；`:940 lock_hash_only_counts_external_packages` 锁 lock 摘要口径                                                 |
| 142   | IR-G3-04：声明不含模板占位，含 WebView2 条目             | 运行期     | 同上；原锁占位清单与 WebView2 版本 / 校验和的 `constants_match_js` 已随 `d942cc46` 删，现无用例锁                                                   |
| 177   | IR-G3-04：noticesProblems 把模板占位判为问题             | 待迁·xtask | `notices_problems` 的占位分支无单测；删 TS 后无落点（§0.4）                                                                                   |
| 204   | IR2-B-10：源文件头式许可证只留声明                       | 已有       | `:994 source_header_licenses_keep_only_the_comment`                                                                   |
| 264   | IR2-B-10：noticesProblems 把夹带的源码判为问题           | 部分       | `:994`（截断）；「判为问题」分支无单测，仓库那一半靠运行期                                                            |
| 402   | IR-G3-05：runtimeClosure 按特性与 msvc 目标重推闭包      | 已有       | `:1010 closure_follows_features_and_targets`、`:954 cfg_expressions_follow_the_js_evaluator`                          |
| 428   | IR-G3-05：只改特性让新 crate 链进，门禁要红              | 已有·名    | `:1010`；写盘前自检（`notices.rs:789`）在运行期兜底                                                                   |
| 483   | E1-12：LICENSE / NOTICE / 第三方声明进安装包资源根       | 部分       | wp14/r14-xtask-verify `repo_sources_pass_the_source_sections`（licenseNotices E1-12 一节），r15-xtask-finish 接手合入 |
| 496   | E1-13 / E1-14：NOTICE 写明暴雪版权、Firestone 数据未授权 | 待迁·css   | 文案锁                                                                                                                |
| 514   | F2-18 / C3-17：README 不承诺战棋战斗模拟                 | 待迁·css   | 文案锁                                                                                                                |

#### `installerHardening.test.ts`（10）→ `installer_size.rs` / `bundle_guard.rs` / verify-bundle

| TS 行 | TS 用例                                           | 状态       | Rust 落点 / 说明                                                                                        |
| ----- | ------------------------------------------------- | ---------- | ------------------------------------------------------------------------------------------------------- |
| 58    | E1-11：WebView2 引导程序随包（embedBootstrapper） | 部分       | wp14/r14-xtask-verify `repo_sources_pass_the_source_sections`（E1-11 节），待合入                       |
| 62    | E1-11：超上限的挑出来，恰好等于上限放行           | 已有·名    | `installer_size.rs:264 kinds_and_report_text`、`:232 baseline_tightens_limit`                           |
| 77    | IR2-H-16：按「实测 + 20%」收紧，坏基线按没有      | 已有       | `:232 baseline_tightens_limit`（x0-xtask-a：含 6 份坏基线）                                             |
| 121   | IR2-H-16：「禁止进包」清单                        | 已有       | `xtask/src/bundle_guard.rs:58 forbidden_paths_follow_vectors`（`d942cc46` 由 `forbidden_paths_match_js_vectors` 改名、改纯 Rust 样本；`rules_match_js` 同提交删）                   |
| 160   | E1-11：只认 msi/_.msi 与 nsis/_-setup.exe         | 已有       | `installer_size.rs:264`                                                                                 |
| 183   | E1-11：rust.yml / release.yml 出包后跑体积预算    | 已有       | `ts_port_wf.rs:768 e1_11_installer_size_budget_runs_after_every_tauri_build`（tsport-c，按作业锁） |
| 193   | F2-17：卸载勾删除数据时补删 %APPDATA%\HearthMate  | 部分       | wp14/r14-xtask-verify `repo_sources_pass_the_source_sections`（F2-17 节），待合入                       |
| 206   | IR-D-24：勾删除数据时一并删凭据                   | 待迁·css   | 安装器钩子 `.nsh` 的文本锁；verify 那份没收这一节                                                       |
| 240   | IR2-J-16：静默卸载 /DELETEAPPDATA，CI 真跑        | 已有       | `ts_port_wf.rs:798 ir2_j_16_silent_uninstall_deleteappdata_runs_in_ci` |
| 271   | E1-16：交叉编译不替开发者接受微软 SDK 许可        | 已有       | `repo_locks.rs` `cross_build_never_accepts_the_sdk_license`（锁 xtask `cross_win.rs`，JS 版在时一并查） |

#### `mainWindowSwitch.test.ts`（8）→ `xtask/src/main_window.rs` / `build_ui.rs` / `stage_tauri.rs` / hm-app `windows::tests`

行号按 prep。①③ 两条在 int/r14 改过名（加了「r14 起悬浮层页随包」），②④⑦ 三条在 prep 改过名，r15-rebase-main 合并后两边的改名都留。
r15-rebase-main 同步了 xtask 移植件（去掉 TS 主窗分支、补 r14-ovl-trial 的悬浮层试用页）；下表 Rust 行号按 wp15/ledger `d207e510`
重核（预备分支 `8c8a2551` 的改写，按现状补行号）。

| TS 行 | TS 用例                                                    | 状态 | Rust 落点 / 说明                                                                                                                       |
| ----- | ---------------------------------------------------------- | ---- | -------------------------------------------------------------------------------------------------------------------------------------- |
| 131   | w3-switch ④ / r15：主窗页只认 index.html                   | 已有 | `main_window.rs:498 main_page_accepts_only_the_wasm_page`（r15-rebase-main 由 `main_switch_accepts_only_the_two_pages` 收成只认一种） |
| 157   | w3-switch ②④ / r15：tauri.conf.json 只有主窗一扇窗         | 已有 | `crates/hm-app/src/windows.rs:2170 tauri_conf_main_window_is_the_wasm_page`（prep 由 `…_is_one_of_the_two_pages` 改名、收成一种）     |
| 185   | w3-switch ①：build:ui 的 trunk 参数 / 环境                 | 已有 | `build_ui.rs:277 trunk_args_and_options_follow_js`、`:362 trunk_env_maps_target_dir_and_rustflags`                                     |
| 211   | w3-switch ①③：hm-ui 产物的排除清单                         | 已有 | `main_window.rs:540 stage_plan_skips_samples_locales_and_hidden`（r15-rebase-main 由 `…_skips_poc_…` 改名：r14 起悬浮层页 / 包随包）  |
| 254   | w3-switch ⑤：主窗页入口解析兼容去引号写法                  | 已有 | `main_window.rs:634 entry_refs_and_page_problems`、`:589 tag_attr_and_dist_rel_follow_js`                                              |
| 325   | w3-switch ①③：stageHmUi 装到根，CSP 与宿主逐字相同         | 已有 | `stage_tauri.rs:646 hm_ui_is_staged_at_root_with_host_csp`（r15-rebase-main 起含悬浮层页）                                             |
| 387   | w3-switch ⑦ / r15：cascade-smoke 开 tauri.conf.json 的主窗 | 运行期 | U3 = B 已落：`crates/hm-browser/src/smoke/mod.rs:41 conf_main_page`（只认 WASM 主窗，TS 主窗页报「一行回退已不可用」）；无单测       |
| 404   | w3-switch ⑤：verify 接 hm-ui 产物自检与三份 CSP 同源       | 已有 | `verify_production_build.rs:707 main_page_problems_follow_js`、`:834 repo_csps_are_one_source`                                          |

#### `overlayEngineTrial.test.ts`（8，int/r14 行号）

U1 = B：不做 S1，r15-del-ovl-ts 直接删开关，这份用例整份随 S2 删除（**TS 已删**：预备栈 `3240f9fa`，见 §9）。和装配 / CSP 有关的四条，
S2 后仍然成立，落到 xtask。宿主侧删开关 `wp15/ovl-engine-rm` `030ce782` 已合入（`a25a98da`，r15c）：116 / 150 / 180 三行即现状落点，
hm-app `windows.rs:65` 的 `OVERLAY_PAGE = "overlay.html"`，三条开关用例已删。

| TS 行 | TS 用例                                         | 状态 | Rust 落点 / 说明                                                                                                                                                                                                                                   |
| ----- | ----------------------------------------------- | ---- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 116   | 开关关闭时出货页仍是 TS                         | 随删 | 开关随 `030ce782` 删；hm-app `windows.rs:3045 overlay_engine_switch_keeps_the_shipped_ts_page_unless_wasm_is_packaged` 同批删                                                                                                                      |
| 150   | 隐藏键只走设置登记面                            | 已有 | 合入 `030ce782` 后：登记面那一行与 `windows.rs:3093 overlay_engine_is_a_hidden_two_value_setting_only_the_config_file_changes` 同批删；老文件里的键由 hm-app `tests/settings_compat.rs` `:323 retired_overlay_engine_from_a_trial_build_is_dropped_silently` 锁（读入即丢、不下发、不写回） |
| 180   | 开关打开时载 hm-ui 悬浮层页，面板拼 ?panel=     | 已有 | 合入 `030ce782` 后 `OVERLAY_PAGE = "overlay.html"` 恒定：hm-app `windows.rs:2982 overlay_and_panel_windows_always_load_the_hm_ui_overlay_page`                                                                                       |
| 200   | 装配：悬浮层页与悬浮层包随包，CSP 与宿主相同    | 已有 | `stage_tauri.rs:646 hm_ui_is_staged_at_root_with_host_csp`（fix14-compile 移植；r15 起 hm-ui 恒装配）                                                                                                                                              |
| 257   | 发布：根 overlay.html 随入口最后发布            | 已有 | `stage_tauri.rs:560 publish_overwrites_hosts_last_and_cleans_leftovers`（r15：入口只剩根 index.html / overlay.html，r15 前装配的 TS 两棵树被清）                                                                                                  |
| 285   | CSP 一致：hm-ui 悬浮层页与主窗页逐字相同        | 已有 | `stage_tauri.rs:537 overlay_page_csp_matches_host_and_only_adds_wasm_unsafe_eval`、`verify_production_build.rs:476 check_main_window`（TS 两份宿主页都已删，TS 基线那一比改为直接核 hm-ui 主窗页 script-src 带 `'wasm-unsafe-eval'`）         |
| 337   | verify 核悬浮层页（CSP、产物自检、wasm 文件头） | 已有 | `verify_production_build.rs:930 verify_end_to_end_on_a_minimal_tree`、`:773 overlay_page_problems_follow_js`（r15 起恒核；TS 产物树那几节随 TS 两窗删除）                                                                                        |
| 350   | 真机验收计划 §3.11 节首是可执行的切换步骤       | 随删 | §3.11 节首已改写为「已切换」（试用步骤留在删除前的版本 `b96b705c`），文档锁失效                                                                                                                                                                    |

#### 其余工具 9 个（38 条）

| 文件                  | TS 行        | TS 用例                                                   | 状态       | Rust 落点 / 说明                                                                                                                                                                         |
| --------------------- | ------------ | --------------------------------------------------------- | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `releaseVersions`     | 63           | EN-11：package.json / Cargo / tauri.conf / lock 版本一致  | 部分       | `xtask/src/tasks/versions.rs:300 workspace_version_and_lock_members`；运行期 `cargo xtask versions`。版本源去掉 package.json（r15-xtask-finish），否则删 package.json 后发版红（风险 8） |
|                       | 68           | EN-11：只认 [workspace.package] 段                        | 已有       | `versions.rs:300`                                                                                                                                                                        |
|                       | 76           | EN-11：任一处不同 / lock 没重算 / tag 不符                | 已有       | `versions.rs:317 mismatches_are_reported`                                                                                                                                                |
|                       | 98           | EN-11：CRLF 检出照样解析                                  | 已有       | `versions.rs:317`（x0-xtask-a：不一致清单含 CRLF）                                                                                                                                       |
|                       | 107          | E1-03：MSI 口径版本号                                     | 已有       | `versions.rs:355 msi_shape`                                                                                                                                                              |
|                       | 143          | E1-03：MSI 不收时发版断言与 npm run build 先报            | 部分       | `versions.rs:355`；发版断言是运行期 `versions --tag`（release.yml）；npm run build 那一半随删                                                                                            |
| `i18nAudit`           | 30           | ①：Rust 注释与 #[cfg(test)] 剥掉                          | 已有       | `i18n_audit.rs:793 rust_production_text_strips_comments_and_cfg_test`                                                                                                                    |
|                       | 49           | ⑥：同键占位符集合对拍                                     | 已有       | `:815 placeholder_sets_are_compared`                                                                                                                                                     |
|                       | 60           | ④：值域对拍                                               | 已有       | `:827 family_domain_checks`                                                                                                                                                              |
|                       | 75           | 本仓库门禁零问题、族按代码值域登记                        | 运行期     | `cargo xtask i18n-audit --check`（ci.yml，CI 步骤 1）；族的证据改指 hm-ui / 宿主（r15-xtask-finish）                                                                                     |
|                       | 97           | IR2-D-15：没有两边都不引用的文案键                        | 运行期     | 同上                                                                                                                                                                                     |
|                       | 107          | IR-G1c-12：`#[path]` 挂进来的测试文件判为测试             | 已有       | `:848 test_file_rules`                                                                                                                                                                   |
| `rustLintAttrs`       | 35           | IR-G2-04-r1：工作区开着两条 allow lint，成员 crate 全继承 | 已有       | `repo_locks.rs` `workspace_allow_lints_are_on_and_inherited`（另锁 hm-ui 的 lint 表与根逐条相同）；Cargo.toml 注释出处已改                                                               |
|                       | 72           | r13-xtask ②：扫 crates/ 与 xtask/                         | 已有       | `lint_attrs.rs:478 scan_covers_xtask_but_dead_pub_fn_listing_does_not`                                                                                                                   |
|                       | 87           | crates 下没有 allow 属性，expect 都写 reason              | 运行期     | `cargo xtask lint-attrs`；clippy 的 `allow_attributes*` 两条 lint 本身                                                                                                                   |
|                       | 99           | cognitive_complexity 豁免站点 ≤ 基线                      | 运行期     | `lint-attrs` 的 `COGNITIVE_COMPLEXITY_SITE_CAP`；hm-core `cognitive_complexity_expect_sites_do_not_grow_silently` 只数 power.rs                                                          |
|                       | 110          | 扫描器自检                                                | 已有       | `lint_attrs.rs:418 scanner_self_check`                                                                                                                                                   |
| `hmUiBootRules`       | 72           | boot-vectors.json 形状自洽                                | 已有·名    | `crates/hm-ui/src/boot.rs:421 page_rules_match_the_shared_boot_vectors`（读同一份向量）                                                                                                  |
|                       | 81           | boot.js 选包规则与 Params::parse 对拍                     | 部分       | Rust 一侧 `boot.rs:421`；JS 一侧原来在 node:vm 里真跑 boot.js 规则段，随 npm 退场（风险 12）。建议 r15-css-locks 加 boot.js 规则段的文本锁                                               |
|                       | 97           | windowLabel 来路：API 优先，抛错回落 metadata             | 部分       | Rust 侧 `bridge.rs` 的 `current_window_label`；boot.js 那一份的执行验证随 npm 退场，改 D2                                                                                                |
|                       | 127          | pageParam 取最后一个 page                                 | 已有·名    | `boot.rs:401 page_param_wins_over_label`（Rust `Params`）；boot.js 那一份同上                                                                                                            |
| `deadPubFns`          | 31           | IR2-B-09：#[cfg(test)] 条目逐行标                         | 已有       | `dead_pub_fns.rs:368 cfg_test_items_are_masked_line_by_line`                                                                                                                             |
|                       | 91           | IR2-B-09：生产不可达 pub fn 只降不升                      | 运行期     | `cargo xtask dead-pub-fns`（数字由编排者回写）                                                                                                                                           |
|                       | 122          | IR2-B-04：Result<_, String> 只减不增                      | 已有       | `:413 string_error_results_per_line`；棘轮数字是运行期                                                                                                                                   |
| `lintBaseline`        | 23 / 37 / 84 | E-06：eslint 账本解析 / 比对 / 回写                       | 随删       | 3 条，eslint 账本随 TS 删                                                                                                                                                                |
| `verifyRestore`       | 23           | IR-C-10：只有 WAL 也算完整                                | 已有       | 原 `verify_restore.rs:263 expected_files_match_js` 已随 `d942cc46` 删；`EXPECTED`（`verify_restore.rs:26`）由 `:266 expected_list_is_locked` / `:283 expected_matches_hm_data_sources` 锁（r15d d-size） |
|                       | 31           | IR-C-10：崩溃半行计 skipped                               | 已有       | `:262 jsonl_counts_half_lines_as_skipped`                                                                                                                                                |
|                       | 42           | IR-C-10：快照与 WAL 都没有仍失败；manifest 对不上失败     | 部分       | `:267 manifest_names_join_like_node`；原 `:263 expected_files_match_js` 已删（同上） |
| `cascadeSmokeSummary` | 35 / 72      | SKIP 发 ::warning:: 并单列；FAIL 发 ::error::             | 已有       | 2 条（int/r14 新增）。已平移到 `crates/hm-browser/src/smoke/summary.rs:252 missing_summary_is_one_failure`、`:265 skips_warn_and_list_separately_fail_errors` |

### 4.3 共享层 25 个（241 条）

去向总原则（规约 §2.5）：

- TS ↔ Rust 对拍类（`skinMatrix*`、`contractVectors`、`fakeBridgeDefaults`、`deckFingerprint` 的向量对拍）随 TS 删除，Rust 侧以宿主或 hm-ui 为唯一真源，表里写出那份 Rust 用例；
- 逻辑类按 r8–r13 的 w1 / w2 / w3 与 r14 w4 / w5 报告找落点；
- TS 实现专属的工具函数（事件缓存、`applyI18n`、`makeScopedSlot` 一类），hm-ui 结构上没有对应物，记为随删并写明结构上的原因。

#### `skin.test.ts`（44）→ `crates/hm-contract/tests/skin.rs`，全部已有

w3-host-skin 逐条 1:1 平移，w3-test-port §2.1 抽查过一半断言。行号按当前树重新核过，与 r13 时一致。

| TS 行 | TS 用例                         | 状态 | Rust 用例（`tests/skin.rs:行`）                                         |
| ----- | ------------------------------- | ---- | ----------------------------------------------------------------------- |
| 55    | 颜色白名单                      | 已有 | `color_whitelist_accepts_only_hex_and_rgb_functions`:337                |
| 82    | 颜色解析                        | 已有 | `color_parse_expands_short_hex_and_normalizes_alpha`:370                |
| 91    | utf8Bytes 同口径                | 已有 | `utf8_bytes_matches_byte_length`:384                                    |
| 98    | validateSkin `{}` 合法          | 已有 | `validate_empty_object_is_ok_and_equals_default`:396                    |
| 111   | 缺键回默认                      | 已有 | `validate_missing_keys_fall_back_to_defaults`:412                       |
| 119   | 未知键忽略并计数                | 已有 | `validate_counts_unknown_keys_without_failing`:423                      |
| 127   | 非法颜色进 errors               | 已有 | `validate_rejects_bad_colors_without_applying_them`:436                 |
| 138   | schemaVersion 过新整份拒绝      | 已有 | `validate_rejects_newer_schema_version_whole`:450                       |
| 158   | maskBg 必须不透明               | 已有 | `validate_requires_opaque_streamer_mask`:472                            |
| 166   | glassMinAlpha 只给 warn         | 已有 | `validate_glass_min_alpha_only_warns`:482                               |
| 172   | 图片来源白名单                  | 已有 | `validate_image_sources_are_whitelisted`:490                            |
| 196   | 底图色罩钳制                    | 已有 | `validate_clamps_image_mask_and_blur`:516                               |
| 202   | v1 语义层两个枚举               | 已有 | `validate_semantic_layer_accepts_only_two_enums`:545                    |
| 222   | motion.reduce 只能加严          | 已有 | `validate_motion_reduce_can_only_tighten`:574                           |
| 230   | 超 64KB 与坏 JSON               | 已有 | `validate_rejects_oversized_and_malformed_json`:590                     |
| 240   | 对比度兜底                      | 已有 | `contrast_fallback_lifts_or_reverts_with_warning`:603                   |
| 252   | hue 守卫定义                    | 已有 | `hue_guard_definition`:623                                              |
| 260   | hue 守卫分支一（琥珀）          | 已有 | `hue_guard_amber_accent_moves_warn_not_accent`:634                      |
| 269   | hue 守卫分支二（吸附）          | 已有 | `hue_guard_snaps_accent_to_a_prevalidated_point`:645                    |
| 283   | 只写 --hm-*                     | 已有 | `css_vars_only_write_hm_prefixed_names`:666                             |
| 301   | 主窗 / 悬浮层 surfaceRgb        | 已有 | `css_vars_surface_rgb_differs_by_host`:688                              |
| 307   | 六态及派生                      | 已有 | `css_vars_six_states_with_derivatives`:710                              |
| 318   | 色盲方案                        | 已有 | `css_vars_colorblind_schemes_force_semantic_colors`:733                 |
| 329   | 底图 url()                      | 已有 | `css_vars_panel_image_url_and_size`:756                                 |
| 343   | motion.reduce 清零              | 已有 | `css_vars_motion_reduce_zeroes_durations`:776                           |
| 352   | resolveSkinBase                 | 已有 | `resolve_skin_base_follows_system_only_for_auto`:787                    |
| 361   | deriveSimple auto 基底          | 已有 | `derive_simple_auto_base_follows_prefers_light`:806                     |
| 371   | deriveSimple 背景模式           | 已有 | `derive_simple_background_modes`:829                                    |
| 393   | 九个内置预设                    | 已有 | `nine_presets_produce_full_token_tables`:860                            |
| 413   | 象牙（浅色）                    | 已有 | `ivory_preset_is_light_with_gem_outline_and_tile_backing`:886           |
| 424   | 局内 alpha 钳制 + CSS 字面 .4   | 已有 | `panel_alpha_clamp_and_literal_css_floor`:902                           |
| 455   | 职业色两表                      | 已有 | `class_color_tables_and_light_deepening`:960                            |
| 512   | 三个文字令牌 ≥3:1               | 已有 | `text_tokens_readable_on_real_base_color`:1020                          |
| 542   | accent-fill 白字 ≥4.5（UI-08）  | 已有 | `accent_fill_keeps_white_text_aa`:1066                                  |
| 571   | IR-E2-05-r1 非文本对比度        | 已有 | `non_text_contrast_of_controls_under_every_skin`:1297                   |
| 842   | D2-01 浅基底 + 出厂深底         | 已有 | `light_base_with_factory_dark_background_turns_whole_theme_light`:1506  |
| 882   | D2-01 自定义底色说了算          | 已有 | `custom_background_overrides_base_tone`:1563                            |
| 903   | IR2-E-06 强调色当图标           | 已有 | `accent_as_icon_meets_non_text_contrast_on_main_faces`:1599             |
| 963   | IR2-E-06 段位标注字             | 已有 | `rank_spark_label_uses_accent_text_token`:1700                          |
| 976   | D2-01 高级层浅基底深底色        | 已有 | `advanced_json_light_base_with_dark_color_follows_real_base`:1722       |
| 994   | D2-01 切基底补丁                | 已有 | `base_switch_patch_rewrites_opposite_background`:1748                   |
| 1031  | D1-09 只出码与参数、locale 齐全 | 已有 | `issues_are_codes_with_params_and_every_code_has_locale_templates`:1809 |
| 1122  | 舞台格文字（D2-05）             | 已有 | `stage_text_readable_over_any_game_pixels`:1927                         |
| 1167  | 舞台格与基底无关（O-06）        | 已有 | `stage_tokens_do_not_depend_on_base`:1984                               |

#### `tauriBridge.test.ts`（40）

`tauri/api.ts` 随 S2 删除。hm-ui 的桥是 `crates/hm-ui/src/bridge.rs`（通道 / 命令）加 `state.rs`（合帧器），宿主侧是 hm-app `ipc/mod.rs` 与 `state.rs`（FrameHub）。
276–403 这 9 条在 TS 里按「事件 / Channel × 主窗 / 悬浮层」各跑一遍（共 36 次运行），这里按定义计 9 条。

| TS 行 | TS 用例                                                                    | 状态    | Rust 落点 / 说明                                                                                                                                                                                                                            |
| ----- | -------------------------------------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 211   | 命令名映射：IPC_ARG_NAMES 与 Rust IPC_COMMANDS 键集一致                    | 随删    | TS 一侧的表随删。Rust：`crates/hm-app/src/ipc/mod.rs:932 command_list_matches_policy`、`:905 channel_to_command_is_injective`；hm-ui `bridge.rs:847 command_name_is_kebab_to_snake_and_idempotent`                                          |
| 235   | IPC_ARG_NAMES 与 IPC_CHANNEL_POLICY 逐条一致（向量 ipcArgNames）           | 随删    | 对拍向量随删。Rust：`ipc/mod.rs:943 arg_names_are_camel_case`、`:1185 command_args_match_real_signatures`                                                                                                                                   |
| 252   | 位置参数 → 具名参数，未登记通道直接抛                                      | 随删    | TS `invoke` 包装专属；hm-ui 各命令走类型化参数。宿主：`ipc/mod.rs:1278 policy_lookup_reports_args_and_validators`                                                                                                                           |
| 276   | state 按 seq 单调交付，旧帧与重复帧不回退                                  | 已有    | `crates/hm-ui/src/state.rs:560 stale_and_duplicate_frames_are_dropped`                                                                                                                                                                      |
| 288   | 晚订阅回放 seq 最大的快照                                                  | 部分    | 宿主 `crates/hm-app/src/state.rs:1579 renderer_ready_resends_full_snapshot_to_that_window_only`；TS 的事件缓存回放随删                                                                                                                      |
| 298   | getState 并入回放缓存，更旧的结果不盖新帧                                  | 已有·名 | `state.rs:545 rejected_hot_frame_is_redelivered_once_late_snapshot_brings_shards`、`:821 trimmed_snapshot_reply_merges_like_the_full_one`                                                                                                   |
| 308   | i18n 字典缓存并合回每个交付的 state                                        | 已有    | `state.rs:590 pushed_dict_is_delivered_with_next_frame_and_not_overwritten_by_old_snapshot`、`:603 dict_only_update_is_delivered_without_frame`、`:622 identical_dict_is_not_redelivered`                                                   |
| 324   | 分片先到、热帧后到，拿到完整 AppState                                      | 已有    | `state.rs:523 hot_frame_gets_shards_merged_back_and_decodes`、`:535 hot_frame_before_any_shard_cannot_decode`                                                                                                                               |
| 348   | get-state 完整快照自带分片                                                 | 已有    | `state.rs:511 sample_snapshot_decodes_into_contract`、`:821`                                                                                                                                                                                |
| 363   | 迟到的旧 get-state 回包不盖新分片 / 新字典（IR-G-05）                      | 已有    | `state.rs:573 pushed_shard_is_confirmed_by_next_state_and_survives_late_snapshot`、`:590`                                                                                                                                                   |
| 387   | onState 的 unsubscribe 真摘订阅，listen 只挂一次                           | 随删    | TS listen / 退订 API 专属；hm-ui 每窗一条 Channel，随窗口生命周期                                                                                                                                                                           |
| 403   | rendererReady 排在三条状态流订阅之后                                       | 部分    | hm-ui 顺序写在 `bridge.rs:721` 起的引导里（订阅 → get_state → renderer_ready），没有单测；宿主反应由 `state.rs:1579/1604/1996` 锁。顺序本身归 D2 启动场景                                                                                   |
| 443   | w0-channel：帧格式与 Rust 同一张表                                         | 已有    | `bridge.rs:888 channel_frames_decode_by_tag`、`:907 channel_reply_needs_ok_and_known_format`                                                                                                                                                |
| 470   | w0-channel：订阅走 subscribe_state_stream，rendererReady 等订阅回包        | 部分    | `bridge.rs:907`（回包判定）；`state.rs:793 first_snapshot_request_declares_the_window_audience`；接线顺序同 403，D2                                                                                                                         |
| 503   | w0-channel：三种消息形态都解析，坏帧整条丢弃                               | 已有    | `bridge.rs:922 number_array_bytes_must_be_integers_in_range`、`:888`                                                                                                                                                                        |
| 538   | w0-channel：订阅被拒 / 失败 / 版本不认识 → 退回事件路径                    | 部分    | `bridge.rs:907`（判定）；退回事件路径的接线 D2                                                                                                                                                                                              |
| 567   | w0-channel：没有 core.Channel 时直接走事件                                 | D2      | 审阅 / 替身路径，D2 的 tauri 替身覆盖                                                                                                                                                                                                       |
| 577   | w0-channel：页面重载后建新 Channel，宿主只交付给新页面                     | 已有·名 | 宿主 `crates/hm-app/src/state.rs:1996 renderer_ready_replay_goes_only_to_that_windows_channel`                                                                                                                                              |
| 597   | w0-channel：订阅者回调抛错不冒进 Channel                                   | 随删    | JS 异常语义专属；hm-ui 回调是 Rust，panic 走 `fatal::on_panic`                                                                                                                                                                              |
| 630   | 暴露面：主窗 ≥61 个成员、悬浮层 16 个                                      | 随删    | TS 桥暴露面；权限面由 `ipc/mod.rs:1225 capabilities_match_policy`、`:799 acl_matrix_matches_ipc_schema_ts` 锁                                                                                                                               |
| 673   | 主窗：常用通道命令名与具名参数                                             | 随删    | TS 主窗桥（主窗 r13 起已是 hm-ui）                                                                                                                                                                                                          |
| 700   | 主窗：saveShareImage 的前缀 / 体积守卫                                     | 已有·名 | 前端守卫随删；宿主守卫 `crates/hm-app/src/ipc/validate.rs:1024 share_image_guards`                                                                                                                                                          |
| 717   | 主窗：onClipboardDeck / onFocusMain / onOverlayNotify 订阅与退订           | 随删    | TS 主窗桥                                                                                                                                                                                                                                   |
| 741   | IR2-G-13：主窗 onMainHiddenToTray                                          | 随删    | TS 主窗桥；hm-ui 接线在 `crates/hm-ui/src/app/shell.rs:319`，行为走 D2 / 真机                                                                                                                                                               |
| 764   | 悬浮层：setSetting 只放行 overlayPos* / overlaySize* 与三个就地键          | 已有    | `crates/hm-ui/src/overlay/host.rs:226 patch_filter_keeps_only_whitelisted_keys`；宿主 `crates/hm-app/src/settings.rs:2823 overlay_role_can_only_write_geometry_and_three_inpanel_keys`                                                      |
| 795   | WP-4C：悬浮层 setSetting 放行战棋置顶三键                                  | 已有·名 | `host.rs:217 whitelist_matches_host_constants`（白名单逐项读宿主常量）                                                                                                                                                                      |
| 828   | IR2-A-11：前端白名单与宿主常量逐项相同                                     | 已有    | `host.rs:217`                                                                                                                                                                                                                               |
| 851   | 悬浮层：全部键被过滤掉时不发 IPC                                           | 已有    | `host.rs:226`（「全滤掉不发命令」）                                                                                                                                                                                                         |
| 863   | 悬浮层：onOverlayHotkey 的载荷校验                                         | 已有    | `crates/hm-ui/src/overlay/hotkey.rs:143 payload_validation_matches_ts`、`:173 wire_payloads_decode`                                                                                                                                         |
| 876   | 悬浮层：onOverlayPeek 只认布尔载荷                                         | 已有·名 | `host.rs:188` 按 `bool` 反序列化，非布尔解码失败即丢（类型保证，无单独用例）；宿主 `crates/hm-app/src/overlay.rs:836 polled_decision_bypasses_lock_and_tracks_peek`（原 `…_notifies_peek`，A10 L7 `691b9371` 改名，改断言 peek 状态的进出） |
| 904   | 矩形上报：选择器与命中白名单同源，零尺寸不进                               | 已有    | `crates/hm-ui/src/overlay/hit.rs:407 rect_selector_is_the_click_through_whitelist`、`:395 hidden_nodes_do_not_report_and_coords_round_like_js`                                                                                              |
| 927   | 矩形上报：同一帧合并，集合不变不重发                                       | 部分    | `geometry.rs:1867 ignore_send_dedup`（ignore 去重）；同帧合并与矩形集合去重在 `hit.rs` 的 DOM 段，D2                                                                                                                                        |
| 952   | 矩形上报（D-8）：锁定态不报拖柄，锁定翻转即重采                            | 已有    | `hit.rs:407`、`:423 observed_attributes_match_ts_filter`（`data-locked` 在观察面里）                                                                                                                                                        |
| 990   | 矩形上报（IR2-H-17）：命中元素内部的样式写入不触发整表重采                 | D2      | `style_moves_rects` 是 DOM 判定；探针同 §3.3 G24                                                                                                                                                                                            |
| 1048  | 构建清理：cleanDist 保留 live 的 dist/tauri                                | 随删    | `clean-dist.mjs` 随 TS 删                                                                                                                                                                                                                   |
| 1071  | 装配：publishStage 覆盖入口并清理残骸                                      | 已有    | `xtask/src/tasks/stage_tauri.rs:587 publish_overwrites_hosts_last_and_cleans_leftovers`                                                                                                                                                     |
| 1100  | r13 w3-switch / r15：根 index.html 最后发布，清掉 live 里的 TS 主窗页      | 已有    | `stage_tauri.rs:587`、`:653 hm_ui_is_staged_at_root_with_host_csp`                                                                                                                                                                          |
| 1137  | 装配：CSP 追加 IPC 与资产来源且幂等                                        | 已有    | `stage_tauri.rs:546 csp_additions_seed_connect_src_and_are_idempotent`                                                                                                                                                                      |
| 1160  | D2-26：asset:texture-1.jpg 随包并映射成同源地址                            | 部分    | wp14/r14-xtask-verify `main_page_problems_follow_js`（缺纹理报错）；纹理拷贝走 hm-ui trunk `copy-file`。映射成同源地址那一半 D2                                                                                                             |
| 1189  | D1-19：零内联 style、style-src 去 unsafe-inline；tauri.conf 写装配后的 CSP | 部分    | wp14/r14-xtask-verify `repo_csps_are_one_source`、`main_page_problems_follow_js`（内联脚本）；TS 宿主页那一半随 S2 删                                                                                                                       |

#### `renderShellFixes.test.ts`（20）

| TS 行 | TS 用例                                               | 状态     | Rust 落点 / 说明                                                                                                                                                                                                                                                                                |
| ----- | ----------------------------------------------------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 40    | P1-2：solo 面板名单单源，四种窗口都进 body.solo-panel | 已有     | `crates/hm-ui/src/overlay/route.rs:36 panel_param_maps_whitelist_only`、`:67 whitelist_is_ts_order`、`ctx.rs:524 solo_window_shows_only_its_own_panel`；`body.solo-panel` 由 `phase.rs` 的 `install` 挂                                                                                         |
| 50    | P1-2：body.solo-panel 的可拖标题栏与无边框清零        | 待迁·css | overlay.css                                                                                                                                                                                                                                                                                     |
| 64    | P2-21：交手阵容显隐交给 CSS :hover                    | 待迁·css |                                                                                                                                                                                                                                                                                                 |
| 86    | P2-22：arenaSynergyI18nKey 把种族 slug 指向 race.*    | 已有·名  | 宿主 `crates/hm-data/src/arena/draft_view.rs:1213 offer_tip_parts_follow_ts_order_and_number_formats`（协同标签回退原 slug）                                                                                                                                                                    |
| 117   | P2-22：协同标签不得手拼 arena.synergy.${s}            | 随删     | TS 源码锁                                                                                                                                                                                                                                                                                       |
| 131   | P2-24：生成池搜索框只在独立面板窗渲染                 | 已有     | `crates/hm-ui/src/overlay/zoom.rs:733 gen_pool_search_only_in_solo_panels`                                                                                                                                                                                                                      |
| 145   | 记牌器启用点击固定，裁高时不裁画廊                    | 随删     | TS 源码锁（overlay.ts 的 `clickToPin: true` / `:not(.gallery)`）；行为由 `components/card_zoom.rs:2174 gallery_and_paging_match_ts` 与 D2 承接                                                                                                                                                  |
| 154   | P2-25：组卡器搜索框深色输入框样式                     | 待迁·css | main.css                                                                                                                                                                                                                                                                                        |
| 173   | X-07：组卡器标准过滤过期提示的文案                    | 待迁·css | 文案锁                                                                                                                                                                                                                                                                                          |
| 182   | N02：卡组统计失败的两条文案齐备                       | 待迁·css | 文案锁                                                                                                                                                                                                                                                                                          |
| 197   | P2-26：组卡器结果行的深色皮肤                         | 待迁·css |                                                                                                                                                                                                                                                                                                 |
| 223   | IR-E2-08：color-scheme:dark 只留 main.css 一份        | 待迁·css | CSS 那一半；skin.ts 不内联写那一半随删                                                                                                                                                                                                                                                          |
| 250   | IR-H2-01：组卡器结果行卡名不沿用压卡图白字色阶        | 待迁·css |                                                                                                                                                                                                                                                                                                 |
| 272   | P2-27：名次分布柱按像素算高                           | 部分     | 算法 `crates/hm-ui/src/pages/matches/bg_stats.rs:477 place_bar_heights_use_track_pixels`；`.bg-place-wall` 高度那一半待迁·css                                                                                                                                                                   |
| 300   | P2-28：.panel-title 补 min-width:0                    | 待迁·css |                                                                                                                                                                                                                                                                                                 |
| 311   | P2-29 后继：面板行走 .row 五通道，标记层走 .ohm-chip  | 待迁·css |                                                                                                                                                                                                                                                                                                 |
| 350   | P2-30：舞台恒为 1.4H × H                              | 部分     | 几何 `geometry.rs:1788 stage_rects_and_stage_pos_without_anchor`；CSS 半待迁·css                                                                                                                                                                                                                |
| 375   | P2-30：舞台有拖动手柄、被穿透白名单放行               | 部分     | 白名单 `geometry.rs:1006 d8_locked_rect_selector_drops_the_three_drag_handles`；CSS 半待迁·css                                                                                                                                                                                                  |
| 397   | 留牌舞台：叠在展示牌上方、可拖、进入回合后收起        | 部分     | `geometry.rs:1788`；原 `stage/mulligan.rs:488 cells_are_a_keyed_for` 已删（A10 R5 `700a0b08`：带键 `<For>` 属写法、无 DOM 终态差异），留牌格的 DOM 结构由 hm-browser 场景 A10-W-01（`crates/hm-browser/src/smoke/wovl.rs:407 w01`）断言；收起时机在宿主 `hm-core overlay_stage`；CSS 半待迁·css |
| 428   | P3：deck.source==='none' 不再显示成「自动检测」       | 待迁·css | 三态文案键齐全且 none ≠ auto；契约那一半以 Rust `DeckSource` 枚举为真源（ts-rs 生成物随 S2 删）                                                                                                                                                                                                 |

#### `rendererShared.test.ts`（19）

| TS 行 | TS 用例                                          | 状态    | Rust 落点 / 说明                                                                                                                                                                     |
| ----- | ------------------------------------------------ | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 37    | matchDurationBucket 分桶边界                     | 已有    | `crates/hm-data/src/matches/record.rs:1626 duration_buckets_match_ts_thresholds`                                                                                                     |
| 46    | matchesTotalFromPage                             | 已有·名 | `crates/hm-ui/src/pages/matches/store.rs:548 paging_guards_match_ts`                                                                                                                 |
| 54    | matchesCanLoadOlder                              | 已有·名 | 同上                                                                                                                                                                                 |
| 65    | facetOptions：服务端优先，当前值保留             | 已有    | `pages/matches/filters.rs:430 facet_options_read_host_filter_options_and_keep_selection`、`store.rs:533 options_keep_the_selected_value`                                             |
| 83    | replayArrowTarget                                | 已有    | `pages/matches/replay.rs:603 arrow_target_prefers_focus_then_latest_expanded`                                                                                                        |
| 93    | dropReplayCursor：折叠即删该行游标               | 已有·名 | `replay.rs:584 cursors_keep_insertion_order_and_clamp`                                                                                                                               |
| 105   | errorText 压成一行并截断                         | 已有    | `crates/hm-ui/src/fatal.rs:648 error_text_matches_ts_error_text`                                                                                                                     |
| 122   | OVERLAY_IGNORE_CLOSEST_SEL：.pop-pin-hint 可点击 | 已有    | 本包新增 `crates/hm-ui/src/overlay/geometry.rs:1921 pinned_pop_hint_and_related_cards_stay_clickable`                                                                                |
| 126   | OVERLAY_IGNORE_CLOSEST_SEL：.pop-rel-card 可点击 | 已有    | 同上                                                                                                                                                                                 |
| 132   | makeScopedSlot：嵌套按层恢复                     | 随删    | TS 槽位工具；hm-ui 由 leptos Owner 管作用域                                                                                                                                          |
| 172   | arenaHighWinRuns：按赛制门槛筛                   | 已有    | `crates/hm-data/src/arena/season.rs:398 high_win_ranks_match_ts_filter_and_sort`                                                                                                     |
| 190   | hsArtTileCss：url() 值加引号                     | 已有    | `crates/hm-ui/src/components/mod.rs:286 tile_css_uses_cache_scheme_and_quotes`                                                                                                       |
| 208   | O-03：shared/overlay.ts 的每个导出都有生产消费者 | 随删    | TS 导出面                                                                                                                                                                            |
| 251   | O-03：悬浮层不再持有手抄副本                     | 随删    | TS 源码锁                                                                                                                                                                            |
| 277   | L-23：本地玩家未解析在悬浮层与主窗各有一行告警   | 部分    | 宿主出告警：`crates/hm-core/src/deck_panel.rs:1826 alerts_rank_err_over_warn_over_unknown`；键存在性由 i18n-audit 与 `crates/hm-ui/src/source_gate_tests.rs` 管；TS 源码锁那一半随删 |
| 313   | R06：同键失效后释放在途所有权                    | 已有·名 | `crates/hm-ui/src/pages/matches/fetch.rs` 的 `summary_requests_own_their_key` 等（r15-del-main-ts §4.1 matchesSummaryPendingDom 行）                                                 |
| 346   | mergeRefreshedMatchPage                          | 已有    | `store.rs:563 merge_refreshed_keeps_older_prefix_like_ts`                                                                                                                            |
| 362   | rankMedalParts                                   | 已有    | `crates/hm-data/src/matches/record.rs:1420 rank_label_matches_ts_rank_medal_parts`                                                                                                   |
| 377   | IR2-C-01：段位按 StarLevel 显示与打分            | 已有    | `record.rs:1475 match_rank_score_matches_ts_star_level_scoring`、`crates/hm-data/src/matches/view.rs:1021 rank_series_uses_star_level_and_skips_unreliable_legacy_points`            |

#### `rendererDom.test.ts`（18）

| TS 行 | TS 用例                                                  | 状态    | Rust 落点 / 说明                                                                                                         |
| ----- | -------------------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------ |
| 103   | applyI18nAttrs：四种标记各写各的属性                     | 随删    | TS 静态 `data-i18n*` 回填；hm-ui 按 `Tr` 响应式取词（`data-i18n*` 只作标记，值由 `tr.t(...)` 写）                        |
| 144   | applyI18nAttrs：可只作用于子树                           | 随删    | 同上                                                                                                                     |
| 162   | btnLabel                                                 | 随删    | TS 工具函数                                                                                                              |
| 177   | fillSelect                                               | 随删    | 同上                                                                                                                     |
| 216   | preserveScrollTop：重建塌缩的 scrollTop 回写             | 随删    | TS 整建专属；hm-ui 带键列表不整建（w4-parity-audit-b §8 R1）。滚动保持走 D2                                              |
| 240   | bindImgSrcFallback：按序换 src                           | 部分    | 回退链 `crates/hm-ui/src/components/mod.rs:366 pop_urls_premium_key_then_plain_key_then_cdn`；onerror 逐个换源是 DOM，D2 |
| 267   | bindImgSrcFallback：候选全空直接 onExhausted             | D2      |                                                                                                                          |
| 280   | makeTileLazyLoader：prepare / reset                      | 已有    | `crates/hm-ui/src/overlay/bg/tiles.rs:171 tile_plan_follows_ts_lazy_loader`、`:184 lazy_tile_constants_match_ts`         |
| 295   | IR2-H-14：回填过的卡图在新行上直接写背景                 | 已有·名 | `tiles.rs:171`（本窗口回填过的直接写）                                                                                   |
| 340   | onAsync                                                  | 随删    | TS 工具函数                                                                                                              |
| 362   | cardPop：文字 / 卡牌共用唯一宿主，生成池按配置隐藏搜索框 | 部分    | `zoom.rs:733 gen_pool_search_only_in_solo_panels`、`components/card_zoom.rs:2436 pop_class_states`；hide 生命周期 D2     |
| 439   | cardPop：相关卡可点击画廊，clickToPin 再点同卡收起       | 部分    | `card_zoom.rs:2174 gallery_and_paging_match_ts`；点击固定 D2                                                             |
| 491   | cardPop：Tab 到卡牌行出大图（UI-17）                     | D2      | 焦点行为                                                                                                                 |
| 536   | UI-19：悬浮层图标构造与 svgIcon 是同一个函数             | 随删    | TS 源码锁                                                                                                                |
| 545   | UI-19：Tauri 命中矩形白名单与 webview 穿透白名单同表     | 已有    | `hit.rs:407 rect_selector_is_the_click_through_whitelist`                                                                |
| 554   | UI-19：折叠箭头直出图标                                  | D2      | `FoldHead`（`ctx.rs:430` 文档）自绘 `.chev`，无单测                                                                      |
| 572   | 图标 helper 只剩一份                                     | 随删    | TS 源码锁                                                                                                                |
| 597   | C2-17：卡行拼小写稀有度类                                | 已有    | `crates/hm-ui/src/components/card_row.rs:462 gem_class_whitelists_rarity_and_adds_quality_and_cost_delta`                |

#### `uiMode.test.ts`（12，prep 保留的那 12 条）

| TS 行 | TS 用例                                                    | 状态     | Rust 落点 / 说明                                                                                                                                                                |
| ----- | ---------------------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 45    | 默认值 / 迁移 / 枚举值已归 Rust 设置层                     | 已有     | `crates/hm-app/tests/port_settings_schema.rs:89 ui_mode_setting_is_a_two_value_enum_and_old_files_land_on_expert`                                                               |
| 61    | helpLevel 已彻底删除                                       | 已有     | `crates/hm-contract/tests/port_settings.rs:110 retired_features_stay_retired`（扫 hm-ui / 契约 / locale / 样式）；TS 扫描面随删                                                 |
| 78    | 模式判定一律写 !== expert                                  | 已有     | `port_settings.rs:86 ui_mode_falls_back_to_normal_and_is_always_on_the_wire`（数据面）；TS 源码扫描随删                                                                         |
| 100   | 关键牌（gameChangers）已彻底移除                           | 已有     | `port_settings.rs:110`                                                                                                                                                          |
| 122   | 抽牌概率只回来「每行下一抽 %」                             | 已有     | `port_settings.rs:110`                                                                                                                                                          |
| 146   | 战场部件的宿主节点都在且初始 hidden                        | 随删     | overlay.html 宿主页源码锁，S2 删页；hm-ui 声明式渲染，节点有无归 D2 对拍                                                                                                        |
| 159   | 战场部件不吃鼠标                                           | 待迁·css | overlay.css 的 pointer-events                                                                                                                                                   |
| 175   | 贴屏浮窗闸门：inGame + showSecrets                         | 已有·名  | 宿主 `crates/hm-core/src/opp_panel.rs:1750 live_secrets_title_count_and_float_gate`（`float_ready`）                                                                            |
| 197   | 墓地：两块面板的墓地走 gravePanelVisible                   | 已有·名  | `crates/hm-ui/src/overlay/hud/grave.rs` 的用例（w4-opp-b），口径在宿主                                                                                                          |
| 214   | 奥秘候选的「已排除」走 excluded                            | 已有     | `crates/hm-ui/src/overlay/hud/mod.rs:418 row_class_order_matches_ts_class_list_adds`                                                                                            |
| 226   | 对手手牌标记层两档都出                                     | 已有·名  | `port_settings_schema.rs:129 opp_hand_markers_are_registered_on_every_surface`；几何与拖柄在 `stage/hand_markers.rs` 的用例                                                     |
| 259   | 回合单位单源：TURN tag 与 NUM_TURNS_IN_HAND 都过 gameRound | 已有·名  | 宿主 `opp_panel.rs` `opp_hand_turn_label_folds_half_turns`、`deck_panel.rs:1971 turn_no_only_in_game_without_result`、`overlay_stage.rs:800 marker_round_matches_the_chip_turn` |

#### `contractVectors.test.ts`（10）→ 全部随删

10 条都是 TS ↔ Rust 对拍：`vectors.ts` 由 `crates/hm-app/tests/ts_contract.rs` 生成，与 S2 同批删。Rust 侧真源用例如下。

| TS 行 | TS 用例                                      | 状态 | Rust 真源                                                                                                               |
| ----- | -------------------------------------------- | ---- | ----------------------------------------------------------------------------------------------------------------------- |
| 110   | C1-11：对拍向量本身非空                      | 随删 | —                                                                                                                       |
| 116   | matches.ts 胜率 / W-L / 时长桶等与 Rust 一致 | 随删 | hm-data `matches::record` / `view` 用例                                                                                 |
| 150   | cardId.ts 与 hm_core::card_id 一致           | 随删 | `crates/hm-core/src/card_id.rs` 用例                                                                                    |
| 162   | arena.ts 赛制推断与高胜门槛                  | 随删 | `crates/hm-data/src/arena/season.rs` 用例                                                                               |
| 175   | IR-G3-10：cardArt 回源链                     | 随删 | hm-data `art::url` 用例；hm-ui `components/mod.rs:319 render_urls_match_ts_and_host_vectors`                            |
| 197   | IR-G3-02：cardArt 归一与缓存键               | 随删 | 同上                                                                                                                    |
| 217   | r7-wasm0a：SPECIAL_COUNTER_IDS 同序同集      | 随删 | `crates/hm-core/src/counters.rs:108 ids_are_unique_and_round_trip`、`:126 ids_agree_with_serde_names_and_default_order` |
| 226   | w3-host-counters：小节归属 / 对手侧可得      | 随删 | `counters.rs:228 counter_tone_matches_special_counter_tone`、`:200 counter_side_available_matches_the_shared_tables`    |
| 243   | D-1：手写 TS 不重复声明契约类型              | 随删 | —                                                                                                                       |
| 296   | P3-3：宿主 SkinVM 与 TS 注入器逐键一致       | 随删 | `crates/hm-contract/tests/skin.rs:2033 skin_frame_vm_matches_the_injector`                                              |

#### `sharedModules.test.ts`（9）

| TS 行 | TS 用例                                                          | 状态    | Rust 落点 / 说明                                                                                                                                                   |
| ----- | ---------------------------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 59    | shouldShowCounter 三态                                           | 已有    | `crates/hm-core/src/counters.rs:179 should_show_counter_three_states`                                                                                              |
| 86    | 对手侧不可得 / 单例计数器表                                      | 已有    | `counters.rs:200 counter_side_available_matches_the_shared_tables`                                                                                                 |
| 122   | 每个计数器 id 在 COUNTER_SPECS 里恰好一次                        | 已有    | `crates/hm-core/src/counters/badges.rs:1292 every_counter_id_has_exactly_one_badge_under_always`                                                                   |
| 147   | SKIN_SETTING_DEFAULTS 与出厂设置夹具 12 键逐值相等               | 随删    | TS 常量随删；夹具 `ts-default-settings.json` 本就是 Rust 默认值的对拍面（hm-app `settings_compat`）                                                                |
| 173   | 卡图协议前缀可注入，cardArtUrl / cardArtCss 只由归一后的请求决定 | 已有·名 | `components/mod.rs:286`、`:304 tile_urls_put_cache_scheme_first_and_skip_invalid_ids`                                                                              |
| 241   | 主播遮罩的起点动作、窗口期、显隐与定时器                         | 已有    | 宿主 `crates/hm-core/src/overlay_stage.rs:1109 streamer_mask_start_reset_clear_keep`；hm-ui `overlay/streamer.rs:378 mask_timer_rekeys_on_game_or_deadline_change` |
| 290   | 原型统计三级回退                                                 | 已有    | `crates/hm-core/src/opp_panel.rs:1181 archetype_lookup_falls_back_three_levels`                                                                                    |
| 315   | 回放「截至第 N 步」的出牌切片                                    | 已有    | `crates/hm-ui/src/pages/matches/replay.rs:620 plays_through_counts_by_card_up_to_step`                                                                             |
| 339   | 竞技场选牌胜率色阶                                               | 已有    | `crates/hm-data/src/matches/record.rs:1794 wr_tone_matches_ts_arena_offer_wr_tone`                                                                                 |

#### 其余共享层 16 个（55 条）

| 文件                   | TS 行                 | TS 用例                                                            | 状态       | Rust 落点 / 说明                                                                                                                                                           |
| ---------------------- | --------------------- | ------------------------------------------------------------------ | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `deckFingerprint`      | 101                   | vectors.json 与 Rust 指纹逐字符相同                                | 随删       | 对拍；Rust `crates/hm-core/src/deckstring.rs:809 fingerprint_matches_ts_json_shape`                                                                                        |
|                        | 111                   | random-valid.json：200 个随机码                                    | 随删       | 对拍；Rust 解码 `deckstring.rs:776 decodes_real_code` 与金标 deckstring 向量                                                                                               |
|                        | 124                   | invalid.json：Rust 拒绝的码这边也解不出                            | 随删       | `deckstring.rs:785 rejects_by_contract_message`                                                                                                                            |
|                        | 133                   | textVectors：分享文本抽码                                          | 随删       | `deckstring.rs:855 extracts_code_from_share_text`                                                                                                                          |
|                        | 148                   | 同一牌表的不同编码 → 同一指纹                                      | 随删       | `deckstring.rs:839 clipboard_ignores_the_same_list_written_differently`                                                                                                    |
|                        | 192                   | 切换卡组弹层：当前卡组以另一种编码存在库里也认得出（A3-07）        | 已有·名    | 宿主按指纹认副本、下发 `deck.libDeckId`；hm-ui `overlay/tools_pop.rs` 的 `:625 deck_pick_rows_mark_current_and_trim_names`（按 `libDeckId` 标当前、库里已删的 id 不标）；源码锁 `deck_pick_reads_host_lib_deck_id` 已随 A10 L3 `ffd6b641` 删，线上名由 `frame.rs:561 slim_fields_match_the_contract` 锁 |
| `rendererCardArt`      | 37                    | 小图背景走 card-art://，url() 带引号                               | 已有       | `components/mod.rs:286`                                                                                                                                                    |
|                        | 49                    | 整卡渲染第一档 card-art://，CDN 在后                               | 已有       | `components/mod.rs:319 render_urls_match_ts_and_host_vectors`                                                                                                              |
|                        | 65                    | 卡行背景（同步路径）写缓存协议地址                                 | 已有·名    | `components/mod.rs:304`                                                                                                                                                    |
|                        | 79                    | 懒加载回填的也是缓存协议地址                                       | 已有·名    | `overlay/bg/tiles.rs:171`                                                                                                                                                  |
|                        | 102                   | IR-G3-10：img 回退链 CDN 段与宿主回源逐条相同                      | 已有       | `components/mod.rs:319`（读宿主向量）                                                                                                                                      |
|                        | 136                   | IR2-A-15：浮窗回退链：品质键 → 普通键 → CDN                        | 已有       | `components/mod.rs:366 pop_urls_premium_key_then_plain_key_then_cdn`                                                                                                       |
|                        | 164                   | IR2-A-15：悬停品质卡时浮窗第一档是品质键                           | 已有·名    | `:366`、`components/card_zoom.rs:2354 premium_art_upgrade_only_from_plain_tier`                                                                                            |
| `rendererReviewUi`     | 15                    | 对手 HUD 与我方对称，奥秘只认权威计数                              | 已有·名    | `crates/hm-ui/src/overlay/hud/hp.rs:315 pills_order_low_hp_armor_and_opp_counts`                                                                                           |
|                        | 84                    | 对手法力上限缺省回退 counters.oppMaxResources                      | 已有·名    | `hud/hp.rs:305 mana_line_matches_ts_mana_crystal_line`（回退在宿主）                                                                                                       |
|                        | 115                   | 计数器 hover 复用唯一 #card-pop 的文字模式                         | 部分       | `overlay/badges.rs` 调 `tip::show_text_pop`（模块头写明）；DOM D2                                                                                                          |
|                        | 152                   | 竞技场空态使用 waiting-card 骨架                                   | 已有·名    | hm-ui `overlay/arena/*` 的用例（w5-arena）                                                                                                                                 |
|                        | 187                   | 地下竞技场输后重抽仍是选秀态（B3-12）                              | 已有·名    | 宿主 `crates/hm-data/src/arena/draft_view.rs` 的 redraft 用例；hm-ui `arena/stage.rs:679 redraft_and_miss_kinds`                                                           |
|                        | 217                   | 战棋环境信息：bg-chip，生命曲线独立                                | 部分       | `crates/hm-ui/src/overlay/bg/env.rs:272 shop_chip_classes_follow_ts_order`；网格那一半待迁·css                                                                             |
| `rendererI18nResidue`  | 33                    | fmtPlural：英文 n=1 取 .one                                        | 已有       | `crates/hm-ui/src/i18n.rs:310 plural_category_zh_is_always_other_en_one_only_for_1`、`:318`、`ui_text.rs:193`                                                              |
|                        | 52                    | 每个 .one 变体都有基键且两语种成对                                 | 运行期     | `cargo xtask i18n-audit --check`（复数变体按基键算）                                                                                                                       |
|                        | 62                    | 工具条按钮与三枚拖柄的 aria-label 全部来自 locale                  | 已有·名    | `overlay/tools.rs:587 tool_buttons_match_overlay_html`、`stage/hand_markers.rs:1298 handle_label_follows_window_tracking`；键存在由 `source_gate_tests.rs` 管              |
|                        | 95                    | 副标题 chip 图标走 svg，locale 不留字符图标                        | 待迁·css   | locale 扫描；hm-ui 侧 `deck/header.rs:502 sub_chips_follow_deck_ts_order`                                                                                                  |
|                        | 149                   | D1-10：英文计数名词都有 .one，调用点 fmtPlural                     | 待迁·css   | locale 那一半；TS 调用点源码锁随删                                                                                                                                         |
|                        | 189                   | D1-10：渲染层不写死全角标点                                        | 待迁·xtask | 扫描面换成 hm-ui 源码字符串，可并入 `crates/hm-ui/src/source_gate_tests.rs`；删 TS 后无落点（§0.4）                                                                                                |
| `rendererLog`          | 35                    | sink 就位前的异常先缓冲，就位时补发                                | 随删       | hm-ui 没有「sink 未就位」阶段：`fatal.rs:435` 起同步 `invoke_detached("renderer_log")`                                                                                     |
|                        | 53                    | 缓冲只留最近 10 条                                                 | 随删       | 同上                                                                                                                                                                       |
|                        | 67                    | 正文带栈并截到上限                                                 | 已有       | `crates/hm-ui/src/fatal.rs:662 log_text_prefixes_kind_and_caps_length`                                                                                                     |
|                        | 81                    | sink 抛错不外溢                                                    | 随删       | Promise 交给 JS `Boolean` 收尾（`fatal.rs:13`）                                                                                                                            |
|                        | 104                   | showFatalBanner 画横幅的同时上报                                   | 已有·名    | `fatal.rs:594/612 banner_text_*`、`:738 overlay_mode_paints_ts_overlay_line`                                                                                               |
|                        | 124                   | shim：renderer_log({ payload: { level, message } })                | 已有·名    | 宿主 `crates/hm-app/src/ipc/renderer_log.rs:245 renderer_log_replies_match_the_hand_built_json`                                                                            |
| `r7UiBUnits`           | 29                    | IR2-G-17：代理地址行挂「手动指定」依赖                             | 已有·名    | hm-app `settings/ui_schema_tests.rs` 的 `dep_rules_gate_the_rows_they_guard`；`pages/settings/actions.rs:1772 proxy_url_shape`                                             |
|                        | 38                    | IR2-G-20：设置行说明 ≤60 字（宿主行表 76 行）                      | 待迁·css   | prep 改读 `CONTRACT_VECTORS.settingsUiRows`（TS 生成物，S2 删）。迁时改读 Rust `settings_ui_schema()`                                                                      |
|                        | 71                    | IR2-G-20：确认框 / 状态行 / 设置说明不列内部文件名                 | 待迁·css   |                                                                                                                                                                            |
|                        | 99                    | IR2-G-20：带「实验」角标的行标签里不重复「实验性」                 | 待迁·css   |                                                                                                                                                                            |
|                        | 115                   | IR2-G-20：一次性提示按字数停留                                     | 已有       | `crates/hm-ui/src/overlay/tools.rs:629 reading_ms_scales_with_characters`                                                                                                  |
|                        | 125                   | IR2-E-34：两种复盘命名与图标可区分                                 | 待迁·css   |                                                                                                                                                                            |
| `skinMatrixParity`     | 168 / 202 / 363 / 391 | 皮肤全矩阵：宿主 SkinVM 与 TS 引擎逐键相同等 4 条                  | 随删       | 4 条。TS ↔ Rust 对拍；Rust 唯一真源 `tests/skin.rs:2033`；391 的形状闸在 hm-ui `skin.rs:663 sanitize_drops_foreign_keys_long_values_and_non_strings`                       |
| `sharedTypes`          | 26 / 35 / 62          | rank 单源、生成物扁平、内联形状归 CardLiteVM                       | 随删       | 3 条，TS 类型层                                                                                                                                                            |
|                        | 76                    | P2-31：传奇分数严格高于任何非传奇分数                              | 已有       | `crates/hm-data/src/matches/record.rs:1475 match_rank_score_matches_ts_star_level_scoring`                                                                                 |
| `tauriEventTarget`     | 101                   | AR-04：每条订阅都带本窗口目标                                      | 随删       | TS listen 目标；hm-ui `bridge::listen_*` 只听本窗口                                                                                                                        |
|                        | 121                   | AR-04：悬浮层 + 独立面板下 toggle-panel 每扇窗只翻一次             | D2         | 多窗口真机 / D2                                                                                                                                                            |
|                        | 146                   | AR-04：一次广播每扇窗只交付自己那一帧                              | 已有       | 宿主 `crates/hm-app/src/state.rs:1996`、`:1604 renderer_ready_does_not_starve_other_windows_of_a_new_frame`                                                                |
|                        | 172                   | CR-60：热键推送载荷非法的一律丢弃                                  | 已有       | `overlay/hotkey.rs:143`、`:173`                                                                                                                                            |
| `rendererR5Units`      | 25                    | IR-H2-11：下载进度按 KB / MB / GB 换单位                           | 已有       | `crates/hm-ui/src/ui_text.rs:346 byte_count_matches_format_byte_count`                                                                                                     |
|                        | 43                    | IR-G1c-05：race.* 覆盖卡库里可收集卡用到的全部种族                 | 待迁·xtask | 读卡库数据与 locale 的覆盖锁（可放 hm-data 用例或 i18n-audit 动态族）；战棋白名单那一半有 `dom_i18n.rs:51`，其余删 TS 后无落点（§0.4）                                                                                                      |
|                        | 69                    | IR-E-04：设置页计数器小节与悬浮层 tone 逐项一致                    | 已有       | `crates/hm-core/src/counters.rs:228 counter_tone_matches_special_counter_tone`、`:300 badge_tables_are_the_settings_tables`（r13-host-p3 ⑥ 收成单源）                      |
|                        | 96                    | IR-H2-10：三个键补 .one，调用点走 fmtPlural                        | 待迁·css   | locale 那一半；调用点随删                                                                                                                                                  |
| `proxyPacHint`         | 32                    | IR2-D-02：代理行内提示 ≤60 字                                      | 待迁·css   |                                                                                                                                                                            |
|                        | 52                    | IR2-D-02：「更多说明」两语种都在                                   | 待迁·css   |                                                                                                                                                                            |
|                        | 74                    | IR2-D-02：契约注释与 README 写新口径                               | 待迁·css   | 文案 / 注释锁                                                                                                                                                              |
|                        | 87                    | IR2-D-02：宿主接了 WinHTTP 逐地址代理回调                          | 已有       | `repo_locks.rs` `system_proxy_uses_winhttp`（r15-xtask-finish 迁）                                                                                                         |
| `cardMarkersShared`    | 10                    | T-11：MARKER_I18N 覆盖全部 TRACKED_MECHANICS，键形状 marker.<机制> | 运行期     | hm-ui 按 `marker.{m.as_str()}` 动态拼键（`overlay/opp/hand.rs:258`、`opp/lists.rs:287`）；i18n-audit 的 `marker.` 动态族按代码值域登记（i18nAudit 75）                     |
|                        | 15                    | T-11 / O-03：showPossibleCount 是 re-export 非副本                 | 随删       | TS 源码锁                                                                                                                                                                  |
|                        | 26                    | T-11：不再手拼 `marker.${m}`                                       | 随删       | TS 源码锁（hm-ui 现在就是按机制名拼，口径由 i18n-audit 管）                                                                                                                |
| `skinInjectDom`        | 69                    | 皮肤设置没变的帧不重算、不写 localStorage                          | 部分       | `crates/hm-ui/src/skin.rs:798 stale_keys_are_previous_minus_next`、`:703 cached_meta_json_round_trips`；写入次数 D2                                                        |
|                        | 111                   | IR-E2-06：data-base 按真实底色明暗档定                             | 已有       | `skin.rs:677 cached_meta_reads_true_surface_tone`；`tests/skin.rs:1506`                                                                                                    |
|                        | 144                   | 指纹键表覆盖全部 skin* 设置键与 overlayOpacity                     | 随删       | hm-ui 读宿主 `SkinFrameVM`，前端没有指纹                                                                                                                                   |
| `copyR7a`              | 28 / 44 / 60          | IR2-D-11 / D-12 / G-10 文案                                        | 待迁·css   | 3 条，locale 文案锁                                                                                                                                                        |
| `skinVmParityDom`      | 104                   | 按宿主 SkinVM 写出的文档与按设置派生的逐项相同                     | 随删       | TS 两条路径的对拍                                                                                                                                                          |
| `fakeBridgeDefaults`   | 24                    | 假桥缺省回包与宿主同形                                             | 随删       | TS 替身；D2 有自己的 `mock/tauri-mock.js`                                                                                                                                  |
| `contractFieldReaders` | 262                   | IR2-D-14：契约里渲染层零读取的字段都有归类                         | 待迁·xtask | 规约 §2.5：「零读取字段登记」对 Rust 仍有意义，建议改成 xtask 扫 hm-ui 字段读取（r15-xtask-finish，可选）                                                                  |

### 4.4 锁类 5 个（64 条）

U4 = A：文本层的 CSS / 文案 / HTML 锁由 r15-css-locks 迁成 `cargo test -p xtask` 原生用例（已有 `wp15/r15-css-locks` 分支），对比度算术复用 hm-contract 的 skin 对比度函数。靠 happy-dom 算层叠的落 D2。

| 文件                      | TS 行                                                                                                                | 状态     | 说明                                                                                                                                                                                         |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `layoutLocks`（23）       | 67、85、106、128、164、179、232、277、335、385、399、416、439、453、503、520、538、560、577、596、630、646、722      | 待迁·css | 23 条全是读 CSS 文本的正则锁。prep 把其中两条的 TS 前提改锁 hm-ui 源码（`decklib/row.rs` 的 `class:is-expanded=`、`settings/skin.rs` 的 `<span class="skin-prev-wrap">`），迁时照搬          |
| `tokens`（23）            | 43、88、101、114、138、154、165、176、209、334、376、413、450、468、491、543、737、795、1028、1101、1129、1152、1171 | 待迁·css | 23 条。413 / 450 / 468 / 491 / 543 / 737 / 795 是对比度算术；1028（D1-15 每个类选择器都有 DOM 来源）的 DOM 来源已在 prep 换成 hm-ui Rust 源码 + 两份 trunk 页 + boot.js；334 的扫描面去掉 TS |
| `domI18n`（13）           | 107                                                                                                                  | 随删     | `[data-i18n]` 节点内无子元素：TS `applyI18n` 写 textContent 专属，overlay.html 宿主页随 S2 删                                                                                                |
|                           | 125                                                                                                                  | 运行期   | zh / en 键集合一致：`i18n-audit --check` 值域对拍                                                                                                                                            |
|                           | 158、169、185、195、271                                                                                              | 待迁·css | 5 条 locale 文案锁（158 的部落白名单以 Rust `BG_TRIBE_RACES` 为真源）                                                                                                                        |
|                           | 254                                                                                                                  | 已有     | `data-i18n*` 引用的键两份 locale 都有：hm-ui 侧 `crates/hm-ui/src/source_gate_tests.rs`（含 `data-i18n*` 写法）；overlay.html 那一份随 S2 删                                                 |
|                           | 292、360、427                                                                                                        | 待迁·css | icons.svg 唯一且覆盖 68 枚；宿主页与源码引用的 `#i-*` 都能解析（扫描面换成 hm-ui 两页 + Rust 源码）                                                                                          |
|                           | 457                                                                                                                  | 随删     | 「第 2 档悬浮层宿主节点都在」：overlay.html 宿主页源码锁；hm-ui 声明式渲染，节点有无归 D2 对拍                                                                                               |
|                           | 473                                                                                                                  | 待迁·css | EN-17：CSP 不放行 `file:`；三份 CSP 同源由 wp14/r14-xtask-verify `repo_csps_are_one_source` 锁                                                                                               |
| `lightTileRowStates`（3） | 226、293、310                                                                                                        | D2       | 规约 §2.5：靠 happy-dom 算层叠。226 / 293 的对比度算术那一半，r15-css-locks 可以顺手迁                                                                                                       |
| `cssCascadeFixture`（2）  | 35、66                                                                                                               | D2       | 层叠缓存夹具的自检，夹具随 TS 删                                                                                                                                                             |

## 5. 本包新增的 Rust 用例（16 条）

全部只追加在已有 `#[cfg(test)] mod tests` 的末尾，生产代码零改动。按规约 §1 没有编译、没有运行，只跑了 `cargo fmt` 与 `node scripts/rust-lint-attrs.mjs`（ok）。

| 文件:行                                        | 用例                                                                                                                                             | 对应                     |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------ |
| `crates/hm-ui/src/overlay/deck/turn.rs:613`    | `budget_tone_and_progress_boundaries_match_ts`                                                                                                   | G01                      |
| `crates/hm-ui/src/overlay/deck/turn.rs:629`    | `tick_delay_matches_ts_vectors_and_never_drifts`                                                                                                 | G08                      |
| `crates/hm-ui/src/overlay/deck/turn.rs:650`    | `clock_gate_ports_turn_timer_should_run`                                                                                                         | G18                      |
| `crates/hm-ui/src/overlay/geometry.rs:1909`    | `turn_progress_scale_ports_ts_vectors`                                                                                                           | G09                      |
| `crates/hm-ui/src/overlay/geometry.rs:1921`    | `pinned_pop_hint_and_related_cards_stay_clickable`                                                                                               | rendererShared 122 / 126 |
| `crates/hm-ui/src/overlay/phase.rs:588`        | `halo_follows_the_clamped_light_alpha`                                                                                                           | G11                      |
| `crates/hm-ui/src/overlay/phase.rs:610`        | `font_scale_var_writes_js_numbers`                                                                                                               | G12                      |
| `crates/hm-ui/src/overlay/deck/waiting.rs:469` | `coach_line_names_the_toggle_overlay_hotkey_with_real_dict`                                                                                      | G19                      |
| `crates/hm-ui/src/overlay/deck/mod.rs:542`     | `alert_text_is_never_hard_truncated`                                                                                                             | G36 逻辑半边             |
| `crates/hm-ui/src/overlay/hud/secrets.rs:597`  | `arena_secret_note_says_arena_pool_in_both_locales`                                                                                              | G21                      |
| `crates/hm-browser/src/smoke/wovl.rs:407`      | ~~`widget_root_carries_card_id_around_the_stats`~~（`mulligan.rs:504`，A10 W-ovl 删除）→ hm-browser 场景 `A10-W-01`（`w01`）                     | G23                      |
| `crates/hm-ui/src/overlay/hotkey.rs:243`       | ~~`lock_paths_collapse_floating_pops`~~（A10 L3 `ffd6b641` 删除）→ 行为用例 `toggle_lock_reacts_by_flip_direction`                               | G25                      |
| `crates/hm-ui/src/overlay/tools.rs:671`        | ~~`lock_badges_and_data_locked_follow_ux3`~~（A10 L3 `ffd6b641` 删除）→ 只留取词键 `lock_badge_keys_exist_in_both_dictionaries`，DOM 半边 → hm-browser 场景 `A10-W-21`（`wovl_lock.rs:266 w21`） | G26                      |
| `crates/hm-ui/src/overlay/tip.rs:782`          | ~~`name_tip_only_when_truncated_and_title_is_stashed`~~（A10 L3 `ffd6b641` 删除）→ 行为用例 `name_tip_only_when_truncated_and_title_is_restored` | G27                      |
| `crates/hm-core/src/deck_panel.rs:2056`        | `unreliable_wr_line_marks_low_sample`                                                                                                            | G14 ③                    |
| `crates/hm-core/src/deck_panel.rs:2081`        | `deck_known_source_covers_five_wire_literals`                                                                                                    | G17                      |

棘轮：hm-ui 原生 +14，根工作区 +2（都在 hm-core 的单元测试里，不新增测试二进制）。MIN_TESTS / test-floor 由编排者回写。

## 6. 发现与提醒

### 6.1 对等审计 P3 的闭环（规约 §1.1-5）

按审计报告与 fix 报告逐条核对：

- audit-a 的 P3 #110 / #113 / #127 / #136：r14-ovl-fix-a 全修；
- audit-b 的 P3 #11 / #30 / #58 / #66 / #84 / #103：r14-ovl-fix-b 全修；
- audit-c 的 P3 C-06 / C-41 / C-46 / C-57 和性能项 R-6 由 r14-ovl-fix-c 修，C-75 与 audit-a #136 同根，由 r14-ovl-fix-a 修。

剩一项没收干净，登记为 **已知、r16**：

| 条号      | 现状                                                                                                                                                                                                                                                                  | 建议                                                                                                                  |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| C-46 余项 | fix-c 给金币胶囊、血线行、英雄行、英雄名字、随从池图钉 5 处接了 `follow_tip`。随从池名字（只在换语言时变）、今日战棋行（对局中不变）、环境区商店 / 部落 chip（R-2：买走一张后按下标原位改写，悬停中的 chip 文案会变）没接。`overlay/tip.rs` 现在没有 MutationObserver | r16：在 tip 委托里对**当前锚点**挂一个只看 `title` / `data-tip*` 的 MutationObserver，一次收干净（fix-c §2 原文建议） |

fix-a / fix-b 的「不修项」不是 P3，不在此列：#136 的热键收起触发面属产品取舍；boot.js 的 wasm 加载失败兜底归 r15-ovl-host-gaps；§8 R4 / R6 / R7 是观察项。

### 6.2 删 `src/test` 前要先做的事

1. **8 条与 TS 无关的锁**（§0.2）：toolchainConfig 337 / 421 / 529、rustLintAttrs 35、proxyPacHint 87、uiSizeBudget 409、buildManifest 331、installerHardening 271。它们读的是 Rust 源码、`Cargo.toml`、docs 或配置，只是用例写在 TS 里。漏迁就是静默丢锁。
   - **已做**（r15-xtask-finish）：8 条迁成 `xtask/src/repo_locks.rs` 的原生用例，用例名写在 §4 各行。
   - 根 `Cargo.toml` 第 81 / 92 行和 `crates/hm-ui/Cargo.toml` 第 32 行的注释都写着由 `src/test/rustLintAttrs.test.ts` 锁住。迁完后要把注释里的出处一起改掉（已改，`docs/rust/02` §2 的出处同改）。
2. **`src/test/fixtures/ui-size-vectors.json`** 要先搬到 `xtask/fixtures/`（`xtask/src/tasks/ui_size.rs:1282` 读它），规约 §2.1 已列。**已搬**（r15-xtask-finish）。
3. **golden-diff 的 git 端到端**（§4.2 goldenDiffCheck 7 条待迁 + 4 条部分）：原来靠 `scripts/xtask-parity.sh` 两版对跑兜底，de-npm 删 parity 后就没有保护了。建议 r15-xtask-finish 先补 `xtask/tests/golden_diff_audit.rs`。
4. **test-floor 要先接进 CI**（buildManifest 346 / 382；风险 7）。任务已实现为 `cargo xtask min-tests`（别名 `test-floor`，下限文件 `xtask/min-tests.json`），接进 CI 归 r15-de-npm。

### 6.3 xtask 里还写着 npm 的提示文案

de-npm 之后这些提示会指向不存在的命令，建议 r15-xtask-finish 或 r15-de-npm 一并改成 `cargo xtask …`。现状（`d207e510` 重核）：

- `xtask/src/tasks/notices.rs`：「重新生成：npm run notices:third-party」——已改 `cargo xtask notices`；
- `xtask/src/tasks/stage_tauri.rs` 的「先跑 npm run build / build:ui」「重跑 npm run build:ui」（`stage_ts_trees`、`warn_if_hm_ui_stale`、
  `stage_hm_ui` 三处）——已改（`d207e510`：提示改 `cargo xtask build-ui`；`stage_ts_trees` 随 TS 两窗删除）；
- `xtask/src/tasks/ui_size.rs`：「先 npm run build:ui」——已改 `cargo xtask build-ui`；
- `xtask/src/tasks/cross_win.rs:38`：已改 `cargo xtask cross-win`；**`:154` 仍是**「先跑 `npm run build:ui && npm run build && npm run stage:tauri`」
  （r15-rebase-main 已改查主窗入口 `dist/tauri/index.html`，提示文字没跟着去 npm），待改。

### 6.4 其它

1. **G22 的预期**：`HandRow` 是 `move || row.get().map(...)`。按 tachys `reactive_graph/mod.rs:60-74`，闭包自己的依赖变了会走 `value.rebuild(&mut state)` 原位改；只有父级换闭包时才「新建 + 卸旧」（`:77-83`，fix-b §5 引的就是这一段）。所以 P-G22 预期能过；如果不过，就是 `CardRow` 内部有结构性分支在费用变化时换了子树，属 P2。
2. **规约 G15 的路径**：`stage::tests::low_sample_head_rows` 实际在 `crates/hm-ui/src/overlay/arena/stage.rs:624`（`overlay::arena::stage::tests`）。
3. **`hmUiBootRules` 的 JS 执行验证退场**（风险 12）：Rust 侧 `boot.rs:421` 仍读共享向量；boot.js 规则段改了而 JS 没跑，只能靠文本锁或 D2 启动场景。建议 r15-css-locks 顺手加 boot.js 规则段的文本锁。
4. **`tauriBridge` 276–403 的 9 条是参数化用例**，TS 里按「事件 / Channel × 主窗 / 悬浮层」各跑一遍（36 次运行）。Rust 侧合帧器只有一套（hm-ui `state.rs`），事件路径只在没有 Channel 的替身环境里走，归 D2。
5. **新增用例与 w4-size 的并行改动**：w4-size 在改悬浮层投影类型。`turn.rs` 的新用例只用 `GameVM { in_game, turn_started_at, match_started_at, .. }`，w4-size 在 `turn.rs` 里把 `GameVM` 换成 `OvlGame` 的别名，这三个字段都在；`phase.rs` 的新用例不碰设置类型，只读源码文本。合并时若红在这两处，按 w4-size 的类型名改用例即可。

## 7. 删悬浮层 TS 时的核对步骤

1. §2 的 53 条：L / V / D / R 都已销项。C 23 条与 §2.7 的 19 条确认 r15-css-locks 已合入（文本层有 xtask 用例，层叠类在 D2 清单里）；X 2 条确认 r15-contract-rs 的 Race 夹具已合入。
2. §3 的 4 条必需探针在 r15-d2-ovl 的判据表里都是「过」，TS 与 WASM 两个构建都跑过。
3. §4 里所有「待迁」的行都有了落点。可以在本文件里把状态改成「已有」，并写上新用例名。
4. §6.2 四项已做。
5. 「随删」的行再扫一眼说明，确认删掉的确实只是 TS / npm 的东西。
6. 删完跑 `cargo xtask test-floor`。下限按删前实测 × 0.95 回写，防零匹配假绿。

## 8. CSS / 文案锁（r15-css-locks）

用户 2026-10-08 拍板 U4 = A：读 CSS / HTML / locales 文本做断言的 TS 用例迁成 cargo 原生用例，只用 xtask 已有的 regex，不加依赖。
TS 原用例保留到 r15-del-ovl-ts 统一删除，两边并存期间同口径。

**落点**

- `cargo test -p xtask`：`xtask/src/locks/{overlay_ui,overlay_units,layout_locks,tokens,dom_i18n,shell_fixes,copy}.rs`（下表写作 `xtask locks::<模块>::<用例>`）。
- `cargo test -p hm-contract`：`crates/hm-contract/tests/css_locks.rs`，共 9 条。这几条要用皮肤令牌派生（`skin_to_css_vars` / `derive_simple`）算对比度，放在 hm-contract 自己的集成测试里，xtask 就不必新增依赖。hm-contract 不依赖 regex，这几条的正则都是字面量或固定形状，改用子串比对或手写扫描。
- `cargo test -p hm-app`：`crates/hm-app/tests/settings_copy_locks.rs`，共 4 条。这几条要读宿主设置行表 `settings_ui_schema()`；TS 原来读的是 ts_contract 生成的对拍向量，随批 5 删除。

**口径**

- 断言与 TS 逐条等价：同样的文件、选择器 / 文案键、判据，零匹配守卫照搬。
- 文件按运行期仓库根定位。
- JS 的先行 / 后行断言（`(?![\w-])`、`(?<!-)`），regex crate 不支持，改写成「消耗一个字符或行尾」的等价式。
- TS 用例读的 TS 宿主页（`src/renderer/overlay.html`）和 TS 渲染层源码（`src/renderer/src/**`、`src/shared/**`）随批 5 删除。这类前提改锚 hm-ui 的对应源码（DOM / 类名与 TS 1:1），表里记为「改锚」。

**处置图例**

- 等价：断言原样平移。
- 改锚：同上，但 TS 宿主页 / TS 源码那部分改读 hm-ui（或宿主真源）。
- 部分：只迁文本 / 算术那一半，依赖层叠的一半交 D2。
- D2：依赖 happy-dom 层叠求值（`fixtures/cssCascade` 的 `usedValue` / `winning` / `inheritedValue`），或依赖 TS 宿主页的静态 DOM，不迁，由 D2 截图 / 探针承接。
- 不迁：机制随 TS 退场，或 hm-ui 已有同口径门禁。

### overlayUiLocks（10）

| TS 用例                                                                                                          | Rust 用例                                                                          | 处置                                                                                                                                                        |
| ---------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D2-06：战棋英雄名走 --hm-text，浅色皮肤下压在 .98 shade 上仍读得出                                               | `hm-contract tests/css_locks.rs::d2_06_bg_hero_name_reads_on_098_shade`            | 等价                                                                                                                                                        |
| 浅色底片名单与 .bg-hero-row 互不冲突：名字不再是白字，名单里也不该有它                                           | `xtask locks::overlay_ui::light_backing_list_excludes_bg_hero_row`                 | 等价                                                                                                                                                        |
| D2-04：HUD 胶囊组可收缩、单行高度内折行整枚隐藏；标题有下限 / 整词不缩                                           | `xtask locks::overlay_ui::d2_04_hud_pills_shrink_and_wrap_within_one_row`          | 等价                                                                                                                                                        |
| D2-08：战棋「可用部落 / 饰品 / 差一张三连」行可以换到第二行，不被 .bg-chip 的定高裁掉                            | `xtask locks::overlay_ui::d2_08_bg_env_rows_wrap_past_bg_chip_height`              | 改锚：加载顺序看 hm-ui `boot.rs` `Page::stylesheets`；`.bg-chip` 产出点看 `crates/hm-ui/src/overlay/bg/`                                                    |
| IR-F-10：战棋环境区单列排布；金币 / MMR 纯文本行可折行，不被 .bg-chip 的 nowrap 硬裁                             | `xtask locks::overlay_ui::ir_f_10_bg_env_single_column_text_rows_wrap`             | 改锚：产出点看 `crates/hm-ui/src/overlay/bg/`                                                                                                               |
| UI-07：悬浮层面板不再用 backdrop-filter；低不透明度时的文字光晕走 --hm-text-halo（深浅两套）                     | `xtask locks::overlay_ui::ui_07_no_backdrop_filter_and_text_halo_tokens`           | 等价                                                                                                                                                        |
| UX-3 + IR2-G-04：卡组 / 对手 / 战棋面板标题行都有锁定角标（i-lock + 说明 tip），只在锁定态显示，且是可点的解锁键 | `xtask locks::overlay_ui::ux_3_ir2_g_04_title_rows_carry_clickable_lock_badge`     | 改锚：`overlay.html` 的标题行改看 hm-ui `overlay/{deck,opp}/header.rs`、`overlay/bg/mod.rs`，范围从 `id="<标题>"` 到开锁角标                                |
| UI-18：强制配色（Windows 高对比度）下靠内阴影 / 彩底表达的状态改用 outline / border + 系统色                     | `xtask locks::overlay_ui::ui_18_forced_colors_use_outline_and_system_colors`       | 等价                                                                                                                                                        |
| D2-23：悬浮层文字弹层只给宿主定宽，内层随宿主（不再比内容区宽出一个 padding）                                    | `xtask locks::overlay_ui::d2_23_text_pop_width_on_host_only`                       | 等价                                                                                                                                                        |
| D1-13：低样本不降透明 / 不整块变灰，CSS 里不再有写死中文的 content                                               | `xtask locks::overlay_ui::d1_13_low_sample_not_faded_and_no_hardcoded_cjk_content` | 改锚：`arena.ts` / `mulligan.ts` 改看 hm-ui `overlay/arena/stage.rs`、`overlay/stage/mulligan.rs`；`shape('sample', 'pre')` 对应 `class="shape sample pre"` |

### overlayPanelToneSkin（5，模板循环展开）

| TS 用例                                                                                                   | Rust 用例                                                                     | 处置       |
| --------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- | ---------- |
| IR2-F-01：石板 + 浅色基底——奥秘触发标签、手牌标记图标、工具弹层选中档等在深面板上读得出（全屏层与独立窗） | —                                                                             | D2（层叠） |
| IR2-F-01：石板 + 跟随系统（系统浅色）——同上                                                               | —                                                                             | D2（层叠） |
| IR2-F-01：镜像与常规组合不回退——象牙 + 深色 / 跟随系统深色、石板深色、象牙浅色同一套门槛                  | —                                                                             | D2（层叠） |
| IR2-F-01：悬浮层宿主两块面板令牌与 A / B 段逐字相同，且判据只认 data-tile-tone                            | `hm-contract tests/css_locks.rs::ir2_f_01_overlay_panel_blocks_equal_a_b`     | 等价       |
| IR2-F-01：反证——只按 data-base 取值时，石板 + 浅色下深色标记与浅色浮起面确实读不出                        | `hm-contract tests/css_locks.rs::ir2_f_01_counter_proof_base_only_unreadable` | 等价       |

### soloPanelSurfaceSkin（4，模板循环展开）

| TS 用例                                                                                           | Rust 用例                                                                      | 处置                                                                                                                                                                                |
| ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| IR-H2-02-r1：独立面板窗的面色继承皮肤注入值——样式表不得在 body.solo-panel 上重设 --hm-surface-rgb | `hm-contract tests/css_locks.rs::ir_h2_02_r1_solo_body_keeps_injected_surface` | 改锚：样式表顺序看 hm-ui `boot.rs`。happy-dom 的 `body.matches()` 换成只认简单选择器的匹配器，认不出的写法照 TS 判「命不中」；匹配器另有自测 `selector_subset_matches_like_the_dom` |
| IR-H2-02-r2：象牙 + 深色基底——全屏层与独立窗的卡图行卡名 ≥4.5:1                                   | —                                                                              | D2（层叠）                                                                                                                                                                          |
| IR-H2-02-r2：象牙 + 跟随系统（系统深色）——同上                                                    | —                                                                              | D2（层叠）                                                                                                                                                                          |
| IR-H2-02-r2：不回退——石板 + 浅色基底卡名照旧 ≥4.5:1                                               | —                                                                              | D2（层叠）                                                                                                                                                                          |

### overlayDimRowsContrast（5）

| TS 用例                                                                           | Rust 用例                                                          | 处置                                                                                        |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------- |
| IR2-F-08：卡组 / 对手面板已用尽行——卡名、宝石数字、剩余张数 ≥3:1 且明显暗于正常行 | —                                                                  | D2（层叠）                                                                                  |
| IR2-F-08：贴屏奥秘浮窗已排除行——卡名、触发标签、宝石数字 ≥3:1 且明显暗于未排除行  | —                                                                  | D2（层叠）                                                                                  |
| IR2-F-09：战棋英雄行尾「场均」/ 升本回合 ≥3:1 且淡于酒馆等级，血量 ≥4.5           | —                                                                  | D2（层叠）                                                                                  |
| IR2-F-08 / F-09：反证——修前的整行 .5 / .32 与无底场均在同一套合成口径下确实 <3:1  | `xtask locks::overlay_units::ir2_f_08_f_09_counter_proof_premises` | 部分：迁两条字面前提（名牌区 shade .96、英雄行遮罩右端不透明度）；反证算术要层叠取色，交 D2 |
| IR2-F-08 / F-09：核算用的宿主节点与祖先链和 overlay.html 一致                     | —                                                                  | D2（TS 宿主页 DOM 结构，批 5 后为 hm-ui DOM）                                               |

### overlayPlacement（C 类 4：G32–G35）

| TS 用例                                                                       | Rust 用例                                                                  | 处置                                                                         |
| ----------------------------------------------------------------------------- | -------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| D-8：锁定态三枚拖柄淡出且不接指针、拉伸把手收起；Alt 临时交互给面板描边       | `xtask locks::overlay_units::d_8_locked_drag_handles_fade_and_grip_hides`  | 改锚：`OVERLAY_DRAG_HANDLE_SELS` 改读 hm-ui `overlay/geometry.rs` 的同名常量 |
| UI-06：面板高度上限按缩放前坐标写；奥秘候选（vh）只吃用户倍率，不再乘自动基准 | `xtask locks::overlay_units::ui_06_panel_max_height_and_secret_font_scale` | 等价                                                                         |
| IR-F-02：独立面板窗整窗兜底可拖——面板被藏时也不是拖不动的空白窗               | `xtask locks::overlay_units::ir_f_02_solo_window_drag_region_fallback`     | 等价                                                                         |
| IR-F-03：独立面板窗的设置提示与实际行为一致（按模式分窗、全屏层保留贴屏部件） | `xtask locks::overlay_units::ir_f_03_extra_windows_hint_matches_behavior`  | 等价                                                                         |

### overlayR5Units（C 类 4：G36–G39）

| TS 用例                                                                                  | Rust 用例                                                                          | 处置                                                                          |
| ---------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| IR-F-12：告警行正文不再按 12 个 UTF-16 单元硬截，截断交给 CSS 按宽度省略                 | `xtask locks::overlay_units::ir_f_12_alert_line_ellipsis_by_css`                   | 部分：只迁 CSS 一半；`renderAlertLine` 不截字的那一半是 TS 渲染逻辑，不属本族 |
| IR-F-19：教练行 / 设置提示按实际把手写「右下角」，锁定提示写全三条解锁路径（含锁定热键） | `xtask locks::overlay_units::ir_f_19_grip_is_bottom_right_and_unlock_paths_listed` | 等价                                                                          |
| IR-F-14：竞技场「推荐」胶囊只在一处定义，高度随 vh 字号走                                | `xtask locks::overlay_units::ir_f_14_arena_badge_single_rule_sized_by_vh`          | 等价                                                                          |
| IR-F-10 收口：环境区单列之后卡名 chip 上限为整行宽                                       | `xtask locks::overlay_units::ir_f_10_trinket_chip_max_width_full_row`              | 等价                                                                          |

### overlayR7Units（C 类 12，外加 2 条的 CSS 一半）

| TS 用例                                                                                            | Rust 用例                                                                         | 处置                                                                                                                                         |
| -------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| IR2-F-15：「上次战斗」标题行不再 space-between                                                     | —                                                                                 | D2（层叠）                                                                                                                                   |
| IR2-F-16：独立竞技场窗胜率格至少 34px、不换行                                                      | —                                                                                 | D2（层叠）                                                                                                                                   |
| IR2-F-10 / F-23：解锁态工具条 / 拉伸把手常显、回合计时图标用正文色；解锁态有开锁角标、锁定态有锁标 | `xtask locks::overlay_units::ir2_f_10_f_23_title_rows_have_unlock_badge_with_tip` | 部分：迁「三块标题行都有带 `overlay.unlockedTip` 说明的开锁角标、文案两语种都在」，并改锚 hm-ui 标题行组件；常显 / 色值 / 两态 display 交 D2 |
| NEW-overlay（HUD 图标对比度）：低透明度光晕下无专属信号色的图标补描边                              | —                                                                                 | D2（层叠）                                                                                                                                   |
| IR2-F-10 / F-23：静止态图标（二级字）与开锁角标（warn 字）压面板面 ≥3:1，深浅两套皮肤              | `hm-contract tests/css_locks.rs::ir2_f_10_f_23_idle_icons_reach_3_to_1`           | 等价                                                                                                                                         |
| R9-X1：默认态对手 HUD 手牌 / 牌库 / 奥秘胶囊恒有 --hm-chip-bg 底色…                                | —                                                                                 | D2（层叠）                                                                                                                                   |
| R9-X1：HUD 胶囊里继承正文色的单色图标压胶囊底 ≥3:1（WCAG 1.4.11）…                                 | `hm-contract tests/css_locks.rs::r9_x1_hud_icons_on_chip_bg_reach_3_to_1`         | 等价                                                                                                                                         |
| IR2-F-11：次级小字补 9px 兜底公式并提到二级字；舞台格头行二级字；思考计时是普通胶囊                | —                                                                                 | D2（层叠）                                                                                                                                   |
| IR2-F-12：悬浮层未知牌的「?」宝石用正文色                                                          | `hm-contract tests/css_locks.rs::ir2_f_12_unknown_gem_mark_reaches_4_5`           | 部分：迁算术一半（正文色压 `--hm-gem-unknown` 两端 ≥4.5）；`#gem-unknown` 的层叠胜出色交 D2                                                  |
| IR2-F-20：底栏单行不折；奥秘行卡名留 6 字、触发标签先收；战棋英雄名留 7.5em、场均先省略            | —                                                                                 | D2（层叠）                                                                                                                                   |
| IR2-F-21：战棋今日一行英文数量不再贴在「Top 4」后                                                  | `xtask locks::overlay_units::ir2_f_21_bg_today_counts_prefixed_with_times`        | 等价                                                                                                                                         |
| IR2-F-17 / F-13 文案：入组样本少与收起两种语言都在                                                 | `xtask locks::overlay_units::ir2_f_17_f_13_low_deck_sample_and_collapse_copy`     | 等价                                                                                                                                         |
| IR2-F-24（CSS 一半：副标题行右内距 ≥ 工具条宽）                                                    | —                                                                                 | D2（层叠）。工具条枚数归 tools `tool_buttons_match_overlay_html`                                                                             |
| IR2-F-22（CSS 一半：三枚拖柄静止态不半透明）                                                       | —                                                                                 | D2（层叠）。角标文案归 stage `handle_label_follows_window_tracking`                                                                          |

### layoutLocks（23，prep/r15-del-main-ts 之后）

全部落在 `xtask locks::layout_locks::*`。

| TS 用例                                                                                    | Rust 用例                                             | 处置                                                     |
| ------------------------------------------------------------------------------------------ | ----------------------------------------------------- | -------------------------------------------------------- |
| 卡组库的行展开（分析 / 编辑）时由内容撑高 —— 写死 height 会溢出 200+px                     | `decklib_item_grows_with_content_when_expanded`       | 等价（前提锁同 prep，读 hm-ui `pages/decklib/row.rs`）   |
| 浅色皮肤：卡图行上的白字都要有底片，一个类名都不能漏                                       | `light_skin_tile_rows_all_have_name_backing`          | 等价                                                     |
| 设置行的高度由内容决定 —— 别被悬浮层那条定高的 .row 钉住                                   | `setting_row_height_follows_content`                  | 等价                                                     |
| 粘顶三件套只有 .is-sticky 一个出处 —— 复制一份就等于绕开了取消规则                         | `sticky_triplet_only_on_is_sticky`                    | 等价                                                     |
| 窄屏取消粘顶的规则确实存在（其余页 ≤1099），卡组库 / 战绩之类的页面不受 D2-30 断点下调影响 | `narrow_unsticky_rule_exists_and_excludes_780_pages`  | 等价                                                     |
| D2-30 #1+#8：卡组 / 竞技场 / 设置三页的两列断点降到 780…                                   | `d2_30_two_column_breakpoint_is_780`                  | 等价                                                     |
| D2-30（780 口径）/ IR2-E-02：窄栏里的定宽件放开…                                           | `d2_30_ir2_e_02_narrow_column_fixed_widths_relaxed`   | 等价（`(?<!-)` 改写）                                    |
| 卡图按行高等比贴右 + .shade 咬住 art 左缘（Firestone 认牌口径）                            | `tile_art_auto_100_right_and_shade_follows_art_width` | 等价                                                     |
| 状态页结论条：放不下时按钮行先折到第二行…（IR2-E-01 / IR-H-02）                            | `ir2_e_01_ir_h_02_status_hero_wraps_by_real_width`    | 等价                                                     |
| IR-H-03：toast 正文允许任意位置折行…                                                       | `ir_h_03_toast_text_breaks_anywhere`                  | 等价                                                     |
| IR-H-03-r1：设置页「清除全部战绩」的行内结果消息同样允许任意位置折行…                      | `ir_h_03_r1_clear_matches_msg_breaks_anywhere`        | 等价                                                     |
| IR-H-01：main.css 的 `* {margin:0}` 会压掉 UA 的 `dialog:modal{margin:auto}`…              | `ir_h_01_hm_modal_declares_margin_auto`               | 等价                                                     |
| IR-E2-02：.bar-text 挂 .shape 后是 flex 容器…                                              | `ir_e2_02_bar_text_justifies_end`                     | 等价                                                     |
| IR-E2-02 / IR-E2-02-r1：条形三列提到 .bar-stats 容器…                                      | `ir_e2_02_r1_bar_stats_grid_and_subgrid_rows`         | 等价                                                     |
| IR-E2-02：中文数值徽章改半角括号                                                           | `ir_e2_02_zh_bar_line_uses_ascii_parens`              | 等价                                                     |
| IR-E2-11：.fb-field select 改 auto 宽度 + 上下限                                           | `ir_e2_11_filter_select_auto_width_with_bounds`       | 等价                                                     |
| IR-H2-03：.skin-prev-wrap 必须是块级…                                                      | `ir_h2_03_skin_prev_wrap_is_block`                    | 等价（前提锁同 prep，读 hm-ui `pages/settings/skin.rs`） |
| IR-H2-05：.deck-meta-rest 必须有自己的 flex + gap…                                         | `ir_h2_05_deck_meta_rest_is_flex_with_gap`            | 等价                                                     |
| IR-H2-13：.setting-row .ctl input 必须清掉全局 10px 下外边距…                              | `ir_h2_13_setting_row_input_clears_margin`            | 等价                                                     |
| IR-H2-12：.seg-help 改右对齐竖排…                                                          | `ir_h2_12_seg_help_right_aligned_column`              | 等价                                                     |
| UI-18-r1：主窗专有组件补 forced-colors 兜底                                                | `ui_18_r1_main_window_forced_colors_fallbacks`        | 等价                                                     |
| UI-18-r2：forced-colors 下开关用系统色自绘…                                                | `ui_18_r2_forced_colors_switch_range_and_skin_card`   | 等价                                                     |
| IR-E-07：D2-18 的两列网格只在左栏导航真的可见时生效…                                       | `ir_e_07_two_column_grid_only_when_nav_visible`       | 等价                                                     |

### tokens（23，prep 之后）

全部落在 `xtask locks::tokens::*`。

| TS 用例                                                                                     | Rust 用例                                                | 处置                                                                                                               |
| ------------------------------------------------------------------------------------------- | -------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| tokens.css：令牌段齐全（组件层已拆出），--hm-* 原语与旧名派生都在                           | `token_sections_and_primitives_present`                  | 等价                                                                                                               |
| tokens.css：8px 档是 --hm-radius-md（旧名 --radius-sm 已退役），.btn 用 --hm-radius-sm（6） | `radius_md_is_8px_and_btn_uses_radius_sm`                | 等价                                                                                                               |
| tokens.css：--hm-glass 的下限是字面 .4，不许变量化                                          | `glass_floor_is_literal_04`                              | 等价                                                                                                               |
| tokens.css：行底随 --panel-alpha 联动                                                       | `row_bg_follows_panel_alpha`                             | 等价                                                                                                               |
| 两份 CSS 都不再含 §9.1 点名的旧字面                                                         | `dead_literals_gone_from_main_and_overlay_css`           | 等价                                                                                                               |
| 悬浮层两份 CSS：字号一律 em + 兜底公式，不再有裸 px 字号                                    | `overlay_css_has_no_bare_px_font_size`                   | 等价                                                                                                               |
| overlay.css：兜底公式确实用上了（0.7 缩放下不得低于 9px）                                   | `overlay_css_uses_9px_floor_formula`                     | 等价                                                                                                               |
| 两个宿主页各自按 tokens → 组件层 → 自有样式的顺序加载，且不串宿主                           | `hosts_load_tokens_then_components_then_own`             | 改锚：悬浮层一侧看 hm-ui `boot.rs`（`Page::stylesheets`，以及给悬浮层页写 `data-host="overlay"`）；主窗一侧同 prep |
| 主窗与悬浮层的 :root 只做旧名派生，不再自带字面值                                           | `root_blocks_only_derive_names`                          | 等价                                                                                                               |
| 被删的 38 个变量名不再出现在任何 CSS / HTML / TS 里（注释除外）                             | `deleted_vars_never_reappear`                            | 改锚：渲染层扫描面从 TS 源码 + `overlay.html` 换成 hm-ui 源码、两份 trunk 页、`boot.js`                            |
| 窗口底色与 --hm-base 同值                                                                   | `window_background_matches_hm_base`                      | 等价                                                                                                               |
| UI-08：primary 实底三档与 err 文字在两种基底上都达 AA 4.5:1                                 | `ui_08_accent_fills_and_err_text_reach_aa`               | 等价                                                                                                               |
| UI-09：四个薄叠加层令牌深色给白 alpha、浅色给黑 alpha                                       | `ui_09_thin_overlays_white_on_dark_black_on_light`       | 等价                                                                                                               |
| IR2-E-10：四种稀有度宝石渐变的两端色标对白色费用数字都 ≥4.5:1                               | `ir2_e_10_gem_gradient_stops_hold_white_digits`          | 等价                                                                                                               |
| IR2-E-04：依赖未开启的设置行不再整行 opacity…                                               | `ir2_e_04_dep_off_rows_dim_text_not_opacity`             | 等价                                                                                                               |
| IR-E2-05-r1：引导圆点白字 ≥4.5，下拉箭头 / 开关 / 滑杆 thumb ≥3                             | `ir_e2_05_r1_non_text_ui_contrast`                       | 等价                                                                                                               |
| D1-08：两主题的文字 / 状态徽章在卡片、侧栏、输入框、页头上都达 AA 4.5:1                     | `d1_08_text_and_badges_reach_aa_on_all_surfaces`         | 等价                                                                                                               |
| IR-E2-05：胜率 / 胜负「原色作字」都必须走 -text…                                            | `ir_e2_05_win_rate_text_tokens_reach_aa_on_row_surfaces` | 等价                                                                                                               |
| D1-15：五份 CSS 的每个类选择器都有 DOM 来源                                                 | `d1_15_every_class_selector_has_a_dom_source`            | 改锚，见下方说明                                                                                                   |
| D1-15：同一选择器不在组件层与页面层各写一份同名属性                                         | `d1_15_no_selector_property_split_between_layers`        | 等价                                                                                                               |
| D1-15：C 段退役的 13 个旧名在渲染层零残留                                                   | `d1_15_retired_legacy_names_never_return`                | 改锚：扫描面换成 hm-ui，同上                                                                                       |
| D1-21：战绩行的键盘焦点环画在格子里（inset）                                                | `d1_21_match_row_focus_ring_inset`                       | 等价                                                                                                               |
| D2-05：舞台容器把文字 / 语义色重映射到 --hm-stage-*…                                        | `d2_05_stage_remaps_to_stage_tokens`                     | 等价                                                                                                               |

`d1_15_every_class_selector_has_a_dom_source` 的改锚：

- class 来源去掉 TS 源码与 `overlay.html`，保留 hm-ui 和 hm-app `class="…"` 两类。hm-ui 一侧包括：字符串字面量、`format!` 占位符切出的前后缀、`class:` 开关、两份 trunk 页、`boot.js`；
- 另加宿主设置行表 `hm-app/src/settings/ui_schema.rs` 的字符串：依赖规则 id `dep-*` 就是行类名；
- `gained`、`stolen`、`pop-tip` 三个类只有 TS 碰巧产出，登记进交接表 `PENDING_DEAD`。修掉后必须从表里移除，否则「已解决」断言会红。

### domI18n（13，prep 之后）

| TS 用例                                                                             | Rust 用例                                                                      | 处置                                                                                                                     |
| ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------ |
| [data-i18n] 节点内不得有子元素（applyI18n 写 textContent 会抹掉它们）               | —                                                                              | 不迁：hm-ui 不按 `data-i18n` 回写 textContent，这个机制随 TS 退场                                                        |
| zh-CN 与 en-US 键集合完全一致，且总数不低于合并后回填的下限                         | `xtask locks::dom_i18n::locale_key_sets_equal_and_above_floor`                 | 等价（下限 1841 与 TS `EXPECTED_I18N_KEYS` 同值，S2 前两处一起回填）                                                     |
| 战棋种族白名单每一族都有 race.* 文案键                                              | `xtask locks::dom_i18n::every_bg_tribe_has_race_copy`                          | 改锚：白名单改读宿主真源 `crates/hm-core/src/bg/tribes.rs` 的 `BG_TRIBE_RACES`                                           |
| 破坏性动作只确认一遍：清除战绩没有原生对话框的文案键                                | `xtask locks::dom_i18n::clear_matches_confirms_once`                           | 等价                                                                                                                     |
| IR-E-20：英文界面「普通模式」不再借用与「悬浮层展示档位 / 标准赛制」相同的 Standard | `xtask locks::dom_i18n::ir_e_20_normal_mode_not_named_standard`                | 等价                                                                                                                     |
| UI 升级新增的文案分组都在（每组抽查，防整组漏收）                                   | `xtask locks::dom_i18n::ui_upgrade_copy_groups_present`                        | 等价                                                                                                                     |
| data-i18n* 引用的键在两份 locale 里都存在（含 -aria / -tip）                        | —                                                                              | 不迁：hm-ui `src/source_gate_tests.rs` 的 i18n 键存在性门禁已同口径覆盖 `view!` 里的 `data-i18n*`                        |
| 页头与侧栏同名（§10 末段：nav 与 *.title 值统一）                                   | `xtask locks::dom_i18n::page_titles_match_nav_labels`                          | 等价                                                                                                                     |
| icons.svg：symbol id 唯一，且覆盖规范 §2.4 的 68 枚清单                             | `xtask locks::dom_i18n::icons_svg_symbols_unique_and_cover_spec_list`          | 等价                                                                                                                     |
| 宿主 HTML 引用的每个 #i-* 都能解析到 symbol；sprite 与 icons.svg 同步               | `xtask locks::dom_i18n::host_use_refs_resolve_and_sprite_comes_from_icons_svg` | 改锚：引用改扫 hm-ui `view!` 与两份 trunk 页；sprite 同步一半改为「页面不内联副本，`boot.rs` 运行期读 `icons.svg` 注入」 |
| 渲染层 TS 里写死的 #i-* 也都存在（<use href> 与 setAttribute 两种写法）             | `xtask locks::dom_i18n::renderer_icon_literals_exist`                          | 改锚：扫 hm-ui 源码（Rust 词法去注释）                                                                                   |
| 第 2 档新增的悬浮层宿主节点都在                                                     | `xtask locks::dom_i18n::tier_2_overlay_host_nodes_present`                     | 改锚：查 hm-ui 悬浮层组件源码                                                                                            |
| EN-17：宿主 HTML 的 CSP 不再放行 file:                                              | `xtask locks::dom_i18n::en_17_host_csp_has_no_file_scheme`                     | 改锚：查 hm-ui 两份 trunk 页的 CSP meta                                                                                  |

### lightTileRowStates（3）

| TS 用例                                                                                   | Rust 用例                                                                         | 处置                                                                                                                                                               |
| ----------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| IR-H2-02：浅色皮肤下卡图行三种行态的卡名、未知宝石「?」对比度 ≥4.5（全部预设 × 两个宿主） | `hm-contract tests/css_locks.rs::ir_h2_02_light_tile_row_states_reach_4_5`        | 改锚：TS 用例自带「按写明的选择器档位取值」的文本层叠，不是 happy-dom，整条可迁；悬浮层样式表顺序改看 hm-ui `boot.rs`，主窗读 `crates/hm-ui/index.html`（同 prep） |
| IR-H2-02：反证——行态色压回 55% 黑底片时「象牙」下确实读不出                               | `hm-contract tests/css_locks.rs::ir_h2_02_counter_proof_black_backing_unreadable` | 等价                                                                                                                                                               |
| IR-H2-02：上面核算的选择器咬得住 shared/cardRow 造出的真实行结构                          | —                                                                                 | D2（DOM 结构）                                                                                                                                                     |

### cssCascadeFixture（2）

NEW-overlay-03 两条，锁的是 happy-dom 层叠夹具自身的缓存语义，夹具随 TS 删除。不迁，算入 D2。

### 共享层 / 工具类里的文案锁（r15-test-ledger 台账记为「待迁·css」）

`renderShellFixes`（prep 之后的行号；全部在 `xtask locks::shell_fixes::*`）：

| TS 用例                                                                  | Rust 用例                                        | 处置                                                                                                                                                                |
| ------------------------------------------------------------------------ | ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1-2：body.solo-panel 同时给出可拖标题栏与无边框窗内的圆角/边框/投影清零 | `p1_2_solo_panel_frame_reset_and_drag_header`    | 等价                                                                                                                                                                |
| P2-21：交手阵容显隐交给 CSS :hover，重建 #bg-main 不再把展开态弄丢       | `p2_21_last_board_shown_by_css_hover`            | 改锚：`overlayBg/main.ts` 改看 hm-ui `overlay/bg/heroes.rs`。阵容浮层恒挂 `.bg-last-board`，不切 `hidden`；宽限用组上的 `linger` 类                                 |
| P2-25：组卡器搜索框吃到深色输入框样式，且不改动战绩筛选区的行内尺寸      | `p2_25_search_input_dark_and_filters_unchanged`  | 等价                                                                                                                                                                |
| X-07：组卡器标准过滤过期提示的文案                                       | `x_07_standard_sets_stale_copy`                  | 等价                                                                                                                                                                |
| N02：卡组统计失败的两条文案齐备                                          | `n02_record_failed_copy`                         | 等价                                                                                                                                                                |
| P2-26：组卡器结果行（<button>）拿到深色皮肤                              | `p2_26_builder_result_rows_skinned`              | 等价                                                                                                                                                                |
| IR-E2-08：color-scheme:dark 只留 main.css 一份…                          | `ir_e2_08_color_scheme_only_in_main_css`         | 部分：只迁 CSS 一半，`skin.ts` 一半随 TS 删                                                                                                                         |
| IR-H2-01：组卡器搜索结果行没有卡图贴底，卡名不得沿用「压卡图白字」色阶   | `ir_h2_01_builder_result_names_use_plain_text`   | 等价                                                                                                                                                                |
| P2-27：名次分布柱按像素算高                                              | `p2_27_place_wall_fits_full_bar`                 | 部分：只迁 CSS 一半，柱高算法在 hm-ui `bg_stats.rs`                                                                                                                 |
| P2-28：.panel-title 补 min-width:0，ellipsis 真正生效                    | `p2_28_panel_title_can_shrink`                   | 等价                                                                                                                                                                |
| P2-29 的后继：面板行走 .row 五通道，屏上标记层走 .ohm-chip 胶囊          | `p2_29_rows_and_hand_marker_chips_stay_separate` | 等价                                                                                                                                                                |
| P2-30：舞台有拖动手柄、被穿透白名单放行，CSS 不再写 max-width:100vw      | `p2_30_arena_stage_handle_and_whitelist`         | 部分：CSS 一半照搬；拖柄节点、拖拽落盘键、穿透白名单改看 hm-ui `arena/stage.rs`、`drag.rs`、`geometry.rs`。TS 接线（`bindDrag` / `arenaDraftStageRect` 调用点）随删 |
| 留牌舞台：叠在展示牌上方、可拖、进入回合后由 duringMulligan 收起         | `mulligan_stage_above_cards_and_draggable`       | 部分：处理同上（改看 `stage/mulligan.rs`）；收起时机在宿主                                                                                                          |
| P3：deck.source==='none' 不再显示成「自动检测」                          | `p3_deck_source_none_is_not_auto`                | 改锚：契约一半从 TS 生成物 `cards.ts` 改读 `hm-contract/src/types.rs` 的 `DeckSource` 三态                                                                          |
| P2-30：舞台恒为 1.4H × H                                                 | —                                                | 无文本层断言（纯几何，已有 `geometry.rs` 原生用例）                                                                                                                 |

其余文件：

| TS 用例                                                                                      | Rust 用例                                                                         | 处置                                                                                                |
| -------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| uiMode「战场部件不吃鼠标 —— 否则会吞掉屏幕中央的游戏点击」                                   | `xtask locks::shell_fixes::board_widgets_ignore_pointer`                          | 等价（`slice(at, at + 2800)` 按 UTF-16 码元截）                                                     |
| rendererI18nResidue「副标题 chip：图标走 <svg><use>…；locale 里也不留字符图标」              | `xtask locks::copy::locales_carry_no_glyph_icons`                                 | 部分：迁文案一半，DOM 一半由 hm-ui `sub_chips_follow_deck_ts_order` 承接                            |
| rendererI18nResidue「D1-10：英文「{计数} 名词s」都有 .one 变体，调用点一律 fmtPlural」       | `xtask locks::copy::d1_10_counted_nouns_have_one_variant`                         | 改锚：文案一半照搬；调用点改扫 hm-ui：有 `.one` 的键不得走 `.fmt` / `.format` / `.format_or`        |
| r7UiBUnits「IR2-G-20：设置行说明 ≤60 字…」                                                   | `hm-app tests/settings_copy_locks.rs::ir2_g_20_setting_hints_at_most_60_chars`    | 改锚：行表从 TS 对拍向量改读宿主 `settings_ui_schema()`                                             |
| r7UiBUnits「IR2-G-20：确认框 / 状态行 / 设置说明不再列内部文件名」                           | `xtask locks::copy::ir2_g_20_copy_hides_internal_file_names`                      | 等价                                                                                                |
| r7UiBUnits「IR2-G-20：带「实验」角标的行，标签里不再重复「实验性」」                         | `hm-app tests/settings_copy_locks.rs::ir2_g_20_badged_labels_do_not_repeat_badge` | 改锚：同上，读宿主行表                                                                              |
| r7UiBUnits「IR2-E-34：两种复盘命名与图标可区分」                                             | `xtask locks::copy::ir2_e_34_replay_entries_are_named_apart`                      | 部分：迁文案一半                                                                                    |
| rendererR5Units「IR-H2-10：三个键补 .one…」                                                  | `xtask locks::copy::ir_h2_10_one_variants_present`                                | 部分：迁文案一半，调用点随删                                                                        |
| proxyPacHint「IR2-D-02 / IR2-G-20：代理行内提示 ≤60 字…」                                    | `xtask locks::copy::ir2_d_02_proxy_hint_short_and_current`                        | 等价                                                                                                |
| proxyPacHint「IR2-D-02：「更多说明」两语种都在…」                                            | `hm-app tests/settings_copy_locks.rs::ir2_d_02_proxy_hint_more_explains_order`    | 改锚：读宿主行表                                                                                    |
| proxyPacHint「IR2-D-02：契约注释与 README 写新口径…」                                        | `xtask locks::copy::ir2_d_02_contract_comment_and_readme_current`                 | 部分：TS 生成物 `settings.ts` 随删，只看真源 `types.rs` 与 README                                   |
| copyR7a「IR2-D-11：对手面板「重逢战绩」主语是我方…」                                         | `xtask locks::copy::ir2_d_11_rematch_subject_is_me`                               | 等价                                                                                                |
| copyR7a「IR2-D-12：「战棋时间窗」行的说明是时间窗自己的…」                                   | `hm-app tests/settings_copy_locks.rs::ir2_d_12_bg_time_slice_hint_is_its_own`     | 改锚：读宿主行表                                                                                    |
| copyR7a「IR2-G-10：清除确认说明可撤销且撤销会重启…」                                         | `xtask locks::copy::ir2_g_10_undo_clear_has_own_copy`                             | 等价                                                                                                |
| toolchainConfig「IR2-D-06 / D-07 / D-09：README 与设置提示的功能声明跟实现同口径…」          | `xtask locks::copy::ir2_d_06_d_07_d_09_readme_claims_match_impl`                  | 改锚：计数器数从 TS `counters.ts` 改读契约 `SPECIAL_COUNTER_IDS` 的长度                             |
| licenseNotices「E1-13 / E1-14（D-11）：NOTICE 写明暴雪版权…」                                | `xtask locks::copy::e1_13_e1_14_notice_states_rights_and_sources`                 | 等价                                                                                                |
| licenseNotices「F2-18 / C3-17：README 不再承诺战棋战斗模拟…」                                | `xtask locks::copy::f2_18_c3_17_readme_promises_no_combat_sim`                    | 等价                                                                                                |
| installerHardening「IR-D-24：勾「删除应用程序数据」时一并删凭据管理器里的 HearthMate 凭据…」 | `xtask locks::copy::ir_d_24_uninstall_deletes_credentials`                        | 等价                                                                                                |
| rendererReviewUi「战棋环境信息：每个环境项是 bg-chip，生命曲线独立于两行网格」               | —                                                                                 | 不迁：整条是 DOM 行为，没有文本层断言。hm-ui `env.rs` 的 `shop_chip_classes_follow_ts_order` 已覆盖 |

### 本族自测（非 TS 平移）

- `xtask locks::rust_lex_skips_comments_chars_and_reads_raw_strings`：Rust 源码轻量词法的自测，确认注释、字符字面量、原始字符串处理正确。
- `xtask locks::shell_fixes::utf16_window_counts_code_units`：按 UTF-16 码元截取的自测。
- `xtask locks::copy::fill_keeps_unknown_placeholders`：模板填充自测，并检查 `PLURAL_EXEMPT` 白名单无重复键。
- `hm-contract tests/css_locks.rs::selector_subset_matches_like_the_dom`：简单选择器匹配器的自测。

## 9. 删除记录（r15-del-ovl-ts-prep，删 TS 悬浮层）

> 补自预备分支提交 `d78c2da7`（摘取时冲突、保留了 r15b 版本，当时未落进来）；Rust 落点按 wp15/ledger `d207e510` 重核并补行号。
> 预备分支 `wp15/r15-del-ovl-ts-prep`（基线 int/r15 `b96b705c` + fix14/compile `efe6f2d3`）只删悬浮层这一半：主窗 TS 由
> r15-rebase-main（prep/r15-del-main-ts，落点见 `r15-del-main-ts.md` §4）删，两窗共用的 TS 与 npm 物件由 r15-de-npm 删（`69dee951` /
> `3b299438`）。本分支对应提交：TS 源码 `76218c78`、用例 `3240f9fa`、构建装配 `08913d5f`。
> 「最后一个含 TS 悬浮层的提交」= int/r15 `b96b705c`；Rust 注释里「对照 TS `overlay*.ts:行号`」一类出处按它查。
> 下表「收窄」后留下的那一半，随 `69dee951` 整文件删除，去向按 §4 各文件那一节。

### 9.1 整文件删除（57 个用例文件 + 1 个夹具）

| 文件                                                                                               | 条数         | 去向                                                                                                     |
| -------------------------------------------------------------------------------------------------- | ------------ | -------------------------------------------------------------------------------------------------------- |
| 悬浮层 55 个：`src/test/{overlay*,bg*,cardRowTipDom,soloPanelSurfaceSkin,r7UiBOverlayDom}.test.ts` | 233 条叶用例 | §2：L / V / D / R / C / X 53 条缺口逐条见 §2.1–§2.6，表内只落 D2 的 19 条见 §2.7，其余 180 条出处见 §2.8 |
| `overlayEngineTrial.test.ts`                                                                       | 8            | §4.2 同名一节（已按删除后的落点改写；宿主侧删开关 `030ce782` 已合入 `a25a98da`）                                         |
| `cssCascadeFixture.test.ts`                                                                        | 2            | §4.4 / §8：层叠夹具自检，D2                                                                              |
| `fixtures/overlayHost.ts`                                                                          | —            | 只给悬浮层入口用例起入口（`overlay.entry.ts`），随删                                                     |

### 9.2 收窄的 16 个文件：按用例名

删整条的写「删」，只删依赖已删 TS 悬浮层 / `overlay.html` / 悬浮层专用 shared 模块那一半的写「收窄」，改名的写新名。

| 文件                   | TS 用例                                                                          | 处置                                                    | 去向（文件:行）                                                                                                                                       |
| ---------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cardMarkersShared`    | T-11：渲染层机制标记文案查 MARKER_I18N，不再手拼 `marker.${m}`（源码锁）         | 删                                                      | 随删：锁的是 `overlayConstructed/opp.ts`（§4.3 cardMarkersShared 26）                                                                                 |
| `domI18n`              | 宿主页扫描面（`HOSTS`）                                                          | 收窄：只剩 `src/renderer/index.html`                    | hm-ui 两页的同类扫描在 xtask `locks::dom_i18n`（`xtask/src/locks/dom_i18n.rs`）                                                                        |
|                        | 战棋种族白名单每一族都有 race.* 文案键                                           | 删                                                      | `xtask/src/locks/dom_i18n.rs:51 every_bg_tribe_has_race_copy`                                                                                          |
|                        | 第 2 档新增的宿主节点都在…                                                       | 收窄：删悬浮层九个类那一半                              | `xtask/src/locks/dom_i18n.rs:351 tier_2_overlay_host_nodes_present`                                                                                    |
| `lightTileRowStates`   | IR-H2-02：浅色皮肤下卡图行三种行态…（全部预设 × 两个宿主）                       | 改锚：悬浮层样式表改读 hm-ui `boot.rs`                  | `crates/hm-contract/tests/css_locks.rs:1091 ir_h2_02_light_tile_row_states_reach_4_5`                                                                  |
| `r7UiBUnits`           | IR2-G-20：一次性提示按字数停留，悬浮层锁定说明走它                               | 收窄、改名「IR2-G-20：一次性提示按字数停留（≥ 字数 × 60 ms）」 | 锁定说明接线 → `crates/hm-ui/src/overlay/tools.rs:640 reading_ms_scales_with_characters`                                                       |
| `renderShellFixes`     | P2-21：交手阵容显隐交给 CSS :hover…                                              | 收窄：删 `overlayBg/main.ts` 一半                       | `xtask/src/locks/shell_fixes.rs:42 p2_21_last_board_shown_by_css_hover`（改锚 `overlay/bg/heroes.rs`）                                                  |
|                        | P2-22：协同标签不得手拼 arena.synergy.${s}…                                      | 收窄：只扫 `appArena.ts`                                | 悬浮层一半随删（§4.3 renderShellFixes 117）                                                                                                           |
|                        | P2-24：生成池搜索框只在可聚焦的独立面板窗渲染                                    | 收窄：删 `overlay.ts` 接线一半                          | `crates/hm-ui/src/overlay/zoom.rs:742 gen_pool_search_only_in_solo_panels`                                                                             |
|                        | 记牌器启用点击固定，裁高时不裁收藏式画廊                                         | 删                                                      | `crates/hm-ui/src/components/card_zoom.rs:2221 gallery_and_paging_match_ts` + D2（§4.3 renderShellFixes 145）                                          |
|                        | P2-30：舞台有拖动手柄、被穿透白名单放行…                                         | 收窄：删 overlay.html / overlay.ts / arena.ts 一半      | `xtask/src/locks/shell_fixes.rs:314 p2_30_arena_stage_handle_and_whitelist`（改锚 `arena/stage.rs`、`drag.rs`）                                         |
|                        | 留牌舞台：叠在展示牌上方、可拖、进入回合后由 duringMulligan 收起                 | 收窄：同上                                              | `xtask/src/locks/shell_fixes.rs:342 mulligan_stage_above_cards_and_draggable`；收起时机在 hm-core `overlay_stage`                                      |
| `rendererDom`          | UI-19：悬浮层图标构造与 shared/dom.svgIcon 是同一个函数，四窗口不再各抄一份      | 收窄、改名「UI-19：主窗图标构造与 shared/dom.svgIcon 是同一个函数…」 | 悬浮层那一份随删（§4.3 rendererDom 536）                                                                                                  |
|                        | UI-19：折叠箭头直出图标——标题文字里不再先拼 ▸ / ▾ 字符                           | 删                                                      | hm-ui `FoldHead` 自绘 `.chev`，D2（§4.3 rendererDom 554）                                                                                             |
| `rendererI18nResidue`  | 悬浮层：工具条按钮与三枚拖柄的 aria-label 全部来自 locale，切语言跟着变          | 删                                                      | `crates/hm-ui/src/overlay/tools.rs:598 tool_buttons_match_overlay_html`、`overlay/stage/hand_markers.rs:1688 handle_label_follows_window_tracking`     |
|                        | 副标题 chip：图标走 <svg><use>…；locale 里也不留字符图标                         | 收窄、改名「副标题 chip：locale 里不留 ⚔ 之类字符图标…」 | `crates/hm-ui/src/overlay/deck/header.rs:623 sub_chips_follow_deck_ts_order`；`xtask/src/locks/copy.rs:32 locales_carry_no_glyph_icons`             |
| `rendererR5Units`      | IR-E-04：设置页计数器五小节的分类表与悬浮层 COUNTER_SPECS 的 tone 逐项一致       | 收窄、改名「IR-E-04：设置页计数器五小节每节都有计数器…」 | `crates/hm-core/src/counters.rs:228 counter_tone_matches_special_counter_tone`、`:300 badge_tables_are_the_settings_tables`                          |
| `rendererReviewUi`     | 对手 HUD：生命 / 攻 / 法伤 / 法力与我方对称，奥秘只认权威计数                    | 删                                                      | `crates/hm-ui/src/overlay/hud/hp.rs:318 pills_order_low_hp_armor_and_opp_counts`                                                                       |
|                        | 对手 HUD：法力上限缺省时回退 counters.oppMaxResources，无数据不造胶囊            | 删                                                      | `crates/hm-ui/src/overlay/hud/hp.rs:308 mana_line_matches_ts_mana_crystal_line`（回退在宿主）                                                          |
|                        | 计数器 hover：复用唯一 #card-pop 的文字模式                                      | 删                                                      | `crates/hm-ui/src/overlay/badges.rs` 调 `tip::show_text_pop`；DOM D2                                                                                  |
|                        | overlay 竞技场空态：使用 waiting-card 统一骨架                                   | 删                                                      | hm-ui `crates/hm-ui/src/overlay/arena/` 用例（w5-arena）                                                                                              |
|                        | overlay 竞技场：地下竞技场输后重抽（REDRAFTING）仍是选秀态（B3-12）              | 删                                                      | `crates/hm-ui/src/overlay/arena/stage.rs:699 redraft_and_miss_kinds`；hm-data `arena/draft_view.rs` redraft 用例                                       |
|                        | 战棋环境信息：每个环境项是 bg-chip，生命曲线独立于两行网格                       | 删                                                      | `crates/hm-ui/src/overlay/bg/env.rs:291 shop_chip_classes_follow_ts_order`；网格无文本层断言（§8 不迁）                                                |
| `rendererShared`       | O-03：悬浮层不再持有 shared/overlay 的「同口径」手抄副本（源码锁）               | 收窄、改名「O-03：渲染层共用模块不再持有…」             | 悬浮层模块那部分随删（§4.3 rendererShared 251）                                                                                                       |
|                        | L-23：本地玩家未解析在悬浮层与主窗状态区各有一行告警                             | 收窄：删 `overlayConstructed/deck.ts` 一半              | `crates/hm-core/src/deck_panel.rs:1826 alerts_rank_err_over_warn_over_unknown`                                                                         |
| `sharedModules`        | IR-G3-02 ①：对手侧不可得 / 单例计数器表…设置页与悬浮层同表                       | 收窄：删 `overlayHud.ts` 一半                           | `crates/hm-core/src/counters.rs:200 counter_side_available_matches_the_shared_tables`                                                                  |
|                        | IR-G3-02 ②：每个 SPECIAL_COUNTER_IDS 在悬浮层 COUNTER_SPECS 里恰好登记一次徽章   | 删                                                      | `crates/hm-core/src/counters/badges.rs:1292 every_counter_id_has_exactly_one_badge_under_always`                                                       |
|                        | IR-G3-02：主播遮罩的起点动作、窗口期、显隐与定时器口径                           | 删（`src/shared/streamer.ts` 已删）                     | `crates/hm-core/src/overlay_stage.rs:1109 streamer_mask_start_reset_clear_keep`、`crates/hm-ui/src/overlay/streamer.rs:428 mask_timer_rekeys_on_game_or_deadline_change` |
|                        | IR-G3-02：原型统计三级回退（精确 → 小写 → 连字符 slug）…                         | 删（`src/shared/lookup.ts` 已删）                       | `crates/hm-core/src/opp_panel.rs:1181 archetype_lookup_falls_back_three_levels`                                                                        |
| `tauriBridge`          | 装配：publishStage 覆盖入口并清理残骸… / r13 w3-switch：根 index.html…           | 夹具改用根 `overlay.html`                               | TS 侧断言不减；Rust 侧 `xtask/src/tasks/stage_tauri.rs:560 publish_overwrites_hosts_last_and_cleans_leftovers`                                        |
|                        | D1-19：两份 HTML 零内联 style=""…                                                | 收窄：TS 宿主页只剩 index.html                          | 「两个宿主同一份 CSP」改核 hm-ui 悬浮层页 = hm-ui 主窗页：`xtask/src/tasks/stage_tauri.rs:537 overlay_page_csp_matches_host_and_only_adds_wasm_unsafe_eval` |
| `tokens`               | 两份 HTML 各自按 tokens → 组件层 → 自有样式的顺序加载，且不串宿主                | 收窄、改名「TS 主窗页按…」（r15b 合并后为「hm-ui 主窗页按…」） | 悬浮层一侧（含 `html[data-host="overlay"]`）→ `xtask/src/locks/tokens.rs:249 hosts_load_tokens_then_components_then_own`（改锚 `boot.rs`）    |
|                        | 被删的 38 个变量名… / D1-15：C 段退役的 13 个旧名…                               | 收窄：扫描面去掉 overlay.html                           | xtask `locks::tokens`（`xtask/src/locks/tokens.rs`，扫描面 hm-ui 源码 + 两份 trunk 页）                                                                |
|                        | D1-15：五份 CSS 的每个类选择器都有 DOM 来源（死样式清零；悬浮层待交接项单列）    | 删（连同 `classProducers`）                             | `xtask/src/locks/tokens.rs:1272 d1_15_every_class_selector_has_a_dom_source`                                                                           |
| `uiMode`               | 关键牌（gameChangers）已彻底移除                                                 | 扫描面 overlay.html → `crates/hm-ui/overlay.html`       | `crates/hm-contract/tests/port_settings.rs:112 retired_features_stay_retired`                                                                          |
|                        | 战场部件的宿主节点都在，且初始 hidden                                            | 删                                                      | 随删，D2（§4.3 uiMode 146）                                                                                                                           |
|                        | 贴屏浮窗闸门：inGame + showSecrets，且不得再套外层指纹                           | 删                                                      | `crates/hm-core/src/opp_panel.rs:1750 live_secrets_title_count_and_float_gate`                                                                         |
|                        | 墓地不进普通模式关掉的模块清单，简洁档也必须打开                                 | 收窄：删 overlayConstructed 一半                        | hm-ui `crates/hm-ui/src/overlay/hud/grave.rs` 用例（w4-opp-b）                                                                                        |
|                        | 奥秘候选的「已排除」走 buildCardRow 的 excluded，不另造同义类名                  | 收窄、改名「奥秘候选的「已排除」不另造同义类名…」       | `crates/hm-ui/src/overlay/hud/mod.rs:435 row_class_order_matches_ts_class_list_adds`                                                                   |
|                        | 对手手牌标记层两档都出…                                                          | 收窄：删 overlay.html 拖柄 / 宿主一半                   | `crates/hm-ui/src/overlay/stage/hand_markers.rs` 用例；`crates/hm-app/tests/port_settings_schema.rs:129 opp_hand_markers_are_registered_on_every_surface` |
|                        | 回合单位单源 —— TURN tag 与 NUM_TURNS_IN_HAND 都要过 gameRound                   | 收窄：只留 `gameRound` 导出                             | `crates/hm-core/src/opp_panel.rs:789 opp_hand_turn_label_folds_half_turns`、`deck_panel.rs:1971 turn_no_only_in_game_without_result`、`overlay_stage.rs:800 marker_round_matches_the_chip_turn` |
| `contractFieldReaders` | IR2-D-14：契约里渲染层零读取的字段都有归类                                       | 读者口径改为 TS 主窗 + 共享层 + hm-ui                   | 当时离线复算 2051 字段 / 298 零读取 = 298 登记；整文件随 `69dee951` 删，见 §10.2 contractFieldReaders                                                |
| `mainWindowSwitch`     | w3-switch ④ / ②④ / ① / ①③（OVERLAY_PAGE、build:ui 参数、stageHmUi 夹具）         | 同步 r15 口径                                           | §4.2 mainWindowSwitch 一节（`main_window.rs` / `build_ui.rs` / `stage_tauri.rs` / `windows.rs`，行号已重核）                                         |

整条删除合计 17 条（上表「删」）；整文件 57 个（§9.1）。词法计数（顶层 test + 子用例）1043 → 781。

### 9.3 §7 核对步骤的现状

1. §2 的 53 条：L / V / D / R 已在 r15-test-ledger 销项；C 23 条与 §2.7 的 19 条：r15-css-locks 已合入 int/r15（`ac469cb9`）；X 2 条：
   r15-contract-rs 已合入（`f67726ae`）。
2. §3 的 4 条必需探针（P-G16b / P-G22 / P-G24 / P-G27）：以 r15-d2-ovl 判据表为准，本节不改变探针口径。现状见 §3.1 现状列：P-G27 → `A10-W-29`、P-G25 → `A10-W-30`、P-G16b → `A10-W-25`；P-G22 / P-G24 无场景，指向 hm-ui 单测（NEW-r15c-ledger-01）。
3. §4 的「待迁」：r15-xtask-finish 已合入（`b96b705c`）；ciWorkflows 6 条由 tsport-a 补（§10.1）；原无落点的 13 条工作流锁已由 tsport-c `locks::ts_port_wf` 移植，残项与其余无落点项见 §0.4。
4. §6.2 四项：ui-size 向量已搬、8 条仓库锁已迁、test-floor 接替（`xtask min-tests`）；golden-diff git 端到端至今无落点（TS 与 xtask-parity 均已删），见 §0.4。
5. 宿主侧删 `overlayEngine` 开关：`wp15/ovl-engine-rm` `030ce782` 已合入（`a25a98da`，r15c），见 §4.2 overlayEngineTrial。

## 10. `a559ba34` 之后改动的 16 个 TS 测试文件（r15 删 TS 时补）

> 审阅切换闸门 A1（work-fe）：`a559ba34`（prep/r15-stack 基线）之后改过的 16 个 `src/test/*.test.ts`，逐用例写去向。依据：
> `impl/r15/reports/tsport.md` 的 tsport-a（`131f8fb4`）/ tsport-b（`cc6400bb`）两节，口径是 `git diff a559ba34 95aebce4` 的 + 行；
> 外加 tsport 基线之后 r15 b-small `8723e4a7` 新增的 1 条（§10.1 #12）。预备栈 `5ba26201` / `3240f9fa` / `08913d5f` / `9a94b879`
> 对这些文件的删除 / 收窄去向见 §4.2、§9 与 `r15-del-main-ts.md` §4，这里不重复。文件:行按 wp15/ledger `d207e510` 用 grep 核过。
>
> 类：**a** 有理由删除（断言对象随 TS / npm 消失）；**b** 已有等价 Rust / xtask 用例；**c** 删 TS 前新移植（xtask `locks::ts_port_ci`
> 或 hm-browser 场景）。合计 37 条：a 9 / b 15 / c 13（r15d 回写：#10 / #11 所指用例已随 `9e79072f` 删，b → a）；另 settingsSnapshotLimit 只改文件头注释，不计。

### 10.1 工具 / 锁类 8 个文件（tsport-a + b-small）

prep `9a94b879` 在 TS 侧把 ciWorkflows 的 R12-X1 / R13-X7 / E1-04 改回 windows 作业、两份工作流的口径并删了 NEW-GW-01（摘取冲突的残留），
工作流实物以 r15b 为准（`.github/workflows/rust.yml:448` 有 `package` 作业），xtask 版按实物锁。

| #   | 类  | TS 用例（文件 · 用例名）                                                                                                        | 新用例                                                                                  | 文件:行                                                       | 说明 / 理由                                                                                                       |
| --- | --- | ------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- | ------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| 1   | c   | ciWorkflows · 跑 cargo 的作业都先显式装 rust-toolchain.toml 钉的工具链                                                          | `xtask locks::ts_port_ci::cargo_jobs_install_pinned_toolchain_first`                    | `xtask/src/locks/ts_port_ci.rs:124`                           | 作业数 11 → 13 改为「必含」10 个 Rust 侧作业，不锁总数                                                            |
| 2   | c   | ciWorkflows · r13 w3-switch：先装配 dist/tauri 的作业都装 wasm32 目标与钉版 trunk，并先出 hm-ui 产物                            | `…::ui_assembling_jobs_install_wasm32_and_pinned_trunk_first`                           | `xtask/src/locks/ts_port_ci.rs:176`                           | build:ui / stage:tauri 认 npm 与 `cargo xtask` 两种写法                                                           |
| 3   | c   | ciWorkflows · R12-X1：rust.yml 的 package 作业在 release 档 build:ui 之后跑 hm-ui 体积门禁（Git Bash 的 GNU gzip）              | `…::package_job_size_gate_runs_after_release_build_ui`                                  | `xtask/src/locks/ts_port_ci.rs:254`                           | 只锁 xtask 那一步体积门禁；JS 那步（`check-ui-size.mjs` / `npm run build:ui`）随 de-npm 删，不移植                |
| 4   | c   | ciWorkflows · R13-X7：package 作业的体积门禁带 --base <上一放行头>                                                              | `…::package_job_size_gate_compares_with_previous_release_head`                          | `xtask/src/locks/ts_port_ci.rs:279`                           | sizebase 步骤断言照搬                                                                                             |
| 5   | c   | ciWorkflows · E1-04：发版先断言 tag 指向的提交上 ci.yml / rust.yml / cascade-smoke-rs.yml 全部作业已绿，清单与作业名同步        | `…::release_ci_gate_lists_every_gate_workflow_job`                                      | `xtask/src/locks/ts_port_ci.rs:353`                           | ci.yml 不存在就跳过                                                                                               |
| 6   | c   | ciWorkflows · NEW-GW-01：Rust 版真层叠冒烟必过——钉 Chrome for Testing（sha256 校验），红了照样出摘要与 artifact                 | `…::rust_cascade_smoke_pins_chrome_for_testing`                                         | `xtask/src/locks/ts_port_ci.rs:443`                           | 逐条照搬                                                                                                          |
| 7   | c   | uiSizeBudget · R12-X1：仓库里的预算文件合法；两包 / 量法 / 阈值口径；写回格式与提交的字节一致（warnRatio 0.9 → 0.5 那一句）      | `…::ui_size_budget_warns_below_half_margin`                                             | `xtask/src/locks/ts_port_ci.rs:518`                           | 其余断言已有：`xtask/src/tasks/ui_size.rs:1831 repo_budget_is_valid_and_round_trips`                             |
| 8   | b   | uiSizeBudget · R12-X1 向量：超上限红、余量 < warnRatio × margin 预警、较 last 涨超步长预警、低于上限超过步长提示下调            | `ui_size::tests::vectors_evaluate_and_lower`                                            | `xtask/src/tasks/ui_size.rs:1655`                             | 只改标题，断言体不变、向量共用                                                                                    |
| 9   | b   | uiSizeBudget · R12-X1 向量：命令行（未知参数 / 缺值 / --date 格式 / R13-X1 --force）                                            | `ui_size::tests::vectors_cli`                                                           | `xtask/src/tasks/ui_size.rs:1878`                             | 同上                                                                                                              |
| 10  | a   | uiSizeBudget · R13-X1 向量：主窗为 TS 时跳过（文案与 xtask 同一份），WASM 或 --force 照量                                       | —（`ui_size::tests::vectors_main_window` 已删） | — | R13-X1「主窗是 TS 时跳过」随 r15 删 TS 主窗去掉：`9e79072f` 删 `main_window_skip`、本用例与向量 mainWindow 组（`ui_size.rs:9-10` 模块头说明）；主窗只能是 WASM，恒量，`--force` 照收无作用 |
| 11  | a   | uiSizeBudget · R13-X1：主窗为 TS（回退）时体积门禁跳过且退出 0——临时目录里子进程跑真脚本、没有 hm-ui 产物                       | —（`ui_size::tests::ts_main_window_skips_and_exits_zero` 已删） | — | 同 #10，`9e79072f` 一并删；JS 脚本随 de-npm 删 |
| 12  | b   | uiSizeBudget · NEW-c13ci-03：warnRatio ≤ 1 − roundTo / margin 自检…；仓库预算两包满足（`8723e4a7`，tsport 基线之后新增）        | `ui_size::tests::warn_ratio_must_leave_room_after_ratchet`                              | `xtask/src/tasks/ui_size.rs:1739`                             | 同提交两边各加一条，断言逐句相同（含仓库预算两包那一段）                                                          |
| 13  | b   | toolchainConfig · IR2-A-09：docs/rust 的命令数 = IPC_COMMANDS 长度，事件清单 = 宿主实际发射的全部通道（`hmAppSources` 加扫 hm-domain） | `repo_locks::ipc_command_count_and_event_list_match_docs`                        | `xtask/src/repo_locks.rs:84`                                  | 已扫 hm-domain                                                                                                    |
| 14  | b   | toolchainConfig · IR2-B-02：计数器模式清洗只剩一份（改读 hm-domain `settings_rules.rs`）                                        | `repo_locks::counter_mode_sanitizer_has_a_single_definition`                            | `xtask/src/repo_locks.rs:150`                                 | 已读 settings_rules.rs                                                                                            |
| 15  | b   | toolchainConfig · IR2-A-04：命令回包类型化棘轮（TYPED_COMMANDS 加 `twitch_auth`）                                               | `repo_locks::ipc_commands_stay_typed`                                                   | `xtask/src/repo_locks.rs:307`                                 | 清单已含 twitch_auth                                                                                              |
| 16  | a   | toolchainConfig · IR2-A-11：渲染层抄的上限 / 范围常量与宿主同值（改读 settings_rules.rs）                                       | —                                                                                       | —                                                             | 断言对象是 TS 渲染层抄的常量，随 TS 删。遗留：`crates/hm-ui/src/overlay/chime.rs:20` 自抄 `TURN_CHIME_VOLUME_MIN = 0.1`，与 `crates/hm-domain/src/settings_rules.rs:215` 无跨 crate 锁，建议改引单一来源（NEW-r15c-ledger-03，P3，记 r16） |
| 17  | a   | overlayEngineTrial · r14-ovl-trial：装配——悬浮层页与悬浮层包随包…（`fakeDist` 夹具 `overlay-replay.json` → `.ndjson`）         | —                                                                                       | —                                                             | 改的是夹具数据、非断言；装配断言见 `xtask/src/tasks/stage_tauri.rs:646 hm_ui_is_staged_at_root_with_host_csp`    |
| 18  | a   | overlayEngineTrial · r14-ovl-trial：隐藏键只走设置登记面（改读 settings_rules.rs，表尾 overlayEngine 之后只许 `mainWinBounds`）  | —                                                                                       | —                                                             | 断言对象 overlayEngine 开关随 S2 删（宿主侧 `030ce782` 已于 `a25a98da` 合入；老键净化由 `crates/hm-app/tests/settings_compat.rs:323 retired_overlay_engine_from_a_trial_build_is_dropped_silently` 锁，§4.2）         |
| 19  | c   | sharedModules · IR-G3-02：密钥占位符 TS ↔ Rust 同值…（改读 settings_rules.rs）                                                  | `…::secret_placeholder_same_in_host_and_hm_ui`                                          | `xtask/src/locks/ts_port_ci.rs:533`                           | TS 一侧随删，改锚 hm-ui 两份副本与 hm-domain 同值；安装目录形状那一半未改，见 §4.3 sharedModules                  |
| 20  | b   | installerHardening · IR-D-24：勾「删除应用程序数据」时一并删凭据管理器里的 HearthMate 凭据（secrets.rs 新路径、密钥 3 → 4）    | `locks::copy::ir_d_24_uninstall_deletes_credentials`                                    | `xtask/src/locks/copy.rs:511`                                 | 已读 hm-app/src/secrets.rs、断言 4 个                                                                             |
| 21  | b   | tokens · D1-15：五份 CSS 的每个类选择器都有 DOM 来源（`classProducers` 加扫 hm-ui/src 的 `class="…"`）                          | `locks::tokens::d1_15_every_class_selector_has_a_dom_source`                            | `xtask/src/locks/tokens.rs:1272`                              | hm-ui 字符串字面量全收，覆盖 view! 里的 class                                                                    |
| —   | —   | settingsSnapshotLimit · 只改文件头注释里的路径                                                                                  | —                                                                                       | —                                                             | 无断言改动，不计                                                                                                  |

### 10.2 渲染层 / 共享层 8 个文件（tsport-b）

| #   | 类  | TS 用例（文件 · 用例名）                                                                                                     | 新用例                                                                                                  | 文件:行                                                                                     | 说明 / 理由                                                                                   |
| --- | --- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| 22  | c   | hmUiBootJs · R13-X2：主窗包在 import 胶水 JS 之前按 TS primeSkinFromCache 口径预写 <html>（白名单 / ≤200 字 / meta）         | hm-browser `TSPORT-B-01`（`tsp_b01` primed 段）                                                         | `crates/hm-browser/src/smoke/tsport_b.rs:134`；登记 `smoke/checks.rs:252`                  | boot.js 删 TS 后仍出货                                                                        |
| 23  | c   | hmUiBootJs · R13-X2：皮肤关闭 / 缓存损坏 / localStorage 不可用时静默跳过；悬浮层包不预写；都照常 init                        | hm-browser `TSPORT-B-01`（`tsp_b01` 五个子场景）                                                        | `crates/hm-browser/src/smoke/tsport_b.rs:134`                                               |                                                                                               |
| 24  | c   | hmUiBootJs · r13 w3-parity-fix P2-2（da22d716）：wasm 起不来时落 renderer_log 并写双语致命横幅；wasm 已挂出的横幅不覆盖      | hm-browser `TSPORT-B-02`（`tsp_b02`）                                                                   | `crates/hm-browser/src/smoke/tsport_b.rs:212`；登记 `smoke/checks.rs:258`                  | 新造横幅 / 复用静态横幅 / 不覆盖 wasm 横幅 / 无宿主 / 悬浮层包五段                            |
| 25  | c   | hmUiBootJs · 外部审阅 U7：打开日志目录失败时横幅给出日志路径；「导出诊断」成功给目录、失败说一句、取消不提示                 | hm-browser `TSPORT-B-03`（`tsp_b03`）                                                                   | `crates/hm-browser/src/smoke/tsport_b.rs:331`；登记 `smoke/checks.rs:264`                  | 点击序列与回包逐条同 TS                                                                       |
| 26  | c   | r8UiCascade · NEW-ui-css-03：内容区 ≤949 选牌行胜率格只留形状…（UI10 新增断言：无 lang 11px、zh-CN 参考榜 12px、收窄档 0）  | hm-browser `TSPORT-B-04`（`tsp_b04`）                                                                   | `crates/hm-browser/src/smoke/tsport_b.rs:422`；登记 `smoke/checks.rs:270`                  | 产物 `styles/*.css` 真算计算字号，另加 en-US 仍 11px；注释改动不计                            |
| 27  | b   | i18nAudit · r15b NEW-ci-02：行注释 / 字符串 / 字符字面量里的 `/*` 不开块注释，块注释可嵌套，raw 串原样保留                   | `i18n_audit::tests::rust_comment_lexer_ignores_block_openers_in_line_comments_and_strings`              | `xtask/src/tasks/i18n_audit.rs:1212`                                                        | 输入逐行相同，断言是超集                                                                      |
| 28  | b   | i18nAudit · r15-ext-i18n-plural：fmt_plural / UiText::plural / format_plural 取第一个实参的字面键…                           | `i18n_audit::tests::rust_plural_calls_pick_literal_first_arg`                                           | `xtask/src/tasks/i18n_audit.rs:1261`                                                        | 输入、期望逐项相同                                                                            |
| 29  | b   | i18nAudit · r15b NEW-ci-04：生产与测试都不引用的键也进门禁                                                                   | `i18n_audit::tests::unused_keys_are_gate_problems`                                                      | `xtask/src/tasks/i18n_audit.rs:1371`                                                        | 同序同措辞，另核 render_report                                                                |
| 30  | b   | tauriBridge · 矩形上报（W4、R15）：被拒或回失败信封时按 50 / 200 / 800 ms 退避重发同一组矩形，收下即停；补发三次后同内容不再发 | hm-ui `overlay::hit::tests::rejected_report_is_resent_on_next_sample`、`exhausted_resends_stop_sending_the_same_rects`；`overlay::host::tests::refused_ignore_reply_is_a_rejection`、`only_host_rejection_resends_ignore_report` | `crates/hm-ui/src/overlay/hit.rs:893`、`:943`；`crates/hm-ui/src/overlay/host.rs:344`、`:328` | TS 桥随 TS 悬浮层删，职责在 hm-ui 悬浮层；计时器接线端到端另有 hm-browser `A10-W-26`（`crates/hm-browser/src/smoke/wovl_hit.rs:349 w26`，失败信封路径）                                                      |
| 31  | a   | tauriBridge · IR2-A-11：悬浮层 setSetting 的前端白名单与宿主 OVERLAY_SETTING_KEY_PREFIXES / OVERLAY_INPANEL_KEYS 逐项相同（`rustSettingsStrTable` 改读 settings_rules.rs，仅路径） | —                                                                     | —                                                                                           | 断言对象是 TS 悬浮层 setSetting 白名单，随 TS 桥删；原断言去向见 §4.3 tauriBridge；出货 hm-ui 侧另有等价锁 `crates/hm-ui/src/overlay/host.rs:276 whitelist_matches_host_constants`             |
| 32  | b   | mainWindowSwitch · w3-switch ①：build:ui 的 trunk 参数 / 环境（measure 参数 `--features replay` 与 parseArgs）               | `build_ui::tests::trunk_args_and_options_follow_js`                                                     | `xtask/src/tasks/build_ui.rs:277`                                                           | measure + locked 同序、`--measure` 解析、`--dev` 时 measure=false；build-ui.mjs 随 npm 删     |
| 33  | b   | uiMode · uiMode：默认值 / 迁移 / 枚举值已归 Rust 设置层（源码锁；改读 settings_rules.rs，仅路径）                            | `ui_mode_setting_is_a_two_value_enum_and_old_files_land_on_expert`                                      | `crates/hm-app/tests/port_settings_schema.rs:89`                                            | §4.3 uiMode 已登记                                                                            |
| 34  | b   | uiMode · 对手手牌标记层两档都出——不进 NORMAL_MODULE_OFF，也不进「显示内容」的简洁例外（仅路径）                              | `opp_hand_markers_are_registered_on_every_surface`                                                      | `crates/hm-app/tests/port_settings_schema.rs:129`                                           | §4.3 uiMode 已登记                                                                            |
| 35  | a   | rendererSettingsRows · D1-03：「复位悬浮层布局」补丁覆盖全部 overlayPos* / overlaySize* 键，值等于出厂值（仅路径）           | —                                                                                                       | —                                                                                           | 断言对象是 TS 渲染层的复位补丁，随 TS 删；出货 hm-ui 补丁另有等价锁 `crates/hm-ui/src/pages/settings/actions.rs:1896 layout_reset_patch_covers_every_layout_key`、`crates/hm-app/tests/port_settings_schema.rs:180`                                                      |
| 36  | a   | rendererSettingsRows · IR-G1c-06：SETTING_ROWS 的 min/max 与选项值域，与 Rust 逐键对拍（仅路径）                             | —                                                                                                       | —                                                                                           | 断言对象是 TS `settingsMeta.SETTING_ROWS`，随 TS 删；hm-ui 设置页值域取宿主 `get-settings-ui-schema` |
| 37  | a   | contractFieldReaders · IR2-D-14：契约里渲染层零读取的字段都有归类（UNREAD_CONTRACT_FIELDS 新增 16 项）                       | —                                                                                                       | —                                                                                           | 测的是「TS 渲染层没读的契约字段有归类」，TS 删后主体消失；日后做 hm-ui 字段读取扫描时只需带 `AppSettings.mainWinBounds`、`LostMatchesVM.lastAt` 两项，其余 14 项 hm-ui 本来就读 |

残留：`src/test/hmUiBootJs.test.ts`（#22–#25 的 TS 原件）已于 `1627d598` 删除，见文首；不影响上表去向。

## 11. xtask-parity 信息用例去向（r15d d-npm）

`scripts/xtask-parity.sh`（`9303ae80` 时）有 6 个「信息」用例（异常输入，只看不判）。删 parity 前最后一次实跑（accept-r15b1 门禁）有差异的是下面 2 个，其余 4 个（`versions-tag-missing`、`i18n-audit-unknown-arg`、`ui-size-unknown-arg`、`stage-source-comment`）两侧一致，删 parity 后不另立用例。

| parity 用例 | 输入 | JS 版 | xtask | 去向 |
| --- | --- | --- | --- | --- |
| `golden-base-missing` | `golden-diff --base`（缺值） | `git diff undefined` 抛异常栈，退出码 1 | `[xtask golden-diff] --base 缺参数`，退出码 1 | 转断言：`golden_diff::tests::missing_flag_values_fail_at_parse_time`（`xtask/src/tasks/golden_diff.rs`），锁住解析阶段即报错、不碰 git；报错文本以 xtask 为准 |
| `golden-dir-missing` | `golden-diff --dir`（缺值） | 读 `undefined.replace` 抛 TypeError，退出码 1 | `[xtask golden-diff] --dir 缺参数`，退出码 1 | 同上（同一用例，另带 `--audit` / `--full` 前置的组合） |
