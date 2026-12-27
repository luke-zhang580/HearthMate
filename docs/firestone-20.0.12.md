# Firestone 19.5.15 到 20.0.12 的本机对照

2026-12-26 核对了 Overwolf 保留的两个安装目录、各自的 manifest 和更新记录。两次解包都通过 HearthMate 的生产提取器。HearthMate 之前随包的 19.5.14 与本机 19.5.15 在关联卡、分组、端点三项内容上完全相同。以下差异按本机两版计算，卡库固定为 [HearthstoneJSON 260747](https://api.hearthstonejson.com/v1/260747/enUS/cards.json)。

| 项目 | 19.5.15 | 20.0.12 | HearthMate 处理 |
| --- | --- | --- | --- |
| 关联来源 | 2,261 | 2,437 | 新增 176 条，旧来源的关联内容全部保留 |
| 具名分组 | 67 | 67 | 逐项相同 |
| 对局与统计端点 | 7 | 7 | 兼容新版 CDN 常量和模式参数，保留选牌统计的职业与时间筛选 |
| 本机主脚本 | `main-OBSM7CYJ.js` | `main-ZF43XIFR.js` | 只读核对编译产物中的模块，仓库只保存派生数据和自主实现 |

176 条中有 175 条来自英雄技能与外观变体。圣骑士的 49 条指向白银之手新兵，萨满的 33 条指向图腾，潜行者的 47 条指向匕首，死亡骑士的 46 条指向食尸鬼。另 1 条为塞特斯 `BE_557` 关联钢铁魔像 `BE_561t`。[随包数据](../data/firestone-pack.json) · [提取与版本校验](../crates/hm-data/src/cards/firestone.rs)

## 卡牌行为

| 来源 | 触发协同高亮的条件 |
| --- | --- |
| 铁刃护手原版与核心版、首席管理官奥丁 | 己方手牌、牌库和场上可获得护甲的牌 |
| 轰炸 | 己方机械及有召唤机械标签的牌，含场上机械 |
| 骷髅牛 | 手牌与牌库中给随从加攻的牌 |
| 谦恭审判 | 仅牌库中的随从 |
| 型如泰坦、时光扭曲先知、混乱触须 | 分别匹配手牌和牌库中的野兽、伤害法术、触须生成来源 |
| 法瑞克 | 牌库中的残骸消耗者，手牌和牌库中的残骸产生者 |

[高亮表](../data/rules/highlights.json) 增加 9 个来源卡号，调整法瑞克 1 条，展开共享规则后共 1,295 个来源。当前 5,303 条标签记录保留旧表事实，补入本机 20.0.12 中文卡表的 `GIVES_MINION_ATTACK` 452 条、`SUMMONS_MECH` 22 条、`GENERATE_CORPSE` 20 条。数量含已有卡号及衍生牌，按 `id`、`dbfId` 与精确构建匹配。卡表中唯一没有正式对应项的 `MIXED_CONCOCTION_UNKNOWN` 未引入。普通生成池不读取这些高亮标签。[标签读取](../crates/hm-data/src/cards/highlight_tags.rs) · [场景回归](../crates/hm-core/tests/d63_highlights.rs)

套圈圈 `DMF_105` 与腐蚀版 `DMF_105t` 已有当前职业奥秘法术过滤，补了[同职业、异职业及非奥秘排除测试](../crates/hm-core/tests/r12_rule_data.rs)。恩佐斯，梦境之末已有四技能展示、同侧亡语墓地候选及结算后的实际复活记录，沿用原实现。

## 竞技场与地下竞技场

两个模式分别发布传说卡包与单选统计。版本固定为 `last-patch`，选牌样本取全职业 `global`。命中当前切片时复用既有缓存。只有两个数据源都新鲜、至少 100,000 次单选、每行有合法卡号和非负整数且 0 胜档提供次数之和等于 `dataPoints`，才使用单选列表缩小候选范围。

若已见配牌在完整单选表中从未单出，保留能解释它的礼包。多条线索指向重叠候选时取交集，互斥候选各自核算牌库剩余槽位。缺样、过期或统计不符时沿用原先评分。所有结果只在推测组中展示。复刻卡比较时共用项目的归一函数，保留独立核心卡例外与原始展示卡号。

奥术封印或克苏恩之嗣完整结算后，已有的起始牌组证据可以支持克苏恩传说组。没有对应实体时不填入已知牌位。若已观察到克苏恩离库，则按真实实体置灰。对手导入套牌、牌库抽空等情况仍清空推断。[推断与测试](../crates/hm-core/src/tracker/arena_buckets.rs) · [统计解析](../crates/hm-data/src/cloud/parse.rs) · [缓存隔离](../crates/hm-data/src/cloud/service_tests.rs)

## 组卡器

在卡组库的组卡器展开「本机草稿」，输入可选名称并点「保存草稿」。可以保存尚未满编、能通过现有编码检查的卡组。只在本机 WebView 中保存名称和完整卡组码，恢复时按当前卡库解码，保留备牌。相同卡组码再次保存会更新名称并置顶。最多保留 12 份，满额后由用户选择删除哪一份。恢复前若有编辑内容会请求确认，取消或解码失败保留原草稿。删除存档不清空编辑器。清除应用站点数据会清除本机草稿。

这里采用手动保存。Firestone 的自动保存、按活动 ID 覆盖和超额淘汰不在此次变更内。[实现与单测](../crates/hm-ui/src/pages/builder/drafts.rs) · [浏览器场景 RR-BUILDER](../crates/hm-browser/src/smoke/wmain.rs)

## 12 月 27 日的手牌复核

本轮覆盖标准、狂野、普通竞技场和地下竞技场。对照本机 19.5.15 和 20.0.12 的规则后，用随包 260747 卡表重放本机存档。下表的实体号只在各自对局内有效。

| 变化 | 处理与复核 |
| --- | --- |
| 假证精华 `CAP_405t7` | [审判组件](../crates/hm-core/src/log/power/kazakus_trials.rs)正常结束后，每个已确认的对手手牌目标减 2 费。同组件重复记录只算一次。两局分别命中 3 张和 4 张，未命中的 1 张和 3 张没有变化。第一局实体 204 刚转手，按当时控制者认定，10 费变 8 费。己方仍读实际费用。[四模式回归](../crates/hm-core/tests/r26_creator_history.rs) |
| 洞见之子 `BE_298` | 手牌行和手牌标记显示每张牌已观察到的符文。两局里分别看到实体 234 从鲜血变为鲜血与冰霜，实体 95 从冰霜变为冰霜与邪恶。牌名仍隐藏。[实体回归](../crates/hm-core/tests/d64_creator_parent.rs) |
| 美味奶酪 `VAC_955t` | 公开后隐藏的牌在升级时可能缺少卡号，特效写作 `Source=0`。要求当前回合的同一手牌触发并以自身为唯一目标，且有戈贡佐姆生成证据。一局实体 171 的召唤费用从 1 升至 2，打出前仍为 2，随后脚本值确认。法术本身始终是 2 费。[费用记录](../crates/hm-core/src/tracker/constructed/cheese.rs) |
| 巴珊娜·符文图腾的树人 `MEND_046t` | [关联牌白名单](../data/rules/cardFamilies.json)已加入树人，沿用上层精灵小学生 `TIME_704t` 对实体标签 `DISPLAY_CARD_ON_MOUSEOVER`（1078）的处理。单局手牌实体 192、195、198 分别对应滋养自然、共生术、生命绽放。另一次重放中，实体 194 变形前仍显示新生闪电。变形定义明确写入 0 后才撤销旧关联。没有标签的隐藏树人不借用同批法术。[关联回归](../crates/hm-core/tests/r12_entity_links.rs) |
| 戈弗雷的地图集 `JAIL_509e` | 部分返还牌只保留抽牌来源。原先回库先清来源，漏扣候选。现在[换区前先核对公开牌](../crates/hm-core/src/tracker/constructed/zone_flow.rs)，同名按份数扣减，仍隐藏最后一个候选的身份。[合成回归](../crates/hm-core/tests/r13_audit_fixes.rs)已覆盖。6 份含地图集的存档未见返还牌直接从手牌回库，仍缺该路径的实盘证据。 |
| 竞技场选秀 | 普通和地下竞技场的[参考榜限制](rust/03-补丁日与规则维护.md#竞技场选秀限制)已按版本处理。选秀限制只用于参考榜，发现与随机生成仍须各自核对。 |

12 月 27 日另查 HearthSim 的四份公开 `258741` 原局。按地图集返还效果的来源、目标和后续区域变化逐个追踪，[戈弗雷](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/a14_opponent_godfrey_the_betrayer.hsreplay.xml) 7 张、[交易](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/a7_opponent_trades.hsreplay.xml) 7 张、[噩梦燃料](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/b4_player_deja_vu_nightmare_fuel.hsreplay.xml) 5 张、[牌库顶](https://github.com/HearthSim/hsreplay-test-data/blob/662b364b7c0af62b96fe45367ad5fc28f3f74e98/hdt-tests/f5_opponent_qonzu_top_of_player_deck.hsreplay.xml) 1 张。20 个返还实体均未见从手牌直接进入牌库。首局第 12019、12056 行回库的是新建的 `JAIL_399t1` 实体 259、260，不计作返还牌回库。

## 后续对照

- 时空大盗拉法姆的标准术士开局 30 血与 40 牌、霍格的牌库空位与传说牌，都可能被新版用来推断隐藏身份。保留项目对[霍格复制实体](../crates/hm-core/tests/d63_highlights.rs)的追踪，不把这两种推测登记为已知牌。恩佐斯的亡语复活候选与实际复活记录已有[分别处理](../crates/hm-core/tests/dynamic_related.rs)。
- 下一批优先找法师施放始生研习时出现西芙的同次选项，以及地下竞技场败后补选第二张当期古神的完整过程。其余[实盘缺口](firestone-shared-rule-checklist.md#12-月-26-日的接续检查)仍按原证据要求跟进。

## 2026-12-27 验证记录

| 范围 | 结果 |
| --- | --- |
| 核心、数据、回放与工具 | `hm-core`、`hm-data`、`hm-golden`、`xtask` 最终整轮 3,238 通过、0 失败、12 忽略。前一轮的树人变形残留已用第二份原局复验。黄金基线审计通过。 |
| 手牌面板与标记 | `hm-ui` 978 项、`hm-browser` 53 项通过。已核对类型样本、WASM 读入器、中英词条与 Clippy。 |
| D63 宿主导出 | 树人新增关联规则后只更新 `cardFamilies.json` 的输入散列。规则与标签校验、自检、桌面宿主导出和比对均通过，时钟差异 0，其他差异 0。 |
| Chrome 与 WASM | `A10-W-18`、`A10-W-20`、`A10-W-22`、`LAYOUT-OVL-STAGE` 均通过。首次检查默认目录使用了旧产物，语言场景未通过。指定新产物目录后 4/4 通过，执行 `stage-tauri` 后从默认目录复跑也为 4/4。语言场景向模拟宿主的两张手牌分别注入双符文和召唤费用，核对中英切换、清空与重建。 |

使用本机已有对局存档和隔离的浏览器。未启动游戏或替换已安装客户端。发布配置构建成功，Trunk 报告两次 JS 压缩警告，`proc-macro-error2 2.0.1` 仍有未来 Rust 兼容性警告。

## 2026-12-26 验证记录

| 范围 | 结果 |
| --- | --- |
| hm-core、hm-data、hm-golden | 2,910 通过，12 项按原配置忽略，黄金基线审计通过 |
| hm-ui、xtask | 分别 977、308 通过，核心与界面 Clippy 通过 |
| D63 | 单独运行宿主导出，实际投影与已登记投影完全一致，时钟差异 0，其他差异 0 |
| 组卡器 | 调试版 WASM 构建通过。隔离 Chrome 的 RR-BUILDER 场景 45 项检查全部通过，含保留备牌、取消覆盖、删除保留编辑内容、整页重载后读回本机草稿 |

浏览器使用真实 WASM 和模拟宿主回包。此轮没有覆盖安装版 WebView 重启、真实对局和实时云端回包。界面构建还报告依赖 `proc-macro-error2 2.0.1` 的未来 Rust 兼容性警告。

## 更新时复核

1. 以每个版本包含 `manifest.json` 和 `Files` 的根目录为 `HM_FIRESTONE_RAW_DIR`。给 `HM_FIRESTONE_PACK_OUT` 指定不同的临时 JSON 输出，省略该变量会直接覆盖随包数据。
2. 从仓库根目录执行 `./scripts/cargo-shared.ps1 test --locked -p hm-data --lib refresh_bundled_firestone_pack_from_raw_dir '--' --ignored`。比较三个内容字段，单独核查带变量的 CDN 地址、对局用传说卡包与统计页时间参数。原始脚本与完整下载不存进仓库。
3. 高亮变更需要核对派生标签、规则夹具、D63 输入指纹并复跑宿主导出。组卡器变更另跑独立 UI 工作区用例和浏览器场景。Trunk 0.21.14 要求 `NO_COLOR` 使用布尔字符串，共享脚本执行 `build-ui` 时会把 `1` 临时转成 `true`，退出时还原。

本机主脚本 SHA-256 为 19.5.15 的 `2ce080a9ff8f9f0002ab724aecbce18dcb26a1b81aad7997a7bacd4180036e56` 和 20.0.12 的 `466d9cf4eedb4b421b6b08b29c36e5d4a33ae247909e6600259eba77b591691a`。中文卡表的散列与旧标签来源见[派生标签表](../crates/hm-data/data/firestone-card-tags.json)。使用范围沿用 [NOTICE](../NOTICE)。
