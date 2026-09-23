# HearthMate 炉石助手

本地运行的《炉石传说》卡组跟踪与对局助手（类 Firestone / HDT），**无需 Overwolf、无订阅、源码可见的自用项目**。
原生支持 **简体中文 / English** 界面与卡牌名。

> A local Hearthstone deck tracker & companion for Windows — no Overwolf launcher, no subscription.
> Native Chinese/English UI and card names. See the English section at the bottom.

## 功能（v0.10，整改中）

- **游戏内悬浮层**：置顶透明窗口显示
  - 我的卡组：逐张剩余数量、法力值宝石（按稀有度着色）、卡牌条图、下一抽概率、已获得/洗入的牌；**已抽走的牌默认灰显留位**（设置项 `overlayShowDrawn`，关闭后整行移除）
  - **抽牌数学**：单张下一抽 + 2/3 张内累计概率（超几何）、按费用段的 top-deck 概率徽章、剩余牌法力曲线迷你图（可折叠）
  - **起手调度助手**：调度阶段在卡组面板顶部逐张列出我方当前手牌（含幸运币），显示留牌率徽章与「建议留 / 建议换 / 均可」建议（数据来自云端统计——默认开启，或你自备的本地 meta 表；内置 `meta-stats.json` 是合成占位样本，默认不参与显示，需在「设置 → 数据 → 演示模式」里显式打开），换牌实时更新，回合开始后自动消失
  - 对手面板：对手职业与 ID、已使用的牌、手牌数、牌库剩余
  - **对手手牌逐张追踪**：每张手牌的入手回合、来源标记（起手 / 抽到 / 生成），被揭示的已知牌高亮显示，并统计调度换牌数；生成的牌悬停可见「由 X 生成」及其可能的牌池；久持手牌（≥4 回合）带琥珀角标。**普通与专家两档都显示**（普通模式只关掉持续物 / 打出顺序 / 发现 / 计数器四块）
  - **我方手牌来源提示**（turn>1）：生成 / 获得的牌标绿边并悬停显示「由 X 生成」，减费 / 加费的牌换色宝石并提示原费用，在手 ≥3 回合与已锻造有标记
  - 回合指示（我的回合/对方回合）、**当前回合秒表（含 75 秒回合预算进度条：最后 20 秒预警、超时拉绳提示）与双方累计思考时间**、对局结果；面板按职业着色
  - 面板可拖动、**可拖拽边缘自由调整大小**、可缩放、可调透明度，支持完全鼠标穿透锁定；**每个功能区块可单独开关、字号可调**；支持**独立面板窗口模式**（双屏玩家把面板拖到第二显示器），独立面板与全屏悬浮层可并存
  - 悬浮层自带工具条：**层内切换卡组**（下一套 / 卡组库弹层）、自绘 tooltip（锁定穿透时按住 Alt 看解释）
  - **跟随炉石窗口**：内存读取上报窗口矩形与 DPI 后，悬浮层按客户区逐像素跟随并在炉石失焦 / 最小化时自动隐藏；内存读取不可用时回落为按显示器工作区铺满；独占全屏会给出「改为无边框窗口」的指引
- **奥秘助手**：对手盖下奥秘后自动列出该职业所有可能的奥秘（**按标准 / 狂野自动过滤卡池**）；你的行动（下随从/施法/攻击英雄或随从等）会按规则表自动排除不可能的奥秘；也可左键手动排除/恢复，右键查看卡牌大图——**普通模式下的贴屏奥秘浮窗同样可交互**，不是只读展示。每个候选标注会被哪类动作检验（随从 / 法术 / 打脸 / 回合结束…），条件型标「?」、日志无法判定的仅手动项标「✋」；可能项置顶、已排除沉底，标题显示「可能 x/y」
- **机制计数器**（54 项；对标 Firestone 81 项计数器实现，收入其中纯日志可得者）：双方独立 Auto/Always/Never，悬停有解释。基础：疲劳、阵亡、已抽、本回合出牌、场攻、法术学派、尸体 / 已耗尸体、挖掘、龙、最大法力、过载、法术 / 元素回合、英雄技能、万灵节、职业牌；卡牌专属：克苏恩、青玉、祈求、碎片、弹跳、岗哨、圣契 / 圣契减费、遗物、深渊诅咒、灌注、星舰 / 零件、奥秘、神圣、法术总数、连击牌、他职业牌、洗入牌库、发现、英雄攻击、元素连击、地标使用、己回合受伤、龙 / 海盗 / 树人 / 土灵进场、树人 / 骷髅 / 野猪阵亡、混乱触须、无界空宇、手牌龙、卡组外牌、本局过载、法术法力。2026-09 新增的 23 项目前只有合成日志夹具验证，待真机复验；对手侧日志不可见的（发现、手牌龙）不提供
- **场上持续物**：双方装备的武器、任务 / 支线任务实时进度（X/Y）、地标
- **墓地面板**：双方阵亡随从 / 被弃 / 被磨的牌分类可折叠查看
- **对手原型识别**：根据对手已打出的牌匹配本地原型库（`data/archetypes.json`，可自行编辑维护），面板显示「疑似：XX」；命中后展示的是该原型的签名牌 seen/unseen 列表（非整副牌库推测），且原型库为静态快照，环境版本更迭后需自行更新，否则可能过时误判。刷新辅助：按 Firestone 公开统计生成草稿并对账的纯逻辑在 `hm-data::archetypes::refresh`（只产草稿与报告，权重/负信号/中文名不自动生成），原 `refresh-archetypes` 命令行入口随 TS 主进程归档、尚未在 Rust 侧重做，目前正式文件由人工维护
- **对手卡组导入**：对局中粘贴对手卡组码（已知套路 / 预组卡组时），悬浮层实时推算其牌库剩余，并在模型可信时显示每张牌的下一抽概率
- **对手牌库知识模型**：不导入卡组码时也按日志累积「已确知在对手牌库里的牌」（洗入 / 被展示 / 复制来源），并追踪**牌库顶 / 底的已知牌**（`ZONE_POSITION`、探底类效果），在对手面板上单列
- **卡牌大图与衍生卡**：悬停或点击悬浮层、主窗口中的任意卡牌行，弹出整卡大图及其衍生物/相关卡。关系数据多源合并：
  - **炉石官网卡牌库 API** 的官方 `childIds`/`parentId` 数据（内置快照 `data/related-cards.json`，覆盖 2400+ 张卡，如 动物伙伴 → 霍弗/雷欧克/米莎）
  - 反向索引：点一张衍生物（如米莎）能看到所有会产生它的卡（动物伙伴、兽群呼唤…）
  - HearthstoneJSON entourage 与 token 命名规则（`母卡id + t` 前缀）兜底
  - 对局动态池：OutFinder 式发现/生成池（含多职业卡、Carrier Whelp 等声明式规则与费用分布）以及 Tess、Mixtape、Sivara/Tidepool Pupil、Fizzle、Macaw 的已观测 Oracle；Fizzle 的快照牌保留原手牌顺序与重复，且每局只冻结首次快照
  - 数据更新：应用内点「刷新卡牌数据」自动同步官网最新关系（写入用户目录，不改内置快照；原 `fetch-related` 更新内置快照的脚本随 TS 主进程归档，尚未在 Rust 侧重做）
  - **卡图磁盘缓存**：按 cardId + 品质 + 语言 + 尺寸落盘到 `%APPDATA%\hearthmate\cards\art\`，渲染层经 `card-art://` 协议读取（命中即本地读，未命中才回源），离线时不再整屏空白
- **卡组自动检测**：排队进入对局时自动从游戏日志识别当前套牌（构筑 / 竞技场 / 地下竞技场都支持），也可手动粘贴卡组码；在收藏界面编辑卡组点「完成」后立即同步为当前卡组；对局结束返回菜单时自动清空上一局的残留状态（剩余/手牌计数、对手数据、奥秘、墓地、计数器），卡组恢复满编显示
- **卡牌品质展示**：金色 ★ / 钻石 ◆ / 异画 ✦ 自动识别——对局中从日志的 PREMIUM 标签学习你实际使用的品质，记入品质档案（`quality.json`，按卡组持久化），之后静态卡组列表也带品质框与标记；悬停弹层显示品质标签，金色卡自动换用官网金色卡图；对手打出的金卡/异画同样标注。说明：卡组码本身不含品质信息，所以每张卡的品质在它首次于对局中露面后被记住
- **卡组库**：保存常用卡组（标签 / 备注），一键设为当前卡组、复制卡组码；战绩按「同名 ∪ 同牌表」聚合，改一两张牌不会让这套卡组的胜率归零
- **组卡器**：按职业 / 费用 / 文本搜索建卡组，可**载入已有卡组码**继续改，标准 / 狂野合法性与张数上限即时校验
- **战绩记录**：模式、双方职业、对手 ID、胜负、回合数、时长，本地保存；按模式 / 职业 / 结果筛选，分职业与对阵职业的胜率图表、**按月趋势图与连胜徽章**；列表按 200 条分页加载；胜率图表 / 摘要与 CSV 导出由主进程在**最近 2000 条活动集**上聚合——超出上限的旧对局滚动追加进归档文件 `matches.archive.jsonl`。筛选栏「更多筛选」里的**「含归档」**勾上之后，分页、摘要与 CSV 一并切到含归档的范围（未勾选时在开关旁显示已归档局数）；**CSV 导出跟随战绩页当前筛选**，与分享图同口径；**每局可展开双方已用牌明细、可写笔记**；再次匹配到同一对手时悬浮层显示**历史交手战绩**；一键数据备份
- **酒馆战棋**：对局内显示各英雄血量 / 护甲 / 酒馆等级 / 名次、下个对手标记；悬停回看**历次交手阵容**（含回合标记）；**随从池浏览器**（按酒馆等级 1-7 分组、种族筛选，剩余份数按各等级共享池份数表结合本局已见扣减估算）；本局**异常 / 饰品 / 已见种族**环境信息；「上次战斗」双方阵容快照与**「查看一局样本」**回放摘要；**英雄选择阶段**列出手牌里的候选英雄并叠云端场均名次 / 前四率；战绩页有战棋专属统计（**场均名次 / 前四率 / 第一率、按英雄表现**），战棋对局按最终名次记录
- **健壮的结算引擎**：换控类效果（精神控制 / 偷手牌 / 换手换库 / 洗进对方牌库）分边正确结算；「先移区后揭示」的日志时序用挂账机制精确处理；裂魂者阿扎莉娜的敌方复制凭创建者标记精确归属并显示「未知牌」行；乐队经理 E.T.C. / 千变机甲的**备牌区**完整展示；神秘访客等卡牌有**动态受影响牌**提示
- **竞技场轮抽记录**：自动记录每次轮抽的英雄与选牌过程（含地下竞技场），按开局卡组码指纹关联对局战绩统计 W-L（时间窗只作兜底）；进行中的轮抽显示**已选计数与法力曲线**、每张已选牌的云端胜率徽章（样本 / 选取率 / 提供样本 / 协同均在行内直出，不藏在 tooltip 里），以及**高胜率选牌参考面板**（当前职业、多职业适配卡与中立卡的云端胜率 Top 30，并明确普通/地下统计模式；对应数据缺失时不跨模式回退）。**开启内存读取（默认开启）后**，选秀期悬浮层直接列出当前这三张候选，带云端胜率徽章、推荐标记、套牌包提示与低样本标记；关闭内存读取或读不到候选时只保留上面的 Top 30 参考榜
- **系统集成**：轮到你时任务栏闪烁提醒、开机自启（安装版；Tauri 只出 msi / nsis，不出便携版，便携版自启不在支持范围，见 docs/REVIEW.md §3.2）、剪贴板卡组码自动识别；配置真实 GitHub 发布仓库后才会启用启动更新检查
  - **托盘**：真图标 + 菜单（显示主窗 / 悬浮层开关 / 锁定穿透 / 退出）；**默认**关闭主窗口时最小化到托盘（`minimizeToTray`，可在设置里关掉改回「点 × 即退出」；托盘建不出来时自动降级为退出），另有启动即最小化（默认关）
  - **全局热键组**：显示隐藏悬浮层、锁定 / 解锁鼠标穿透、逐面板显隐（卡组 / 对手 / 战棋 / 竞技场）、切换到下一套卡组；被其它程序占用时状态页如实提示，不静默失效
  - **出网走宿主的 HTTP 客户端**（认系统代理），另有手动代理设置（`proxyMode` / `proxyUrl`）
  - **可取证**：滚动文件日志、状态页「导出诊断包」（日志 + 脱敏设置 + 环境说明）、崩溃与子进程消亡记录、「从备份恢复」入口（选备份目录回填 userData 后提示重启）
- **墓地机制池**：我方墓地自动统计可复活随从 / 亡语随从 / 鱼人池，复活类卡牌悬停直接显示当前目标池（`poolRules.ts` 表驱动可扩充）
- **卡组分析**：法力曲线、类型分布、合成尘成本、死亡骑士符文需求（卡组库与当前卡组页）
- **战棋战斗模拟**：**Rust 版不提供**（ROADMAP R1：不引入 Node / V8 / QuickJS 运行 Firestone 的 JS 引擎）。`simulate-bg-battle` 恒返回 `unsupported`，悬浮层按既有 fail-close 口径隐藏胜/平/负概率，不伪报；原 Electron 版的模拟接入随 TS 主进程归档在 `archive/electron-ts`
- **主播套件**：OBS 自动录制联动（obs-websocket v5）、Twitch 聊天机器人（`!deck` / `!wr`）、OBS 浏览器源（本地 HTTP 卡组覆盖页）、回合提示音、一键生成战绩分享图（经保存对话框存为 PNG；Tauri 版**不写剪贴板**——剪贴板插件没有写图片的 API，见 docs/REVIEW.md §3.2）
- **本地 meta 数据层**：放入 `meta-stats.json`（社区/自制数据）即可在卡组行显示卡牌胜率与调度期留牌率徽章；只有同时提供样本量与可靠性标记时才生成「留 / 换」建议，否则只展示数值，无数据时自动隐藏。内置 `meta-stats.json` 是合成占位样本，**默认不上屏**，只有打开「设置 → 数据 → 演示模式」才显示
- **云端环境数据（默认开启，可在设置中关闭）**：接入 Firestone 公开统计（数据来源致谢 [Firestone / Zero-to-Heroes](https://github.com/Zero-to-Heroes)）——战棋英雄场均名次/前四率、竞技场卡牌胜率与选率、构筑原型环境胜率；12 小时磁盘缓存，离线自动回落（全部端点回落到过期缓存时状态页如实写「离线缓存，缓存于 …」，不冒充「更新于 …」）。本地原型库标注补丁落后于上游主版本时，状态页给出「原型库待更新」提醒
- **内存读取（默认开启，可在设置中关闭，实验性）**：Rust 只读内存读取（unityspy 算法，`OpenProcess`+`ReadProcessMemory`，不注入、不修改游戏），在应用进程内的独立线程里读取当前场景、竞技场三选一候选等日志拿不到的信息，并上报炉石窗口矩形、DPI 与前台状态——宿主据此实现真跟窗与失焦 / 最小化隐藏（PowerShell 探测已删除）；Mono 偏移表外置（`crates/hm-memory/offsets/`），附着失败时自动降级为纯日志模式并在状态页提示；源码见 [`crates/hm-memory/`](crates/hm-memory/README.md)（同一 crate 另出 `HmReader.exe` 独立二进制，保留给外部工具，应用本体不用）
- **内置卡库快照**：随包附带裁剪过的 zhCN / enUS 卡牌数据（gz），首次启动离线也能出名字与卡图信息；联网后按 HSJSON build 号判定过期再增量更新。标准 / 竞技场卡池由运行期数据派生（轮换当天即生效），派生失败才回落内置常量
- **中英双语**：界面语言与卡牌名**联动切换**（设置里只有一个 `lang`；切换时同时重载 [HearthstoneJSON](https://hearthstonejson.com) 卡牌缓存）
- **外观**：深色 / 浅色 / **跟随系统**三档基底，强调色与背景底图可换，字号与缩放独立可调
- **普通 / 专家两档界面**：普通模式收起持续物 / 打出顺序 / 发现 / 计数器四块并把设置页压成 12 行平铺，专家模式全开；两档之间只差「显示内容」，不藏功能入口
- **数据边界**：核心功能只读取炉石官方输出的日志文件；云统计只拉取公开聚合数据（不上传你的对局）；内存读取只读、不注入、不修改游戏、不自动操作。云统计与内存读取均可在设置中一键关闭，关闭后回到纯日志模式

## 快速开始

> **2026-09-22：宿主换成 Rust / Tauri。** TypeScript 的 Electron 主进程（`src/main/`）连同
> `npm start` / `npm run dist` / electron-builder 打包链一并归档到分支 **`archive/electron-ts`**
> （建于 `dab45be`，代码完整可查），主线上已删除。前端仍是 `src/renderer` + `src/shared`（TS），
> 宿主与业务逻辑在 `crates/`，出包走 `cargo tauri build`。下面的命令是现状口径。

开发/打包要求：Node.js `26.8.1`（`.nvmrc`；`engines` 为 `>=26.8.1`）、npm `11.19.0`、Rust 工具链
（[rustup](https://rustup.rs)；Windows 上用 `x86_64-pc-windows-msvc` 目标）。正式安装包在 Windows
真机上由 `npm run tauri:build` 产出 msi / nsis；内存读取随 `hm-app` 一起编进主程序（`hm-memory` 作 lib），
不再有单独的侧车 exe 要随包分发。外部工具用的 `HmReader.exe` 可在 Linux/macOS 开发机上交叉编译
`x86_64-pc-windows-gnu`（需 mingw-w64，`rustup target add x86_64-pc-windows-gnu`），见下方 `build:sidecar`。

```powershell
npm install

npm test               # 单元测试（递归 .test-dist/test/**/*.test.js；只写 .test-dist/，不碰生产 dist/）
npm run build          # 编 src/shared + src/renderer 到 dist/，末步跑构建自检
npm run stage:tauri    # 把 dist/{renderer,shared} 并成 dist/tauri（tauri.conf.json 的 frontendDist）
npm run tauri:dev      # Tauri 壳开发模式（需先 build + stage:tauri）
npm run tauri:build    # Tauri 壳打包（Windows 上出 msi / nsis）
```

Rust 工作区的其余脚本：

```powershell
npm run rust:test      # cargo test --workspace --all-features
npm run rust:lint      # cargo fmt --check + cargo clippy -D warnings
npm run rust:fixture   # 重新生成契约往返夹具
npm run rust:cross-win # Linux/macOS 上交叉编译 Windows exe（cargo-xwin，只出 exe）
npm run build:sidecar  # 构建外部工具用的 HmReader.exe 并发布不可变产物（HmReader.<hash>.exe + current.json，应用本体不消费）
```

归档前由主进程承担、现已迁到 Rust 侧的几件维护工具（原脚本在 `archive/electron-ts` 上可查）：

| 归档前                                                               | 现在                                                                                                                                                                               |
| -------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `npm run dump-golden`（`src/main/tools/dumpGolden.ts`）              | 金标是 Rust 回归快照：`HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm` 重写 + `node scripts/golden-diff-check.mjs` 核对（ROADMAP R7，见 `fixtures/golden/README.md`） |
| `npm run replay`（`src/main/tools/replay.ts`）                       | `crates/hm-app/tests/replay_e2e.rs` 与 `hm-golden` 的回放                                                                                                                          |
| `npm run build:cards-snapshot`                                       | `hm-data::cards::snapshot`（读写口径同一份）                                                                                                                                       |
| `npm run rule-diff` / `build-rule-fixture`                           | `hm-core::rules::RuleSet::all_rule_card_ids`                                                                                                                                       |
| `npm run fetch-related` / `refresh-archetypes` / `extract-firestone` | 待在 Rust 侧重做（数据模块在 `crates/hm-data`）                                                                                                                                    |
| `npm run perf-baseline`                                              | 待在 Rust 侧重做（战绩存储在 `crates/hm-data`）                                                                                                                                    |

### 质量门禁与 CI

- `npm run lint`（0 error）、`npm run lint:baseline`（各规则 warn 数不得高于 `eslint.config.mjs` 里机器生成的账本；实测下降后用 `npm run lint:baseline:write` 刷新）、`npm run format:check`、`npm test`、`npm run i18n:audit`（文案键缺失 / 占位符不一致即红）、`npm run build`（末步 `scripts/verify-production-build.mjs` 断言两棵源码树 ↔ 产物树一一对应、相对 import 可解析、`dist/main` 不再生成、生产依赖为零、`tauri.conf.json` 的 `bundle.resources` 覆盖 `data/` 与 `locales/` 全部文件）。
- `.github/workflows/ci.yml`：TypeScript 侧的单个 Ubuntu 作业，全分支 push 与 PR 触发，同分支旧运行自动取消，`npm ci --ignore-scripts` 后依次跑上述门禁，末步断言工作区无改动（含未跟踪文件）。
- `.github/workflows/rust.yml`：除纯文档改动（`docs/**`、`*.md`、`archive/**`）外一律触发；Ubuntu 跑 fmt / clippy / test（`--locked`，工具链按 `rust-toolchain.toml` 钉死的版本），Windows 跑测试与 `cargo tauri build`（tauri-cli 精确版本，出 msi + nsis 并上传 artifact）。
- `.github/workflows/windows-verify.yml`：Windows 真机上的单测、前端构建与 `HmReader.exe` 证据产物（手动 / 每周定时 / `v*` 标签）；不替代每次 PR 的 Ubuntu 门禁。
- 本地 pre-push 钩子（不强制）：`git config core.hooksPath scripts/githooks` 启用后每次 push 前跑 lint + lint:baseline + format:check + i18n:audit + typecheck:dts + test；`git push --no-verify` 可跳过一次；`scripts/pre-push.sh` 也可手动运行。
- 测试树：TS 用例统一在 `src/test/`（`tsconfig.test.json` → `.test-dist/test/`），覆盖渲染层、共享层与工具链；主进程业务的用例随 `src/main` 归档到 `archive/electron-ts`。
- 渲染层 DOM 测试：`npm run build:test` 经 `tsconfig.renderer.test.json` 把 `src/renderer/src/**` 编译为可执行 ESM 落到 `.test-dist/renderer/js/`（与生产 `dist/renderer/js` 同构），用例写在 `src/test/renderer*.test.ts`，经 `src/test/fixtures/dom.ts` 的 `withDom()` 起 happy-dom 文档、`importRenderer()` 动态加载产物、`hostBodyHtml()` 取 `index.html` / `overlay.html` 的 `<body>` 片段，对真实 DOM 结果断言；此类用例不得退化为对渲染层源码文本做正则匹配。
- 其它检查：`npm run typecheck:renderer`（干净检出上独立检查渲染层类型——`references` 需要先出 shared 声明，所以裸跑 `tsc -p tsconfig.renderer.json --noEmit` 只在 `npm run build` 之后有效）、`npm run typecheck:dts`（对项目 `.d.ts` 用 `skipLibCheck=false` 检查重复声明；已接入 `npm run build`、CI 与 pre-push，单跑用于快速定位）、`npm run unused-exports`（按 import 图列出零消费与仅测试消费的导出，只统计不改代码）。

### 更新检查源

启动后的 GitHub releases 更新检查默认关闭（仓库私有、无发行版；ROADMAP D3）。要启用，提供 `owner/repo` 形状的仓库名，二选一：

- 构建期常量：`package.json` 的 `hearthmate.updateRepo`（hm-app 编译期 `include_str!` 内嵌，随 `npm run tauri:build` 打进安装包，改后需重编）；
- 运行期覆盖：环境变量 `HEARTHMATE_UPDATE_REPO`（优先于 package.json；填了非法值则明确关闭，不回落）。

两者都为空或不合形状时维持现状：不发网、设置页更新开关呈禁用态。

### 安装包体积说明

`package.json` 已无生产依赖（`scripts/verify-production-build.mjs` 断言；2026-09-22 删除战棋模拟引擎 `@firestone-hs/simulate-bgs-battle`，`@firestone-hs/reference-data` 降为只供测试交叉核对的开发依赖）。运行时是 Tauri 的 WebView + Rust 宿主，`frontendDist` 装配（`scripts/stage-tauri-frontend.mjs`）只收 `dist/{renderer,shared}`，node_modules 不进安装包；随包资源为 `locales/` 与 `data/`（其中两份卡库快照 `cards-snapshot-*.json.gz` 各有 3 MB 上限断言）。WebView2 引导程序随包（`webviewInstallMode = embedBootstrapper`，约 +1.8 MB；没有 WebView2 运行时的机器装包时仍需联网下载运行时本体）。CI 出包后由 `scripts/check-installer-size.mjs` 断言 msi / nsis 各不超过 40 MiB，实际体积打印在 CI 日志里，首批实测后按实际收紧。

### 卸载

从「设置 → 应用」或开始菜单卸载。NSIS 卸载器里勾选「删除应用程序数据」会一并删除 `%APPDATA%\HearthMate`（战绩、卡库 / 卡图缓存、备份、设置与日志）以及 WebView 数据目录；不勾则全部保留，重装后原样可用。MSI 卸载不删用户数据，需要时手动删除上述目录。

首次启动会：

1. 自动探测炉石安装目录（也可在设置中手动指定）
2. 检查并补全 `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 日志开关（**修改后需重启炉石客户端生效**；如果你之前用过 Firestone/HDT，通常已配置好）
3. 下载中/英文卡牌数据库并缓存到 `%APPDATA%\hearthmate\cards\`

## 使用说明

- 悬浮层只在**对局中**自动出现；想先看效果可在「状态」页点击**预览悬浮层**
- 鼠标移到面板上即可交互，按住标题栏**拖动**位置；勾选「锁定悬浮层」后完全穿透、不响应鼠标
- 炉石请使用**窗口化或无边框全屏**运行——独占全屏模式下任何软件的悬浮层都无法显示在游戏上方
- 战绩保存在 `%APPDATA%\hearthmate\matches.json`，设置在 `settings.json`
- 战绩统计、筛选、CSV 导出默认只覆盖**最近 2000 条活动记录**；更早对局在 `matches.archive.jsonl`。战绩页「更多筛选 → 含归档」勾上后，分页、摘要与 CSV 一并改到含归档的范围。分享图与 CSV 都使用当前筛选。
- 「设置 → 数据 → 清除全部战绩」会先弹二次确认，再备份并清空下列文件（任一步失败按 `matches.clear-journal.json` 回滚，不会留下半清空数据）：
  - 活动快照 `matches.json` 与 WAL `matches.json.wal` → `matches.pre-clear-<时间戳>.json`（WAL 同名加 `.wal`）
  - 归档 `matches.archive.jsonl` → `matches.archive.pre-clear-<时间戳>.jsonl`
  - 待落盘 `pending-matches.json`（若存在）→ `pending-matches.pre-clear-<时间戳>.json`；成功后同时丢弃进程内的重试 / 永久失败队列，避免重投或退出时把已清除记录写回
- **手动恢复**（不要只改名一个文件）：
  1. 退出 HearthMate。
  2. 把对应的 `matches.pre-clear-<时间戳>.json`（及同名 `.wal`）、`matches.archive.pre-clear-<时间戳>.jsonl`、`pending-matches.pre-clear-<时间戳>.json`，或仍在的 `.clear-restore-*` 副本，分别改回 `matches.json`、`matches.json.wal`、`matches.archive.jsonl`、`pending-matches.json`。
  3. 若仍有 `matches.clear-journal.json` 且 `phase` 为 `mutating`，保留 restore 副本后重启，程序会按日志回滚；成功后该日志会被删除。
  4. 运行 `npm run verify-restore -- "%APPDATA%\\hearthmate"` 核对 JSON / JSONL 能解析、journal 不处于中断态。
  5. 跨机器拷贝备份时，OBS / Twitch / 浏览器源等本机加密密钥无法解密，需要在新机器上重新填写。
- 程序不再在升级后自动清空任何战绩
- 云统计端点可用 `%APPDATA%\hearthmate\cloud-endpoints.json` 覆盖（逐字段校验：`base` 必须是 https、路径必须相对且保留全部占位符，非法字段回退内置）。**信任边界**：这是本机用户目录下的文件，没有任何 IPC / 网络写入路径，能改它的人已经能改本机一切；因此不做主机白名单，只做格式校验。改成第三方主机意味着把对局切片查询发给该主机，请自行评估

## 冒烟测试覆盖面

没有 `npm run smoke` 脚本；冒烟入口是安装后的可执行文件本身：`hearthmate.exe --smoke [--smoke-result=<绝对路径>]`（`crates/hm-app/src/smoke.rs`）。它在一次性临时 userData 里起主窗，**不**起常驻服务（托盘 / 热键 / 剪贴板 / 进程探测 / 更新检查一律跳过，也不碰 `log.config`），等 15 s 后只判「主窗对象仍在」即写结果文件并退出，覆盖面以 `SMOKE_COVERAGE window=… runtime=skipped` 一行打印。**局限**：白屏也会通过（不等 `renderer-ready`、不查悬浮层），CI 目前也不装包、不跑 smoke——两者都登记为改进计划 EN-06（批 4）。

## 离线回放调试

TypeScript 的 `tools/replay.ts` 随主进程归档到 `archive/electron-ts`。现在的回放面在 Rust 侧：
`crates/hm-app/tests/replay_e2e.rs` 与 `crates/hm-golden` 直接吃 `fixtures/golden/power/**` 里的
日志原件跑整局回放并与金标快照逐字段对拍（`cargo test -p hm-golden`）。要验证一份新日志，把它
按现有 case 的形状放进 `fixtures/golden/power/` 并用 Rust 侧的金标工具录一次。

## 目录结构

```
src/renderer/        主窗口 + 悬浮层界面（原生 TS，无框架；设置页的行由 shared/settingsMeta.SETTING_ROWS 生成）
  src/tauri/api.ts   前端 → Rust 的调用桥（命令名与参数名由 hm-app 的 ipc 测试锁住）
src/shared/          两侧共用的纯函数与类型（口径单源；overlay/ 下按 geometry / counters / bg / pop / fp 分片）
  types.ts           唯一契约：Rust 结构体在 crates/hm-core/src/types.rs，ts_contract 测试比对字段集合
src/test/            TS 门禁用例（渲染层 DOM / 共享层契约 / 工具链形状），编到 .test-dist/test/
crates/              Rust 工作区（见 docs/rust/00-架构与阶段.md）
  hm-core/           日志解析状态机、追踪器、视图模型、规则表
  hm-data/           卡牌库、战绩存储、云统计、竞技场与卡组库
  hm-memory/         只读内存读取（hm-app 进程内调用的 lib + 外部工具用的 bin HmReader，协议 v2，偏移表外置）
  hm-app/            Tauri 宿主：窗口、设置、IPC 命令、悬浮层策略
  hm-golden/         金标回归（fixtures/golden 的整局回放对拍）
data/rules/          外置规则表（奥秘条件 DSL、生成池等）
fixtures/golden/     金标快照与日志原件（Rust 回归基准）
locales/             zh-CN / en-US 界面文案
```

> Electron 主进程时代的 `src/main/`（日志监控、tracker、cards、stats、窗口与打包链）在分支
> `archive/electron-ts` 上完整保留；上面这些 Rust crate 的模块注释里仍写着对应的 `src/main/xxx.ts`
> 出处，按那条线索去归档分支查即可。

## 已知限制

- 收藏/开包跟踪依赖更深的内存数据；本工具不做游戏收藏内存扫描
- 战棋 pro/Duo 模拟缺日志不可见的对手手牌、奥秘、英雄技能内部数值与手牌内增益（技能 / 任务奖励 / 我方手牌 / 饰品 / 附魔的两个 scriptDataNum / 可得的 globalInfo 计数 2026-09 起从日志读取，仅合成夹具验证、待真机复验）；对手技能的「本回合已用」我方日志通常看不到，按未用处理（安全向，双方不对称）；白名单外的异常、已识别但引擎尚不支持的饰品会关闭概率；Duo 不提供仅重摆本地一盘的伪重算
- 断线重连会保留墓地、机制计数、对手手牌来源与已导入的对手卡组等历史状态；极端时序下逐张剩余计数仍可能有少量偏差（总数以实时牌库计数为准）
- 炉石大版本更新偶尔会调整日志格式，届时需要小幅适配

## 免责声明

本工具核心功能只读取炉石官方写出的本地日志文件与公开聚合数据。内存读取默认开启（可在设置中关闭）：通过 `ReadProcessMemory` 只读访问游戏进程，不注入、不写内存、不代替玩家操作。请遵守暴雪服务条款并自行评估、承担使用风险。

---

## English

HearthMate is a local Hearthstone deck tracker for Windows, built with Rust + Tauri (renderer in plain TypeScript). The Electron/TypeScript main process was archived to the `archive/electron-ts` branch on 2026-09-22 and removed from the mainline. It parses the official game log files (`Power.log`, `Decks.log`, `LoadingScreen.log`) — the same mechanism used by HDT and Firestone — with **no Overwolf and no subscription**.

Core features parse local logs only. Cloud stats (Firestone public aggregates; nothing is uploaded) and an experimental read-only memory reader are enabled by default and can be turned off in Settings; the memory reader runs on an in-process thread and uses `ReadProcessMemory` read-only, without injection, memory modification, or automated play, and degrades gracefully to log-only mode when it cannot attach.

- In-game overlay: your deck with live remaining counts, cumulative draw odds and mana curve, opponent's played cards, turn indicator and timers; draggable, resizable, scalable, per-module toggles, click-through lock, detached-window mode for a 2nd monitor
- Opponent hand tracking (turn drawn, origin, revealed cards, created-by hints with possible pools, mulligan count), format-aware secret helper, in-play effects (weapons / quest progress / locations), graveyard panels, mechanic counters, opponent archetype detection (local data-driven)
- Opponent deck-code import with live remaining-cards estimation; card hover preview with related/token cards and golden-quality display
- Automatic deck detection when queueing (Constructed / Arena / Underground Arena), manual deck-code import
- Deck library (tags, notes, per-deck win rate aggregated by name ∪ card list); deck builder with deck-code import; match history with filters, class charts, monthly trends, per-match played-card details and notes, rematch history hint, CSV export (follows the current filters, optionally including the archive) and backup
- Battlegrounds panel (heroes' hp/armor/tier/place, last seen boards, minion pool browser with per-tier remaining estimates) with a local battle simulator powered by the official Firestone engine (win/tie/loss odds, incl. available tribes, enchantments and whitelisted anomalies); Arena draft recording with run stats and cloud pick-rate hints
- QoL: turn taskbar flash, a global hotkey group (show/hide, click-through lock, per-panel toggles, next deck), tray icon and menu, auto-launch, clipboard deck-code detection, rolling file logs and a one-click diagnostics bundle; update checks activate only after a real release repository is configured
- Card art is cached on disk and served to the renderer through a `card-art://` protocol, so repeated renders and offline sessions no longer hit the CDN; the memory-reader window rect drives true window following and focus-loss hiding
- Bilingual UI and card names switch together (one `lang` setting; HearthstoneJSON cache reloads with it)

Requires Node.js `26.8.1` (`.nvmrc`; `engines` is `>=26.8.1`), npm `11.19.0`, and a Rust toolchain (`x86_64-pc-windows-msvc` on Windows; a `x86_64-pc-windows-gnu` cross build with mingw-w64 elsewhere covers the standalone `HmReader.exe` from `crates/hm-memory/`, kept for external tools only). The app itself links `hm-memory` as a library and reads memory on an in-process thread; no sidecar executable ships with the installer. CI is split in two: `.github/workflows/ci.yml` runs lint / format / test / build for the TypeScript side on Ubuntu, and `.github/workflows/rust.yml` runs fmt / clippy / test for `crates/**` plus `cargo tauri build` (msi + nsis) on Windows. `.github/workflows/windows-verify.yml` adds real-machine unit tests, a frontend build and the standalone `HmReader.exe` artifact (manual / weekly / `v*` tags). An optional local pre-push hook is enabled with `git config core.hooksPath scripts/githooks`. Update checks stay off unless `hearthmate.updateRepo` in package.json or the `HEARTHMATE_UPDATE_REPO` env var names an `owner/repo`. `npm install && npm run build && npm run stage:tauri && npm run tauri:dev` runs the app; `npm run tauri:build` produces the Windows installers. Run Hearthstone in windowed/borderless mode so the overlay can appear above it. Match stats and CSV export cover the latest 2000 active records by default; tick "include archived" in the filter bar to widen paging, summaries and CSV to the archive as well. Restore after a clear must put back snapshot, WAL, archive, and pending files together (`npm run verify-restore`).
