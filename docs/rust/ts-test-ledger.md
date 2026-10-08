## CSS / 文案锁（r15-css-locks）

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
