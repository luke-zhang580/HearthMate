# HearthMate 炉石助手

本地运行的《炉石传说》卡组跟踪与对局助手（类 Firestone / HDT），**无需 Overwolf、无订阅、源码可见的自用项目**。
原生支持 **简体中文 / English** 界面与卡牌名。

HearthMate 是非官方工具，与暴雪娱乐没有任何关联。代码以 MIT 许可证发布（[LICENSE](LICENSE)），**只覆盖代码**；
卡牌数据与卡图 © Blizzard Entertainment，随包的 Firestone 数据与在线统计接口**未获授权、仅供个人使用**，详见 [NOTICE](NOTICE)。

**用途声明。** HearthMate 是开发者仅供自用的工具：不销售、不传播、不以盈利为目的。下文所列第三方数据、接口与参照来源的使用都限于这一范围；各处写明的「未获授权」「没有开源许可证」等是事实陈述，不因自用而改变。

> A local Hearthstone deck tracker & companion for Windows — no Overwolf launcher, no subscription.
> Native Chinese/English UI and card names. See the [English section](#english) at the bottom.

- 装好就用：[用户指南](#用户指南)（系统要求、安装提示、首次启动、数据目录、网络与隐私、卸载）
- 从源码构建：[开发](#开发)

## 功能

- **游戏内悬浮层**：置顶透明窗口显示
  - 我的卡组：逐张剩余数量、法力值宝石（按稀有度着色）、卡牌条图、下一抽概率、已获得/洗入的牌；**已抽走的牌默认灰显留位**（设置项 `overlayShowDrawn`，关闭后整行移除）
  - **抽牌数学**：卡组行内显示单张下一抽概率，悬停给出 2 / 3 张内累计（超几何，设置项 `overlayDrawOdds`）；牌库被整副变形或送进虚空后，本局暂停显示逐张剩余与概率，面板给出提示
  - **起手调度助手**：调度阶段在游戏里待换的每张手牌上直接贴出留牌率徽章与「建议留 / 建议换 / 均可」建议，幸运币不算，整排位置可拖动校准（数据来自云端统计——默认开启，或你自备的本地 meta 表；内置 `meta-stats.json` 是合成占位样本，默认不参与显示，需在「设置 → 数据 → 演示模式」里显式打开），换牌实时更新，回合开始后自动消失
  - 对手面板：对手职业与 ID、已使用的牌、手牌数、牌库剩余
  - **对手手牌逐张追踪**：每张手牌的入手回合、来源标记（起手 / 抽到 / 生成），被揭示的已知牌高亮显示，并统计调度换牌数；来源已确认时，生成牌的悬停提示可显示「由 X 生成」；只有规则与当前上下文允许时才列候选池。隐藏牌的身份仍不公开，部分来源仅显示来源卡而不提供候选池；久持手牌（≥4 回合）带琥珀角标。**普通与专家两档都显示**
  - 回合指示（我的回合/对方回合）、**当前回合秒表（含 75 秒回合预算进度条：最后 20 秒预警、超时拉绳提示）与双方累计思考时间**、对局结果；面板按职业着色
  - 面板可拖动、**拖右下角把手调整大小**、随客户区高度自动缩放（另可调「悬浮层缩放」倍率，最大 1.4×）、可调透明度（面板底低于 .7 时文字自动加一圈光晕），支持鼠标穿透锁定（出厂默认锁定，锁定时标题行常驻小锁图标）；**每个功能区块可单独开关、字号可调**；支持**独立面板窗口模式**（双屏玩家把面板放到第二显示器）：按对局模式分窗——构筑出「我方卡组 / 对手」两扇、战棋一扇、竞技场选秀一扇；开着时游戏画面上不再重复画这几块面板，留牌 / 选秀评分与对手手牌标记照常贴在游戏上；奥秘候选改在「对手」独立窗里（独立面板窗口只在专家模式可开，专家模式的奥秘本就在对手面板里，不画贴屏奥秘浮窗）。从旧版本升级的，在设置里点一次「重置悬浮层布局」，对手面板改用新的自动宽度
  - 悬浮层自带工具条：**层内切换卡组**（下一套 / 卡组库弹层）、自绘 tooltip。锁定穿透后游戏照常可点；**按住 Alt 把指针移到面板上即可临时交互**（悬停看说明、滚动列表、手动排除奥秘候选），松开恢复穿透；锁上的那一刻，展开的候选池浮窗、图例与工具弹层会一并收起
  - **跟随炉石窗口**：宿主用 Win32 窗口 API（`EnumWindows` / `GetClientRect` / `GetForegroundWindow`）找到炉石窗口，悬浮层按客户区逐像素跟随并在炉石失焦 / 最小化时自动隐藏；**与内存读取开关无关**（D-19：跟窗与内存读取解耦，关掉内存读取照常跟窗、失焦隐藏）；找不到炉石窗口时按显示器工作区铺满；独占全屏会给出「改为无边框窗口」的指引
- **奥秘助手**：对手盖下奥秘后自动列出该职业所有可能的奥秘（**按标准 / 狂野自动过滤卡池**）；你的行动（下随从/施法/攻击英雄或随从等）会按规则表自动排除不可能的奥秘；也可左键手动排除/恢复——**普通模式下的贴屏奥秘浮窗同样可交互**，不是只读展示。每个候选标注会被哪类动作检验（随从 / 法术 / 打脸 / 回合结束…），条件型另带「条件」小签，日志无法判定的仅手动项只显示一枚撤销图标；可能项置顶、已排除沉底，标题显示「剩余 x/y」
- **机制计数器**（89 项；参照 Firestone 的计数器（19.3.2 安装包为构筑 121 种、战棋 29 种）收入纯日志可得的那部分，2026-11 起按 HDT 补齐缺口）：双方独立 Auto/Always/Never，悬停有解释。自动档结合本局模式的可用卡池过滤；该侧实际公开出现相关牌后解除这层模式限制，原有协同与历史可知性条件仍生效，「总是 / 从不」不受这层门控影响。基础：疲劳、阵亡、已抽、本回合出牌、场攻、法术学派、尸体 / 已耗尸体、挖掘、龙、最大法力、过载、法术 / 元素回合、英雄技能、万灵节、职业牌；卡牌专属：克苏恩、青玉、祈求、碎片、弹跳、岗哨、圣契 / 圣契减费、遗物、深渊诅咒、灌注、星舰 / 零件、奥秘施放 / 触发（触发 2026-11 新增）、神圣、法术总数、连击牌、他职业牌、洗入牌库、发现、英雄攻击、元素连击、地标使用、己回合受伤、龙 / 海盗 / 树人 / 土灵进场、树人 / 骷髅 / 野猪阵亡、混乱触须、无界空宇、手牌龙、卡组外牌、本局过载、法术法力、兆示、延系、拉法姆、克苏恩技能、亡语召唤、随从法力（2026-10 新增）、全场阵亡、鲜血符文、虚空灵魂、被绑的大法师、伊森德雷、大法术、星灵法术、死亡之翼减费、友方攻击、野兽进场、葛拉卡增益、基尔加丹、对角色施法、治疗量、星界自动机、青玉展品、新兵增益、星灵减费、阿沙隆的进化、魔网、小行星伤害（2026-11 新增）、本回合连击牌、对面英雄本回合受击、弃牌数、邪能法术、雷弗拉尔、动物伙伴（2026-11 第十二轮新增）、2 费打出（按日志观测到的实际支付计数）。2026-09 新增的 26 项目前只有合成日志夹具验证，待真机复验；对手侧日志不可见的（发现、手牌龙）不提供
- **场上持续物与玩家效果**：双方装备的武器、任务 / 支线任务实时进度（X/Y）、地标；持续法术（原牌在场期间单独显示，与它产生的附魔分开）；167 条玩家效果规则（永久 / 条件 / 临时 / 学派份数；按作用方显示份数，有已观测脚本进度时显示相应进度，不按经过的回合数推算剩余回合）
- **墓地面板**：双方阵亡随从 / 被弃 / 被磨的牌分类可折叠查看
- **对手原型识别**：根据对手已打出的牌匹配本地原型库（`data/archetypes.json`，可自行编辑维护），只给确定结论：同职业只有一个原型过门槛、对手打出过它的特征牌且没打出排除牌时，面板才叫出原型名；只有一种例外：某个原型命中了权重 ≥ 3 的决定性牌（例如任务卡）时，可以压过同时过门槛、但没有命中决定性牌的其它原型（ROADMAP §4 D21 第 3 项）。叫出后结论一旦有变就撤下，本局不再叫任何名字。当前补丁未知时按随包原型库照常判断，已知补丁与原型库主版本不一致时不判。叫出原型后「牌库（推算）」逐张给出概率（原型核心牌先验 + 本机同原型对局里对手的出牌频率）。构筑 PvP（只认标准赛制）结算时按同一口径把原型写进战绩（`oppArchetype`；局末叫不出或撤下过就不写）；旧战绩在升级后按现行口径一次性重判，判不出的旧标签改为「未识别」，重判前先写一份标准备份包（`…-pre-archetype-rejudge`，留着重判前的原文件；从备份恢复战绩后，恢复回来的记录同样会按现行口径重判，所以它不能用来撤销重判）；战绩页「原型对阵」按「对手原型 × 我的卡组」出胜负矩阵。原型库依据 Firestone 公开统计生成、人工维护（授权状态见 [NOTICE](NOTICE)）；战绩页「刷新原型库」在云统计开启时对照云端生成草稿与差异报告，确认后才写入用户目录的 `archetypes.json`（可「恢复原型库」撤销；云统计关着时不发请求）
- **对手卡组导入**：对局中粘贴对手卡组码（已知套路 / 预组卡组时），悬浮层实时推算其逐张剩余与下一抽概率；对手牌库与导入的卡组对不上（例如整副变形）时两者都暂停显示，面板给出提示
- **对手牌库知识模型**：不导入卡组码时也按日志累积「已确知在对手牌库里的牌」（洗入 / 被展示 / 复制来源），并追踪**牌库顶 / 底的已知牌**（`ZONE_POSITION`、探底类效果），在对手面板上单列
- **协同高亮**：新增协同规则标出我方已显示的相关牌，遵循每个分支的手牌 / 牌库 / 战场范围并按精确卡号匹配；此规则通道不会因为对手有同名牌就一并描边。身份或规则所需事实未知时不猜；原有相关牌与动态候选池联动按各自口径保留，可与协同高亮并存。早期 D63 冻结版登记 688 张（原始提取范围 721 张），随后续补录现行规则表已覆盖 **927 条规则**（904 显式 + 23 `sharedWith`，共 1,065 个分支），原始差额与补录依据见 [D63](docs/card-support-questions.md#d63)。
- **卡牌详情、衍生卡与动态池**：悬停悬浮层卡牌行或点击对手已使用行时，提供协同高亮描边与双栏关联卡池浮窗（左侧来源卡立绘预览 + 右侧衍生/候选卡图网格，悬浮层通过 `#hm-pool-tooltip` / `#hm-played-pool` 展示；早期双窗独立整卡大图弹窗 `#card-pop` / `card_zoom` 已退役）。关系数据多源合并：
  - **炉石官网卡牌库**的 `childIds`/`parentId` 数据（内置快照 `data/related-cards.json`，覆盖 2400+ 张卡，如 动物伙伴 → 霍弗/雷欧克/米莎）
  - 反向索引：点一张衍生物（如米莎）能看到所有会产生它的卡（动物伙伴、兽群呼唤…）
  - HearthstoneJSON entourage 与 token 命名规则（`母卡id + t` 前缀）兜底
  - 对局动态池：OutFinder 式发现/生成池（含多职业卡、Carrier Whelp 等声明式规则与费用分布）以及 Tess / Contraband Stash、Mixtape、Sivara / Tidepool Pupil / Hedra the Heretic / Mantle Shaper、Fizzle（含 Fizzle's Snapshot）、Brilliant Macaw 共 10 张牌的已观测 Oracle（`data/rules/oracles.json`）；Fizzle 的快照牌保留原手牌顺序与重复，且每局只冻结首次快照
  - **拼装（Assemble）**：拼装组件按实际半段分别显示两半文案和各自的候选池，成品与可选组件分开；候选按 Firestone 公开的拼装观测统计给出（随包快照，构筑 / 竞技场 / 乱斗分开、按玩家职业切片）：只列统计里出现过的牌、按出现局数排序，这张牌没有统计时按卡面条件列出，职业还没识别时先不显示；开启内存读取时读取我方拼装界面上实际给出的候选（这部分尚未经炉石实战验收）
  - **候选池分支**：同一张牌有多个条件分支时逐个列出，费用 / 学派 / 种族等条件只说明适用范围、不代表已满足；依赖场面、手牌、牌库或玩家状态、此刻还定不下来的池不显示，只列确定的候选；覆盖过去系列池，以及古神 / 泰坦 / 巨型等官方生成限制
  - **牌库条件**：「如果你的牌库里没有 X」这类牌（没有重复、没有中立牌、没有某种费用的牌等）在详情里另列「让条件不成立的牌」，即你牌库里会让条件不成立的那几张，一张都没有时写「条件已满足」；乐坛灾星玛加萨列出「抽到后会留在手里的牌」，克洛诺戈尔分「你抽到 / 对手抽走」两组。只看己方牌库，牌库内容拿不准时整块不显示
  - **拿不准就不显示**：无法从日志或权威资料确定的规则不猜测，内部按未知处理，界面不显示依赖它的候选、数量或状态；游戏里身份隐藏的牌画成背面朝上的牌，不配说明文字
  - **“每局一次”**：带“每局一次”的牌只在效果真正触发后才算用掉（从手牌打出或施放完成且没被反制；被拉上场、召唤、复制上场都不算），用掉后不再列它的候选与关联
  - 数据更新：应用内点「刷新卡牌数据」自动同步官网最新关系（写入用户目录，不改内置快照）。维护随包快照可用 `cargo xtask-gen build-related-snapshot --pages <分页响应目录> [--out <文件>]`，它读取已保存的官网分页 JSON 并离线生成关系数据；独立的在线抓取 CLI 尚未补回。
  - **卡图磁盘缓存**：按 cardId + 品质 + 语言 + 尺寸落盘到 `%APPDATA%\HearthMate\cards\art\`，渲染层经 `card-art://` 协议读取（命中即本地读，未命中才回源），离线时不再整屏空白
- **卡组自动检测**：排队进入对局时自动从游戏日志识别当前套牌（构筑 / 竞技场 / 地下竞技场都支持），也可手动粘贴卡组码；在收藏界面编辑卡组点「完成」后立即同步为当前卡组；对局结束返回菜单时自动清空上一局的残留状态（剩余/手牌计数、对手数据、奥秘、墓地、计数器），卡组恢复满编显示
- **卡牌品质展示**：金色 ★ / 钻石 ◆ / 异画 ✦ 自动识别——对局中从日志的 PREMIUM 标签学习你实际使用的品质，记入品质档案（`quality.json`，按卡牌记、跨卡组通用：同一张卡在不同卡组里放了不同版本时，按见过的最高品质显示），之后静态卡组列表也带品质框与标记；悬停弹层显示品质标签，金色卡自动换用官网金色卡图；对手打出的金卡/异画同样标注。说明：卡组码本身不含品质信息，所以每张卡的品质在它首次于对局中露面后被记住
- **卡组库**：「我的卡组 / 组卡器 / 环境卡组」三个页签。保存常用卡组（标签 / 备注），行内显示胜率条与迷你费用曲线，一键设为当前卡组、复制卡组码；战绩按「同名 ∪ 同牌表」聚合，改一两张牌不会让这套卡组的胜率归零；「环境卡组」在云统计开启时从 Firestone 拉取当前环境的高场次卡组（专家模式）
- **组卡器**（卡组库的页签）：按职业 / 费用 / 文本搜索建卡组，可**载入已有卡组码**继续改，标准 / 狂野合法性与张数上限即时校验（专家模式）
- **战绩记录**：模式、双方职业、对手 ID、胜负、回合数、时长，本地保存；战绩页分「对局 / 统计 / 战棋」三个视图；按模式 / 职业 / 结果筛选，分职业与对阵职业的胜率图表、**按月趋势图与连胜徽章**；列表按 200 条分页加载、每次渲染 50 行；胜率图表 / 摘要与 CSV 导出在**最近 2000 条活动集**上聚合——超出上限的旧对局滚动追加进归档文件 `matches.archive.jsonl`。筛选栏「更多筛选」里的**「含归档」**勾上之后，分页、摘要与 CSV 一并切到含归档的范围（未勾选时在开关旁显示已归档局数）；**CSV 导出跟随战绩页当前筛选**，与分享图同口径；**每局可展开双方已用牌明细、可写笔记**；开着「保存对局回放」（默认开）时每局另存一份日志片段，明细里点「场面复盘（日志重放）」可逐回合看双方生命、手牌、牌库、法力、场面与本回合打出（战棋按轮看生命、酒馆等级、名次与阵容），另有文字战报，也能导出回放 JSON；再次匹配到同一对手时悬浮层显示**历史交手战绩**；设置页「数据与备份」可一键备份（战绩、设置与回放片段）
- **酒馆战棋**：对局内显示各英雄血量 / 护甲 / 酒馆等级 / 名次、下个对手标记；悬停回看**历次交手阵容**（含回合标记）；**随从池浏览器**（按酒馆等级 1-7 分组、种族筛选，每张显示该等级的总份数与我方占用「共 k · 我方 m」，不推算对手拿走的份数）；本局**饰品 / 已见种族**等环境信息；「上次战斗」双方阵容快照；**英雄选择阶段**列出手牌里的候选英雄并叠云端场均名次 / 前四率；战绩页「战棋」视图有战棋专属统计（**场均名次 / 前四率 / 第一率、按英雄表现**），战棋对局按最终名次记录。**不提供战棋战斗模拟**（胜 / 平 / 负概率），见下
- **健壮的结算引擎**：换控类效果（精神控制 / 偷手牌 / 换手换库 / 洗进对方牌库）分边正确结算；「先移区后揭示」的日志时序用挂账机制精确处理；裂魂者阿扎莉娜的敌方复制凭创建者标记精确归属，身份隐藏时画成背面朝上的牌；乐队经理 E.T.C. / 千变机甲的**备牌区**完整展示；神秘访客等卡牌有**动态受影响牌**提示
- **竞技场轮抽记录**：自动记录每次轮抽的英雄与选牌过程（含地下竞技场），按开局卡组码指纹关联对局战绩统计 W-L（时间窗只作兜底）；进行中的轮抽显示**已选计数与法力曲线**、每张已选牌的云端胜率徽章（样本 / 选取率 / 提供样本 / 协同均在行内直出，不藏在 tooltip 里），以及**高胜率选牌参考面板**（当前职业、多职业适配卡与中立卡的云端胜率 Top 30，并明确普通/地下统计模式；对应数据缺失时不跨模式回退）。**开启内存读取（默认开启）后**，选秀期悬浮层直接列出当前这三张候选，带云端胜率徽章、推荐标记与套牌包提示（样本少也照常显示数值，不另加标记）；关闭内存读取或读不到候选时只在主窗竞技场页保留上面的 Top 30 参考榜。竞技场对局中，对手打出某个传说组的面卡时提示整组（组表只用本机本赛季选秀时读到的组）
- **系统集成**：轮到你时任务栏闪烁提醒、开机自启（安装版；Tauri 只出 msi / nsis，不出便携版）、剪贴板卡组码自动识别；配置了真实的 GitHub 发布仓库、并在设置里打开「启动时检查更新」（出厂关闭）后才做启动更新检查
  - **托盘**：真图标 + 菜单（显示主窗 / 悬浮层开关 / 锁定穿透 / 退出）；**默认**关闭主窗口时最小化到托盘（`minimizeToTray`，可在设置里关掉改回「点 × 即退出」；托盘建不出来时自动降级为退出），另有启动即最小化（默认关）
  - **全局热键组**：显示隐藏悬浮层（它是整层开关，不是锁定键）、锁定 / 解锁鼠标穿透、逐面板显隐（卡组 / 对手 / 战棋 / 竞技场）、切换到下一套卡组；**出厂不预设任何组合键**，需要在设置页自行绑定（已存的热键设置原样保留，包括早期版本默认的 Alt+H）；两个热键设成同一组合时首页「系统状态」与设置页都会指出重复，系统拒绝注册（例如已被其它程序占用）时首页提示「注册失败」，两者分开提示
  - **出网走宿主的 HTTP 客户端**（「跟随系统」在 Windows 上认 PAC 自动配置脚本与「自动检测设置」（WPAD，经 WinHTTP 按请求地址取代理），都不可用时回落系统设置里的固定代理服务器；设了 `HTTP(S)_PROXY` 环境变量时以它为准），另有手动代理设置（`proxyMode` / `proxyUrl`）；诊断包的 `environment.txt` 记这次走的是哪条路（`proxyRoute`）
  - **可取证**：滚动文件日志、首页「快捷操作」里的「导出诊断包」（日志 + 脱敏设置 + 环境说明）、崩溃与常驻线程重启记录（首页「系统状态」里的「追踪线程已重启 N 次」）、「从备份恢复」入口（选备份目录回填 userData 后自动重启完成恢复）
- **墓地机制池**：我方墓地自动统计可复活随从 / 亡语随从 / 鱼人池，复活类卡牌悬停直接显示当前目标池（`data/rules/poolRules.json` 表驱动可扩充）
- **卡组分析**：法力曲线、类型分布、合成尘成本、死亡骑士符文需求（卡组库与当前卡组页）
- **战棋战斗模拟：不提供战棋战斗模拟**（ROADMAP R1：不引入 Node / V8 / QuickJS 运行 Firestone 的 JS 引擎）。悬浮层「上次战斗」只回看双方阵容，不显示胜/平/负概率，也没有「胜率估算」开关（D-5 删除了模拟契约、`showBgSim` 设置与 `simulate-bg-battle` 命令）；原 Electron 版的模拟接入随 TS 主进程留在 `dab45be` 及之前的提交里（`git show <提交>:<路径>` 可取）
- **主播套件**：OBS 自动录制联动（obs-websocket v5）、Twitch 聊天机器人（`!deck` / `!wr`）、OBS 浏览器源（本地 HTTP 卡组覆盖页）、回合提示音、一键生成战绩分享图（经保存对话框存为 PNG，存盘后同时复制到剪贴板）、主播模式（在游戏画面的对手名字上盖不透明贴片，可拖动微调，默认只遮对局开始后 20 秒、可改为整局常驻；战棋另遮左侧排行榜名字；战绩与对手面板同步隐去对手名）
- **本地 meta 数据层**：放入 `meta-stats.json`（社区/自制数据）即可在卡组行显示卡牌胜率与调度期留牌率徽章；只有同时提供样本量与可靠性标记时才生成「留 / 换」建议，否则只展示数值，无数据时自动隐藏。内置 `meta-stats.json` 是合成占位样本，**默认不上屏**，只有打开「设置 → 数据 → 演示模式」才显示
- **云端环境数据（默认开启，可在设置中关闭）**：接入 Firestone（Zero to Heroes）公开统计——战棋英雄场均名次/前四率、竞技场卡牌胜率与选率、构筑原型环境胜率；12 小时磁盘缓存，离线自动回落（全部端点回落到过期缓存时首页「系统状态」如实写「离线缓存，缓存于 …」，不冒充「更新于 …」）。本地原型库标注补丁落后于上游主版本时，首页「系统状态」给出「原型库待更新」提醒。**这些数据与接口的使用未获 Firestone 授权、仅供个人使用**（[NOTICE](NOTICE)）；应用里这类授权说明只放在首启引导、设置里的信息按钮与「关于」，功能界面只保留来源标注（ROADMAP §4 D18 第 8 项）
- **内存读取（默认开启，可在设置中关闭）**：Rust 只读内存读取（unityspy 算法，`OpenProcess`+`ReadProcessMemory`，不注入、不修改游戏），在应用进程内的独立线程里读取当前场景、段位、竞技场三选一候选、拼装界面上实际给出的候选（出现拼装界面时切到 200 ms 热态采样，这部分尚未经炉石实战验收）等日志拿不到的信息（跟窗与失焦 / 最小化隐藏不依赖它，走 Win32 窗口 API，D-19）；Mono 偏移表在**编译期内嵌**（`crates/hm-memory/offsets/`），应用本体没有运行期覆盖文件（外部工具 `HmReader.exe` 可用 `--offsets` 整表覆盖），游戏升级 Unity 后要随新版本修复；附着失败时自动降级为纯日志模式并在首页「系统状态」提示；源码见 [`crates/hm-memory/`](crates/hm-memory/README.md)（同一 crate 另出 `HmReader.exe` 独立二进制，保留给外部工具，应用本体不用）
- **内置卡库快照**：随包附带裁剪过的 zhCN / enUS 卡牌数据（gz），首次启动离线也能出名字与卡图信息；联网后按 HSJSON build 号判定过期，过期即**整份重新下载当前界面语言**的卡库（2026-09 实测 zhCN 约 10 MB，压缩传输约 2 MB）。启动时与手动「刷新卡牌数据」时会检查 build；运行中若观测到游戏客户端 build 高于卡库，也会节流检查并在数据源更新后下载。标准卡池由运行期数据派生；竞技场发现池及缓存必须与官方赛季名单完全一致才可采用，否则使用内置的官方轮换名单（轮换时需维护）
- **中英双语**：界面语言与卡牌名**联动切换**（设置里只有一个 `lang`；切换时同时重载 [HearthstoneJSON](https://hearthstonejson.com) 卡牌缓存）
- **外观**：深色 / 浅色 / **跟随系统**三档基底，强调色与背景底图可换，字号与缩放独立可调
- **普通 / 专家两档界面**：普通模式收起持续物 / 打出顺序 / 发现 / 计数器四块，侧栏只留首页 / 卡组 / 战绩 / 设置四页（有过竞技场活动后多出竞技场页），并把设置页压成十几行平铺（含锁定悬浮层、云统计与内存读取开关），专家模式全开。两档**不只差显示内容**：卡组库 / 组卡器页、计数器逐项设置、主播工具、皮肤自定义、热键组与安装目录等设置只在专家模式露出（悬浮层「打开卡组库」这类深链会就地临时露出）；设置页搜索会提示「另有 N 项设置在专家模式下」；设置分组导航显示「已改 n」
- **数据边界**：核心功能只读取炉石官方输出的日志文件；云统计只拉取公开聚合数据（不上传你的对局）；内存读取只读、不注入、不修改游戏、不自动操作。云统计与内存读取在两档设置页里都有开关，一键关闭，关闭后回到纯日志模式；读内存可能触及暴雪最终用户许可协议中关于数据挖掘的条款，首启引导里会说明，是否开启由你决定；卡库更新、卡图下载、官网卡牌库与战棋排行榜这几类请求没有单独开关（完整清单见 [网络访问与隐私](#网络访问与隐私)）

## 用户指南

### 系统要求

- **Windows 10 / 11，64 位**（只提供 x64 安装包；游戏客户端自 36.0 起也只有 64 位）。
- **Microsoft Edge WebView2 运行时**：Windows 11 自带，多数 Windows 10 已随 Edge 装好。缺少时安装器会联网安装它；
  **离线 / 内网机器**请先手动装好 WebView2（微软提供 Evergreen Standalone 离线安装包），否则装完起不来（启动失败框会提示）。
- 炉石请用**窗口化或无边框全屏**运行——独占全屏模式下任何软件的悬浮层都显示不到游戏上方。

### 安装：SmartScreen 与安全软件

- 安装包有 msi 与 nsis 两种，功能相同；nsis 可选「仅当前用户 / 所有用户」。
- 安装包**没有代码签名**，Windows SmartScreen 会弹「Windows 已保护你的电脑」：点「更多信息」→「仍要运行」。
  如果发布说明附了 `SHA256SUMS`，可以先比对哈希（PowerShell：`Get-FileHash .\HearthMate_*.exe`），它只能证明下载没损坏，不能替代签名。
- **安全软件**（360、腾讯电脑管家、火绒等）可能拦截或隔离：HearthMate 会读取另一个进程（炉石）的内存、注册全局热键、
  修改 `log.config` 与炉石安装目录里的 `client.config`，未签名程序做这些事容易被判可疑。处理办法：把安装目录加入信任 / 白名单；或者在设置里关掉「内存读取」，
  只用日志功能（竞技场三选一候选、段位 / 战棋分与游戏画面里的悬停读牌会随之不可用；悬浮层可见卡牌行的协同高亮仍可用；跟窗与失焦隐藏走 Win32 窗口 API，不受影响）。
- 战网（Battle.net）若以管理员身份运行，炉石也是管理员权限，HearthMate 需要**同样以管理员身份运行**才能读到它的进程。

### 首次启动

首页顶部有「四步开始」引导（完成前一直置顶）：

1. **炉石安装目录**：自动探测（Battle.net 的 product.db、常见路径、炉石运行中时的进程映像路径）；找不到时在设置里手动指定。
2. **日志配置**：检查并补全 `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 里的 `[Power]` `[Decks]` `[LoadingScreen]` `[Arena]` `[Net]` 五段（其中 `[Net]` 用于捕获收藏界面删除卡组事件）。
   **写入后必须重启炉石客户端才生效**——炉石只在启动时读这个文件；用过 Firestone / HDT 的话通常已经配置好。
   另外会把炉石安装目录里 `client.config` 的 `[Log]` 节 `FileSizeLimit.Int` 设为 `-1`（日志大小不限，与 HDT / Firestone 相同，其余内容不动），否则单个日志超过约 10 MB 会被游戏截断；安装目录写不进时不提权，首页「系统状态」的「对局」组出现「日志大小上限」一行，悬停给出手动做法。
   写入时炉石已在运行、又没重启，第一局不会被记录；引导会按炉石进程的启动时间判断是否已重启（取不到启动时间时退回按进程号判断），请真的重启一次。
3. **卡牌数据库**：下载当前界面语言的卡库并缓存到 `%APPDATA%\HearthMate\cards\`（下载失败时先用随包快照）。
4. **界面模式**：选普通（缺省）或专家，之后随时可在设置里切换。

### 日常使用

- 在对局中、处于游戏场景或竞技场选秀时，悬浮层在满足跟窗与显示设置等条件后自动出现。
- 未锁定时鼠标移到面板上即可交互，按住标题栏**拖动**位置；勾选「锁定悬浮层」（设置页或托盘菜单；出厂默认锁定）后鼠标穿透、游戏照常可点，
  面板标题行出现小锁图标；锁定时**按住 Alt** 把指针移到面板上可临时交互，松开即恢复。解锁在托盘菜单或设置里。**显示 / 隐藏整个悬浮层的热键**（会记住状态）不是锁定键；出厂不预设这个组合键，需要在设置页自行绑定；已存的热键设置（包括早期版本默认的 Alt+H）原样保留。
- 战绩统计、筛选、CSV 导出默认只覆盖**最近 2000 条活动记录**；更早对局在 `matches.archive.jsonl`。战绩页「更多筛选 → 含归档」勾上后，分页、摘要与 CSV 一并改到含归档的范围。分享图与 CSV 都使用当前筛选。
- 程序不会在升级后自动清空战绩。Electron 旧版留下的旧格式 `arena.json` / `quality.json` 读不懂时会改名或复制成 `.corrupt-<ts>` 留底，首页「系统状态」报存储损坏，竞技场与品质数据从空开始。设置文件同理：版本不对或读不懂的 `settings.json` 改名成 `settings.json.corrupt-<ts>` 留底，按出厂值运行；Electron 旧版加密保存的 OBS 密码与 Twitch OAuth 令牌读不出来，需要重填一次。

### 常见问题

- **悬浮层不出现**：依次看 ① 是否在对局中、处于游戏场景或竞技场选秀；② 炉石是否独占全屏（首页「系统状态」的「游戏窗口」行会提示，改无边框）；
  ③ 改过 `log.config` 后是否重启过炉石；④ 是否用「切换悬浮层全局热键」（若已绑定）把整层关了（再按一次，或在设置里打开「启用游戏内悬浮层」；全新安装出厂未绑定该热键）；
  ⑤ 首页有没有报错：出错时页首出现结论条（「共 N 项错误 · …」），「系统状态」里出问题的那组会自动展开。
- **记牌不动 / 没有战绩**：多半是 `log.config` 生效前开的这局（重启炉石），或炉石大版本更新调整了日志格式（等新版本）。
- **竞技场选秀时悬浮层什么都没有**：内存读取没附着上（权限不够、偏移表不匹配新客户端、安全软件拦截）。主窗「竞技场」页仍有 Top 30 参考榜。
- **中文安装目录**：国服常见的 `D:\游戏\Hearthstone` 这类路径，自动探测一般能找到（`product.db` 路径按 UTF-8 解析，炉石在运行时还会用进程映像路径兜底）；仍失败时请在设置里手动指定到含 `Hearthstone.exe` 的那一层目录。

### 数据目录

| 位置                                             | 内容                                                                                                                                                                                         |
| --- | --- |
| `%APPDATA%\HearthMate\`                          | 用户数据根目录：`settings.json`、战绩 `matches.json`（+ `.wal`、归档 `matches.archive.jsonl`、`pending-matches.json`）、竞技场 `arena.json`、卡组库 `decks.json`、品质档案 `quality.json` 等 |
| `%APPDATA%\HearthMate\cards\`                    | 卡库缓存（每种语言一份）、衍生关系与 Firestone 包的用户副本；`cards\art\` 是卡图缓存（可随时删，会重新下载）                                                                                 |
| `%APPDATA%\HearthMate\cloud-cache\`              | 云统计 12 小时缓存                                                                                                                                                                           |
| `%APPDATA%\HearthMate\logs\`                     | 滚动运行日志（导出诊断包时脱敏后打包）                                                                                                                                                       |
| `%APPDATA%\HearthMate\backups\`                  | 「备份数据」写出的备份目录                                                                                                                                                                   |
| `%APPDATA%\HearthMate\replays\`                  | 对局回放片段（每局一份压缩的 `Power.log` 片段，供战绩页逐回合复盘；最多 150 份或 256 MiB，设置「保存对局回放」关掉后不再保存） |
| `%APPDATA%\HearthMate\skins\`                    | 皮肤预设与底图                                                                                                                                                                               |
| `%LOCALAPPDATA%\com.hearthmate.app\`             | WebView2 的浏览器数据（缓存等）                                                                                                                                                              |
| `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` | 炉石的日志开关文件（HearthMate 只补全缺的五段，不删别的内容）                                                                                                                                |
| `<炉石安装目录>\client.config` | 炉石的客户端配置；HearthMate 只把 `[Log]` 节的 `FileSizeLimit.Int` 设为 `-1`（已是 `-1` 就不写），其余内容原样保留 |
| Windows 凭据管理器                               | OBS / Twitch 等密钥（「普通凭据」里名称含 `HearthMate` 的条目），不写进 `settings.json`，也不在备份里                                                                                        |

可选的本机覆盖文件：`%APPDATA%\HearthMate\cloud-endpoints.json` 覆盖云统计端点（逐字段校验：`base` 必须是 https、路径必须相对且保留全部占位符，非法字段回退内置）；同一文件里的 `cardsApiBase` / `cardArtBase` / `premiumArtBase` / `cnCardsApiBase` / `officialCardsApiBase` 五个键可以把卡库、卡图、品质卡图、国服官网卡库与暴雪官网卡牌接口的根地址换成镜像（必须是 https，不能带账号口令、查询串或片段，镜像须保持与上游相同的路径结构；非法的那一项回退内置）。
它只能由本机用户自己放进去，没有任何界面或网络写入路径；改成第三方主机意味着把对局切片查询与卡库、卡图请求发给该主机，请自行评估。

### 网络访问与隐私

日常取数不会上传炉石原始对局日志、战绩文件或账号信息。若启用 Twitch 机器人，频道里的 `!deck` 和 `!wr` 会请求机器人回复当前卡组或今日战绩摘要。取数与集成会访问下列主机。

| 主机                               | 用途                                                                 | 何时                                              | 开关                          |
| --- | --- | --- | --- |
| `api.hearthstonejson.com`          | 卡库版本探测与下载                                                   | 启动时；手动刷新；游戏 build 领先卡库时节流追更 | 无（失败时用缓存 / 随包快照） |
| `art.hearthstonejson.com`          | 卡图                                                                 | 显示卡图且本地缓存未命中时                        | 无                            |
| `static.firestoneapp.com`          | 金卡等品质卡图                                                       | 同上                                              | 无                            |
| `hearthstone.blizzard.com`         | 官网卡牌库：标准卡池、衍生关系、品质卡图检索；战棋排行榜（对手 MMR） | 启动时；刷新卡牌数据；悬停品质卡；战棋对局中      | 无                            |
| `d15f34w2p8l1cc.cloudfront.net` 等 | 官网卡牌库返回的卡图地址                                             | 显示官网品质卡图时                                | 无                            |
| `webapi.blizzard.cn`               | 国服官网卡牌浏览器接口：按卡名检索中文卡面（只发送卡名）             | 开启「国服官网卡图兜底」且卡图取不到时            | 设置「国服官网卡图兜底」（默认关） |
| `hs.res.netease.com`               | 国服官网返回的中文整卡图                                             | 同上                                              | 同上                          |
| `static.zerotoheroes.com`          | Firestone 云统计（战棋英雄、竞技场、构筑原型）与拼装候选观测数据（`assemble-card-pools*.json` 四份，比随包快照新才换用） | 开启「云统计」时（默认开，12 小时刷新）           | 设置「云统计」                |
| `api.github.com`                   | 更新检查                                                             | 配置了发布仓库（构建期常量或环境变量 `HEARTHMATE_UPDATE_REPO`）并打开「启动时检查更新」后，启动约 10 秒查一次 | 设置「启动时检查更新」（默认关） |
| `irc.chat.twitch.tv:6697`          | Twitch 聊天机器人                                                    | 只在你启用并填写 Twitch 设置后                    | 设置                          |
| `id.twitch.tv`                     | Twitch 设备码登录、取登录名与令牌续期                                | 只有构建时配置了 Twitch 应用 ID（`HM_TWITCH_CLIENT_ID`）、且你在设置里点过「连接 Twitch」后；之后令牌到期前自动续期 | 设置（「断开」即停）          |
| OBS WebSocket                      | OBS 录制联动                                                         | 只在启用后；默认只允许连本机                      | 设置                          |

- 本机 **HTTP 卡组覆盖页**（OBS 浏览器源）只监听 `127.0.0.1`，带访问令牌。
- 启动时如果本机装有 **Firestone（Overwolf 扩展）**，HearthMate 会读取它的本地安装包，提取衍生关系数据写进 `cards\` 目录（不联网）。
- 取数和 Twitch 设备码授权等应用 HTTP 请求默认跟随系统代理（Windows 上含 PAC / 自动检测），可在设置里改用手动代理（`proxyMode` / `proxyUrl`）。Twitch IRC 和 OBS WebSocket 使用各自的连接。
- **导出诊断包**会对日志与设置做脱敏（OAuth / 令牌 / 密钥 / 主目录路径、对手名等），导出前可自行查看；
  **CSV 导出不脱敏**（含对手 BattleTag），分享前请留意。
- 数据来源与版权归属见 [NOTICE](NOTICE)：卡牌数据与卡图 © Blizzard；对 `hearthstone.blizzard.com` 的请求不是暴雪授权的开发者 API；
  Firestone 数据与接口未获授权、仅供个人使用。

### 国服 / 亚服

- 国服与亚服客户端的日志目录与 `log.config` 位置相同（`%LOCALAPPDATA%\Blizzard\Hearthstone`），日志功能一致。
- 界面语言与卡牌名由设置里的「语言」决定（简体中文 / English），与客户端所在区服无关。
- 战棋排行榜按美服 / 欧服 / 亚服 / 国服四个区查询对手 MMR。
- 大陆网络下 HearthstoneJSON、Firestone、暴雪官网（美服站点）都可能慢或连不上：卡库回落到缓存 / 随包快照，云统计回落到过期缓存并在首页「系统状态」注明，
  卡图缺失时显示占位。首页「系统状态」会列出哪一项失败。
- 国服安装目录常是中文路径，自动探测可能失败，见[常见问题](#常见问题)。

### 备份、恢复与清除战绩

- **备份**：设置页「数据与备份」一行的「备份数据」把用户数据打进 `%APPDATA%\HearthMate\backups\` 下的一个带时间戳的目录（可选是否带回放片段）。备份不跟随符号链接和目录联接：遇到时跳过，并在「已备份 N 个文件到…」的提示后列出跳过的个数与路径。
- **恢复**：在设置页「数据与备份」一行点「从备份恢复」，选一个备份目录，确认后 HearthMate 自动重启完成恢复。OBS / Twitch 等密钥在 Windows 凭据管理器里，不随备份走，换机后需重新填写。只认带清单 `manifest.json` 的备份包；更早版本做的、不带清单的备份会报「备份校验未通过」。
- **清除全部战绩**（设置 → 数据）：二次确认后先备份、再清空（竞技场各轮的胜负一并清零）；任一步失败按 `matches.clear-journal.json` 回滚，不会留下半清空数据。
  清除前会另写一份标准备份包 `%APPDATA%\HearthMate\backups\hearthmate-backup-<时间戳>-pre-clear\`（只含战绩文件与竞技场轮次档 `arena.json`）。
- **一键撤销清除**：清除成功的提示条上点「撤销」，或在「从备份恢复」里选那个 `…-pre-clear` 备份包；确认后 HearthMate 自动重启并换回清除前的战绩与竞技场各轮胜负（不动设置 / 卡组库；清除之后新记下的竞技场轮次改动也会回到清除前）。
- **备份占用上限**：设置页「数据与备份」下的「备份占用上限（GB）」默认 2，0 为不限。超出时先按创建时间清理较旧的自动备份（清除前 `-pre-clear`、恢复前 `-pre-restore`、对手原型重判前 `-pre-archetype-rejudge` 等，每类保留最新一份，撤销清除要用的那份也保留），手动备份从不自动删；清完仍超限时弹窗列出全部备份，勾选后删除。「管理备份…」可随时打开同一窗口。
  清除中途退出或崩溃时，若还留着 `matches.clear-journal.json` 且 `phase` 为 `mutating`，保留 `.clear-restore-*` 副本直接重启，程序会按日志回滚（`phase` 为 `committed` 表示清除已完成，重启只清理残留）。

### 卸载与数据清理

1. 在「设置 → 应用」或控制面板里卸载 HearthMate（msi / nsis 都可以）。
2. nsis 卸载页勾选「删除应用程序数据」会一并删除 `%APPDATA%\HearthMate`（战绩、卡库 / 卡图缓存、备份、设置与日志）、WebView 数据目录，
   以及 Windows 凭据管理器里的四条 HearthMate 凭据（`obsPassword.HearthMate` / `twitchOauth.HearthMate` / `twitchRefresh.HearthMate` / `httpOverlayToken.HearthMate`；`twitchRefresh` 只在用「连接 Twitch」授权过时才有）；
   不勾则全部保留，重装后原样可用。msi 卸载不删用户数据。静默卸载（`uninstall.exe /S`）没有这个复选框，加 `/DELETEAPPDATA` 等同于勾选。
   已知限制：按机器安装、由标准用户输入管理员凭据「过肩提权」卸载时，删的是**管理员账户**的数据目录与凭据，
   用过 HearthMate 的那个标准用户的 `%APPDATA%\HearthMate` 与这几条凭据仍在，需要在该用户下按下面的清单手动删。
   需要手动彻底清理时删除：
   - `%APPDATA%\HearthMate\`（战绩、设置、卡库与卡图缓存、日志、备份——删之前确认不再需要备份）
   - `%LOCALAPPDATA%\com.hearthmate.app\`
   - Windows 凭据管理器 →「Windows 凭据」→「普通凭据」里名称含 `HearthMate` 的条目
3. `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 里的 `[Power]` `[Decks]` `[LoadingScreen]` `[Arena]` `[Net]` 五段可以保留（其它记牌器也用它们），
   不需要的话手动删掉这五段即可。
   炉石安装目录 `client.config` 里 `[Log]` 节的 `FileSizeLimit.Int=-1` 也可以保留（HDT / Firestone 同样这么写），想恢复游戏默认的日志上限就删掉这一行。

### 已知限制

- 收藏/开包跟踪依赖更深的内存数据；本工具不做游戏收藏内存扫描。
- 不提供战棋战斗模拟（ROADMAP R1）；「上次战斗」只展示双方阵容快照。
- 断线重连会保留墓地、机制计数、对手手牌来源与已导入的对手卡组等历史状态；极端时序下逐张剩余计数仍可能有少量偏差（总数以实时牌库计数为准）。
- 法术被重定向后的历史目标按 PLAY 首次正目标计入（女伯爵莉亚德琳、话痨鹦鹉）；暗脉女勋爵的影子 token 不显示绑定法术（与 Firestone 19.3.2 一致，见 [bug.md](bug.md) B001 / B002）。
- 炉石大版本更新偶尔会调整日志格式或内存布局，届时需要新版本适配；卡库在启动、手动刷新及观测到游戏 build 领先时检查新版本；数据源尚未更新或暂时不可达时，补丁当天新卡仍可能暂时显示为 `#dbfId`；卡库更新到新 build 后，「过去系列」候选池只在卡表确定就是已核对的 build（当前为 256589）时给（按别名下载、只能估计 build 的卡表也不算），应用发布对应更新前暂不可用，不会拿旧清单去猜；同理，新 build 里的新卡与改过的牌在应用发布对应更新前没有机制补充事实，依赖这些事实的候选、计数与提示先不显示。

### 免责声明与数据来源

本工具核心功能只读取炉石官方写出的本地日志文件与公开聚合数据。内存读取默认开启（可在设置中关闭）：通过 `ReadProcessMemory` 只读访问游戏进程，
不注入、不写内存、不代替玩家操作。暴雪最终用户许可协议对第三方工具有限制条款，请遵守暴雪服务条款并自行评估、承担使用风险。
HearthMate 与暴雪娱乐没有任何关联；卡牌数据、卡图、Firestone 数据的版权归属与授权状态见 [NOTICE](NOTICE)，随包第三方软件的许可证见
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。

## 开发

> Electron / TypeScript 版的历史在 **`dab45be`** 及之前的提交里（`git show <提交>:<路径>` 可取）。现在宿主与业务逻辑在 `crates/`，界面由 `crates/hm-ui`（Rust → WASM）出货，出包走 `cargo tauri build`，不再需要 Node.js / npm。

### Windows 共享编译缓存

多工作树或多会话开发时，建议从仓库根目录运行以下命令。脚本按当前进程、Windows 用户变量的顺序读取 `CARGO_TARGET_DIR`，两者都未设置时使用 `%LOCALAPPDATA%\HearthMate\cargo-target`。将自定义目录设为仓库外的固定绝对路径。用户级变量也会影响这个账号的其他 Rust 项目。

```powershell
./scripts/cargo-shared.ps1 metadata --format-version 1 --no-deps | ConvertFrom-Json | Select-Object target_directory
./scripts/cargo-shared.ps1 test --locked -p hm-core -p hm-data -p hm-golden --features hm-core/test-support
./scripts/cargo-shared.ps1 clippy --locked -p hm-core '--' -D warnings
```

给测试程序或 Clippy 传参数时，把分隔符写成 `'--'`，避免 PowerShell 提前吃掉它。

脚本在当前 Windows 会话内排队，直到测试进程退出才交给下一次构建，避免链接器覆盖正在使用的程序。直接运行 Cargo 不参与排队。脚本默认关闭增量编译和开发、测试档调试符号，保留显式环境设置和发布档的 PDB。日常复验共用一份目录，避免为分支或任务设置独立的 `--target-dir`。清理前先确认 `target_directory` 的范围，整库清理会影响所有使用它的项目。

### 快速开始

Windows 开发/打包需要 [Microsoft C++ Build Tools 与 WebView2](https://v2.tauri.app/start/prerequisites/#windows)。先打开已有的 **Developer PowerShell for VS**，使用 x64 工具环境；若没有这个入口，在 Visual Studio Installer 中安装或修复“使用 C++ 的桌面开发”，包含 MSVC x64/x86 工具与 Windows SDK。仅安装 Rust 或 VS Code 不会提供 `link.exe` 与 SDK 的 `rc.exe`。

安装 [rustup](https://rustup.rs) 后，在仓库根目录运行以下命令。工具链版本读取 `rust-toolchain.toml`，本仓库固定使用 MSVC host；本地 `stable` 覆盖设置可能优先于仓库版本文件，因此同时设置本目录的精确版本覆盖。主窗与悬浮层还需 wasm32 target 和 trunk，打包需 tauri-cli（版本与 CI 一致）：

```powershell
$channel = (Select-String -Path rust-toolchain.toml -Pattern '^channel = "([^"]+)"').Matches.Groups[1].Value
$toolchain = "$channel-x86_64-pc-windows-msvc"
rustup toolchain install $toolchain --component rustfmt,clippy --target wasm32-unknown-unknown
rustup override set $toolchain
cargo install trunk --version 0.21.14 --locked
cargo install tauri-cli --version 2.11.5 --locked
git config core.hooksPath scripts/githooks   # 启用本地 pre-push 门禁钩子（推荐）
./scripts/doctor.ps1
```

`doctor.ps1` 支持 PowerShell 5.1 / 7，先于 Cargo 编译执行。它禁止 rustup 自动安装，核对实际工具链、组件和 target、trunk、tauri-cli、GNU gzip，并执行最小 MSVC 链接与 SDK 资源编译探针；失败项给出处理命令，退出码为 1。它只写诊断与探针产物，默认在忽略目录 `target/doctor/`，可用 `-ReportPath` 改位置。报告记录 HEAD、脏工作区、源码与三份锁文件的 SHA-256、工具输出及退出码、已有前端产物时间与摘要；已有产物的来源保持“未验证”，不能据此宣称当前候选已通过构建。

若 Windows PowerShell 的本机默认策略禁止运行脚本，可用 `powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File ./scripts/doctor.ps1` 对这一次子进程设置策略，不修改系统或用户级策略；组织策略仍优先。

体积门禁使用 GNU `gzip -9 -n`。Windows 可在 Git Bash 中运行；若希望从上述 PowerShell 执行全部验证，将 Git for Windows 的 `usr\bin` 追加到当前终端 PATH（例如 `$env:Path += ';C:\Program Files\Git\usr\bin'`，按实际安装位置调整），再运行预检。若终端预置了 `NO_COLOR=1`，trunk 0.21.14 会因布尔值解析拒绝启动；将当前进程改为 `$env:NO_COLOR = 'true'` 后再构建。环境可用后按顺序构建：

正式安装包在 Windows 上由 `cargo tauri build` 产出 msi / nsis；内存读取随 `hm-app` 一起编进主程序（`hm-memory` 作 lib），
不再有单独的侧车 exe 要随包分发。外部工具用的 `HmReader.exe` 可在 Linux/macOS 开发机上交叉编译
`x86_64-pc-windows-gnu`（需 mingw-w64，`rustup target add x86_64-pc-windows-gnu`），见下方 `cargo xtask build-sidecar`。

```powershell
cargo build --locked -p xtask  # 先按锁文件编译本仓库工具
cargo xtask build-ui --locked  # hm-ui 两包 → crates/hm-ui/dist（release 档；--dev 为 debug 档）
cargo xtask stage-tauri    # 把 hm-ui 产物装配进 dist/tauri（tauri.conf.json 的 frontendDist）
cargo xtask verify-production-build   # 生产构建自检（别名 verify-bundle）
cargo xtask ui-size        # 使用既有预算核对 release 两包体积
cargo tauri dev            # Tauri 壳开发模式（beforeDevCommand：build-ui --dev → stage-tauri → verify-bundle）
cargo tauri build --config crates/hm-app/tauri.conf.json -- --locked  # Windows 上出 msi / nsis
```

`hm-app` 在**编译期**内嵌 `dist/tauri`：干净检出上先 `cargo xtask build-ui && cargo xtask stage-tauri` 再编 Rust；`crates/hm-ui/dist` 比 `dist/tauri` 新时（跑了 build-ui 却没装配），
`cargo build` 会给出 `cargo:warning` 提示内嵌的是旧前端；只改了 hm-ui 源码、没跑 build-ui 时不会告警。

验证候选时，先保存预检报告，再依次运行根工作区 `cargo test --locked --workspace --all-features`、`cargo test --locked --manifest-path crates/hm-ui/Cargo.toml`、`cargo test --locked --manifest-path crates/hm-browser/Cargo.toml` 和 `cargo xtask pre-push`，保留各命令退出码与日志。预检本身的无依赖回归入口是 `./scripts/doctor.Tests.ps1`，Windows CI 在安装 Rust 前运行它；模拟环境通过只证明诊断逻辑，不能代替本机编译与真实运行验收。

Rust 工作区的其余脚本：

```powershell
cargo test --workspace --all-features   # 全工作区测试（hm-ui / hm-browser 是独立工作区，各用 --manifest-path）
cargo xtask pre-push                    # 本地门禁组合；步骤以 cargo xtask pre-push --list 为准，--skip <步骤> 可跳过单步
cargo xtask help                        # 列出全部 xtask 任务（含 build-rule-fixture、build-genpool 等；四个离线生成器用 cargo xtask-gen）
cargo xtask gen-contract-fixture        # 重新生成契约往返夹具
cargo xtask gen-contract-fixture --check  # 只核对：夹具必须逐字节等于生成器输出（H-81）
cargo xtask cross-win                   # Linux/macOS 上交叉编译 Windows exe（cargo-xwin，只出 exe）
cargo xtask build-sidecar               # 构建外部工具用的 HmReader.exe 并发布不可变产物（HmReader.<hash>.exe + current.json，应用本体不消费）
cargo xtask notices                     # 依赖变了之后重新生成 THIRD-PARTY-NOTICES.txt（需 cargo install cargo-about --version 0.9.3 --locked --features cli；版本不符时报错、不写盘）
cargo xtask verify-restore "$env:APPDATA\HearthMate"   # 核对战绩相关文件（快照、WAL、归档、待重投队列、清除日志）能解析、清除日志不处于中断态；有 manifest.json 时逐文件核对大小与 SHA-256
cargo xtask-gen build-cards-snapshot --input <cards.json> --locale <zhCN|enUS> --build <n>   # 用本地 HSJSON 生成随包卡库快照（可加 --out <文件>）
cargo xtask-gen build-related-snapshot --pages <目录>   # 用官网卡牌库分页 page-1.json … page-N.json 离线生成随包关系快照
cargo xtask-gen build-assemble-snapshot --card-defs <CardDefs.xml> --source <固定 commit URL>   # 用 hsdata 的 CardDefs.xml 离线生成拼装组件表 data/rules/assemble.json
cargo xtask-gen build-assemble-pools --online   # 联网拉 Firestone 四份拼装观测统计生成 data/assemble-pools.json.gz（离线用 --constructed / --arena / --brawl / --all <file>）
```

金标的写回与核对流程见 [fixtures/golden/README.md](fixtures/golden/README.md)。

新扩展 / 大补丁上线时要更新哪些数据、怎么录真实日志和验证，见 [docs/rust/03-补丁日与规则维护.md](docs/rust/03-补丁日与规则维护.md)。

### 开发启动

仅 Windows。除上面“快速开始”的工具链外，还需要 Visual Studio C++ 生成工具（脚本找不到时报 `Visual Studio C++ build tools were not found.`）、Windows SDK 的调试引擎（`dbgeng.lib`）和 `cargo tauri` 子命令；工具链按 `rust-toolchain.toml`（MSVC）。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/start-dev.ps1
```

- 脚本在后台起一个隐藏的工作进程，打印启动器 PID 和日志目录。日志与崩溃 dump 在 `target/dev-sessions/<会话>`，`target/dev-session.json` 指向最近一次会话。
- 同一工作区只跑一份：已在运行时改为请求它的主窗口；正在启动时提示后退出。
- 启动前做两项锁文件预检：`cargo build --locked -p xtask`、`cargo metadata --locked --filter-platform wasm32-unknown-unknown --manifest-path crates/hm-ui/Cargo.toml`。锁文件不同步时弹窗报错，并保留 cargo 的退出码。预检通过后以 `cargo tauri dev --runner <heap-debugger> -- --locked` 启动。
- 原生堆诊断：每次会话用 `cl.exe` 编译 `scripts/windows/heap-debugger.cpp`。它是基于 dbgeng 的 runner：把应用放进“关闭即结束子进程”的 Job，保留完整退出码；调试器自身失败时写 `debugger-failed`；崩溃 dump 命名为 `fault-<应用 PID>-<序号>-…`。
- 要启动的程序从 `cargo metadata` 的 `target_directory` 推出，`CARGO_TARGET_DIR` 或 `build.target-dir` 指向别处时也不会误启动旧二进制。
- 自测：`scripts/windows/heap-debugger.Tests.ps1`（4 个 Tauri 场景加 runner 约定检查；`-RunnerOnly` 只测 runner，`-SurviveSeconds` 调整存活判据，默认 5 秒）。

### 质量门禁与 CI

最新本地正式 G1 绑定冻结候选 `720d52a7`，已通过独立复审。55 步中 53 步通过、2 步警告、0 失败、0 跳过；当时 WASM gzip 实测主窗 1,006,317 B、悬浮层 698,763 B（当前 `codex/firestone-live-pools-20261119` 分支最新实测主窗 989,867 B、悬浮层 708,792 B），均低于 1,023,000 B 和 709,000 B 的预算且 W-7 为 0。Windows 装包后的安装、覆盖升级、卸载，以及远端 CI 和炉石实战仍按路线图验收。

- 本地门禁入口 `cargo xtask pre-push`；单项另有 `cargo xtask i18n-audit --check`（文案键缺失 / 占位符不一致即红）、`cargo xtask verify-production-build`（版本号三方一致、卡库快照上限、安装器形状、`tauri.conf.json` 的 `bundle.resources` 覆盖 `data/` 与 `locales/` 全部文件、`LICENSE` / `NOTICE` / `THIRD-PARTY-NOTICES.txt` 随包且第三方声明与根 `Cargo.lock`、`crates/hm-ui/Cargo.lock` 同步、hm-ui 主窗页与悬浮层页自检）、`cargo xtask min-tests --run`（逐套跑 cargo test 并判用例数下限；`--check` 只校验 `xtask/min-tests.json` 本身）。棘轮与基线的数字以文件为准，不在这里写死：用例数下限 `xtask/min-tests.json`、模块环 `xtask/mod-cycles.json`（`cargo xtask mod-cycles --check`）、生产走不到的公开函数 `xtask/src/tasks/dead_pub_fns.rs`（`cargo xtask dead-pub-fns`）、hm-ui 体积 `crates/hm-ui/size-budget.json`（`cargo xtask ui-size`）。
- Rust：`cargo fmt --check`、`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`（含复杂度门禁 `cognitive_complexity`，阈值见 `clippy.toml`）、`cargo test --workspace --all-features`（金标夹具缺失即失败，不会静默跳过）。hm-ui 另有 wasm32 clippy（`cargo clippy --locked --manifest-path crates/hm-ui/Cargo.toml --target wasm32-unknown-unknown --all-targets -- -D warnings`），hm-browser 的 fmt / clippy / test 在 `cascade-smoke-rs.yml` 里跑。
- `.github/workflows/rust.yml`：全分支 push 与 PR 触发（纯文档改动 `docs/**`、`*.md` 与只改 `windows-verify.yml` 的除外；`candidate/<完整 SHA>` 标签或带 `candidate_sha` 的手动运行可补验同一提交），同分支旧运行自动取消；2026-11-06 起原 `ci.yml` 并入本工作流。`golden-audit` 核对候选身份（含 `check-candidate.Tests.sh`），逐提交用该提交自己的 `fixtures/golden/BLESS.allow` 核对金标改动，并跑 `cargo xtask i18n-audit --check`（金标审计红了照跑）；Ubuntu 先走前端构建链（`build-ui --dev` → `stage-tauri` → `verify-bundle`），再跑 xtask 门禁（`notices --check`、根与 hm-ui 的 fmt、`de-npm-check`、`lint-attrs`、`mod-cycles --check`、`dead-pub-fns`）、根与 hm-ui wasm32 的 clippy，测试经 `min-tests --run` 跑根工作区与 hm-ui 两套并判用例数下限，另出 `cargo llvm-cov` 覆盖率产物（明细以 `rust.yml` 为准），末步断言工作区无改动（含未跟踪文件）；`windows-clippy` 用 `x86_64-pc-windows-gnu` 交叉 clippy 覆盖 `cfg(windows)` 代码；Windows 作业跑测试；`package` 作业先过 hm-ui 体积门禁（`cargo xtask ui-size`），再 `cargo tauri build`（msi + nsis，上传 artifact），断言 Release 带 PDB、安装包体积不超限（`cargo xtask installer-size`），然后**静默安装 NSIS 包 → `--smoke` → 金标 `--replay` → 带 `/DELETEAPPDATA` 静默卸载，核对安装目录、用户数据目录与凭据删净**。
- `.github/workflows/release.yml`：只在 `v*` tag 触发；先断言 tag 所在提交上七项必需检查（`rust.yml` 五项、`cascade-smoke-rs.yml` 两项）全部成功，另有作业按全部历史重跑金标审计；出包作业先用 `cargo xtask versions --tag` 核对版本，只读出 msi + nsis + `SHA256SUMS`，另一个作业建 **draft** Release。
- `.github/workflows/windows-verify.yml`：`sidecar` 作业只出 `HmReader.exe` 侧车证据产物（编 xtask → `build-sidecar` → 上传；手动 / 每周定时 / `v*` 标签），`deps-audit` 作业跑 `cargo deny`（advisories / licenses / bans / sources，审根工作区、hm-ui、hm-browser 三份锁文件；推 `feat/rust-rewrite` / `master`、对这两个分支的 PR、`candidate/**` 与 `v*` 标签、每周与手动都会触发）；Windows 上的单测与前端构建由 `rust.yml` 的 windows 作业每次推送都跑。
- `.github/workflows/cascade-smoke-rs.yml`：按路径触发（可用 `candidate/**` 标签补验），两个必过作业：hm-browser 的 fmt / clippy / test，以及无头 Chrome 里的 Rust 版真层叠冒烟；两项都在 `release.yml` 的必需检查里。
- `.github/workflows/bench.yml`：每周与手动跑 `#[ignore]` 的基准，不进必需检查；`.github/dependabot.yml` 每周升级 action 版本。
- 本地 pre-push 钩子（不强制）：`git config core.hooksPath scripts/githooks` 启用后每次 push 前跑 `cargo xtask pre-push`（步骤以 `cargo xtask pre-push --list` 为准）；`git push --no-verify` 可跳过一次；`scripts/pre-push.sh` 也可手动运行。共享开发机上先 `export HM_HEAVY=<全机锁脚本>`，重型步骤各自经它排锁。
- 去 npm 进度：`cargo xtask de-npm-check` 列出仍受控的 `*.ts` / `*.mjs` / `*.js` / `*.cjs` / `package*.json` / `tsconfig*.json` / JS 锁文件（运行期 JS 白名单除外：`crates/hm-ui/boot.js` 与 `crates/hm-browser/assets/` 下登记的冒烟 / 回归脚本，清单以 `xtask/src/tasks/de_npm_check.rs` 的 `JS_ALLOWLIST` 为准；白名单文件被删报「白名单过期」）与工作流里的 npm / npx / pnpm / yarn / bun / `node <参数>` 调用，全部为 0 才算完成（r15 去 npm 后应为 0）。

### 更新检查源

启动后的 GitHub releases 更新检查默认关闭（仓库私有、无发行版；ROADMAP D3）。要启用，提供 `owner/repo` 形状的仓库名，二选一：

- 构建期常量：`crates/hm-app/Cargo.toml` 的 `[package.metadata.hearthmate] update-repo`（hm-app 的 `build.rs` 读出后经 `HM_UPDATE_REPO` 编进二进制，随 `cargo tauri build` 打进安装包，改后需重编）；
- 运行期覆盖：环境变量 `HEARTHMATE_UPDATE_REPO`（优先于构建期常量；填了非法值则明确关闭，不回落）。

两者都为空或不合形状时维持现状：不发网、设置页更新开关呈禁用态。配好更新源后，还要在设置里打开「启动时检查更新」（出厂关闭），启动约 10 秒后才会查一次。

### 安装包内容与体积

运行时是 Tauri 的 WebView + Rust 宿主，`frontendDist`（`dist/tauri`）由 `cargo xtask stage-tauri` 只装配 hm-ui 产物（主窗页、悬浮层页与两个 WASM 包及样式 / 图标资源）。
随包资源为 `locales/`、`data/`（其中两份卡库快照 `cards-snapshot-*.json.gz` 各有 3 MiB 上限断言）与 `LICENSE` / `NOTICE` / `THIRD-PARTY-NOTICES.txt`。
`THIRD-PARTY-NOTICES.txt` 由 `cargo xtask notices`（cargo-about）生成并入库：hearthmate.exe 的 msvc 运行期依赖与编译期内嵌的 hm-ui WASM 包（主窗、悬浮层）的 wasm32 运行期依赖各成一节，另附不以 crate 形式引入的组件（含 NSIS 安装器本体与 Tauri NSIS 插件、msi 里的 WiX 安装界面，以及两种安装包都内嵌的 WebView2 引导程序）；根 `Cargo.lock` 或 `crates/hm-ui/Cargo.lock` 的外部依赖一变，`cargo xtask notices --check` 与 `cargo xtask verify-production-build` 就会要求重新生成（生成需联网：部分 crate 包里不带许可证文件，cargo-about 按 `scripts/licenses/about.toml` 从上游仓库取原文并核校验和；核对不重新抓取上游许可证原文）。
WebView2 引导程序随包（`webviewInstallMode = embedBootstrapper`，约 +1.8 MB；没有 WebView2 运行时的机器装包时仍需联网下载运行时本体）。CI 出包后由 `cargo xtask installer-size` 断言 msi / nsis 的体积，实际体积打印在 CI 日志里；上限规则见 `xtask/src/tasks/installer_size.rs` 头注释（总闸 40 MiB，`scripts/installer-size-baseline.json` 登记了实测时按实测 × 1.2 收紧）。

### 冒烟测试

没有单独的 smoke 脚本；冒烟入口是安装后的可执行文件本身：`hearthmate.exe --smoke [--smoke-result=<绝对路径>]`（`crates/hm-app/src/smoke.rs`）。
它在一次性临时 userData 里起主窗与悬浮层，**不**起常驻服务（托盘 / 热键 / 剪贴板 / 更新检查一律跳过，也不碰 `log.config`），
等两个窗口的渲染层都发出 `renderer-ready`（上限 30 s）后记录 `SMOKE_OK` 并以 0 退出。指定 `--smoke-result` 时还须成功写出结果文件（`SMOKE_OK` 或 `SMOKE_FAIL <原因>`）——白屏、入口脚本抛错、资源没打进包都会失败。
原生恢复验收可追加 `--smoke-hold-ms=60000`：两窗就绪后停留指定毫秒，期间每秒向 stdout 输出 `SMOKE_STATE_STREAM <JSON>`（订阅代次、在途消息/字节、停写和遗留计数），结束时重新检查当前页面就绪状态。参数只接受配合 `--smoke` 的单个 `0..300000` 整数，默认 `0`；非法值在初始化用户数据与窗口之前失败。重载会作废旧页面的就绪标记；遗留字节是旧订阅未 ACK 的保守上界，重载保留，WebView 销毁才清除。
CI 的 `package` 作业在出包后静默安装 NSIS 包、跑 `--smoke`、再用 `--replay` 跑一份真实竞技场金标，最后带 `/DELETEAPPDATA` 静默卸载，核对安装目录、用户数据目录与凭据删净。
`--smoke` 读不到自定义 userData、也不起第二阶段，验证启动类问题要用隔离 userData 的普通启动。
浏览器层叠冒烟（hm-browser，CI 的 `cascade-smoke-rs.yml`）在无头 Chrome 里加载**已装配**的 `dist/tauri`，宿主 IPC 由 `crates/hm-browser/assets/tauri-mock.js` 替身，场景清单见 `crates/hm-browser/src/smoke/checks.rs`。本机复现：先 `cargo xtask build-ui && cargo xtask stage-tauri`（hm-browser 缺省读仓库根的 `dist/tauri`，只跑 `build-ui` 不会刷新它，测到的是旧产物），再 `cargo build --manifest-path crates/hm-browser/Cargo.toml`，然后 `HM_CHROMIUM=<Chrome 路径> crates/hm-browser/target/debug/hm-browser cascade-smoke --out target/cascade-smoke`，`… cascade-smoke summarize --out target/cascade-smoke` 汇总。`CHECKS` 中标记 `needs_settings_schema` 的项目使用宿主导出的 schema。按 `cascade-smoke-rs.yml` 运行 `export_settings_ui_schema_for_smoke`，并把 `HM_SMOKE_SETTINGS_SCHEMA` 指向导出的 JSON；`W-O6` 还从同目录读取同一次导出的 `skin-vm-ivory-dark.json`。未提供 schema 时，这些检查记为 `SKIP`；CI 会把导出失败单独判红。五项 `D63-HIGHLIGHT-*` 在 Chromium 中使用真实宿主投影夹具。正式 G1 和浏览器 CI 先用同一候选重导宿主投影，严格对拍通过后再跑浏览器。

### 离线回放调试

回放在 Rust 侧：
`crates/hm-app/tests/replay_e2e.rs` 与 `crates/hm-golden` 直接吃 `fixtures/golden/power/**` 里的
日志原件跑整局回放并与金标快照逐字段对拍（`cargo test -p hm-golden`）。要验证一份新日志，把它
按现有 case 的形状放进 `fixtures/golden/power/` 并用 Rust 侧的金标工具录一次（步骤见补丁日文档）。

### 目录结构

```
crates/              Rust 工作区（见 docs/rust/00-架构与阶段.md）
  hm-core/           日志解析状态机、追踪器、视图模型、规则表
  hm-data/           卡牌库、战绩存储、云统计、竞技场与卡组库
  hm-memory/         只读内存读取（hm-app 进程内调用的 lib + 外部工具用的 bin HmReader，协议 v2，偏移表编译期内嵌）
  hm-app/            Tauri 宿主：窗口、设置、IPC 命令、悬浮层策略
  hm-domain/         宿主侧业务逻辑（WP-2C 从 hm-app 下沉）
  hm-contract/       宿主与 hm-ui 共用的 IPC 契约类型
  hm-ui/             WASM 渲染层（Leptos CSR；主窗 r13、悬浮层 / 独立面板 r15 起出货；独立 cargo 工作区，trunk 构建）
    static/          trunk 原样拷进产物的样式表（styles/）、icons.svg 与皮肤图（assets/）
  hm-browser/        无头 Chrome 驱动的真层叠冒烟与测量（独立工作区；cascade-smoke-rs.yml）
  hm-golden/         金标回归（fixtures/golden 的整局回放对拍）
data/rules/          外置规则表（奥秘条件 DSL、生成池等）
docs/                路线图、架构规格、补丁日 SOP、真机验收计划（分工见 docs/README.md）
fixtures/golden/     金标快照与日志原件（Rust 回归基准）
locales/             zh-CN / en-US 界面文案
xtask/               构建、装配、门禁与源码锁（cargo xtask help 列出全部任务；source-locks.d/、min-tests.json、mod-cycles.json）
scripts/             预检 doctor.ps1、开发启动 start-dev.ps1 与 windows/heap-debugger.*、pre-push.sh 与 githooks/、候选身份 check-candidate.sh、HSReplay XML 转 Power.log 的金标辅助脚本 hsreplay-xml-to-power-log.py、
                     安装包体积基线 installer-size-baseline.json、cargo-about 的配置与模板 licenses/
.github/workflows/   CI 工作流（见上文“质量门禁与 CI”）
```

> Electron 主进程时代的 `src/main/`（日志监控、tracker、cards、stats、窗口与打包链）完整保留在
> `dab45be` 及之前的提交里（`git show <提交>:<路径>` 可取）；上面这些 Rust crate 的模块注释里仍写着对应的 `src/main/xxx.ts`
> 出处，按那条线索用 `git show dab45be:<路径>` 查即可。

### 许可证

代码：MIT（[LICENSE](LICENSE)）。数据与第三方组件：[NOTICE](NOTICE)、[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。

---

## English

HearthMate is a local Hearthstone deck tracker for Windows, built with Rust + Tauri (UI in Rust compiled to WebAssembly, `crates/hm-ui`). The Electron/TypeScript main process was removed from the mainline on 2026-09-22; its history is in commit `dab45be` and earlier (`git show <commit>:<path>`). It parses the official game log files (`Power.log`, `Decks.log`, `LoadingScreen.log`, `Arena.log`, `Net.log`) — the same mechanism used by HDT and Firestone — with **no Overwolf and no subscription**.

HearthMate is an unofficial tool and is not affiliated with Blizzard Entertainment. The code is MIT-licensed ([LICENSE](LICENSE)); the license covers the code only. Card data and images are © Blizzard Entertainment, and the bundled Firestone data and online statistics endpoints are **not licensed and are for personal use only** — see [NOTICE](NOTICE). Inside the app these notes appear only in the first-run guide, the settings info buttons and About; feature screens show source attributions only.

**Statement of use.** HearthMate is a tool for the developer's own use only: it is not sold, not distributed and not used for profit. All use of the third-party data, endpoints and reference sources listed below is limited to that scope; statements such as "not licensed" or "no open-source license" are statements of fact, and personal use does not change them.

### Features

- In-game overlay: your deck with live remaining counts, per-card next-draw odds with 2- / 3-card cumulative odds on hover (paused with a notice once the deck is transformed or sent away as a whole), drawn cards dimmed in place by default, a mulligan helper (keep-rate badges and keep / replace advice right on the cards you may mulligan, from cloud stats or your own local meta file; the bundled `meta-stats.json` is a synthetic sample shown only after turning on "Demo mode (show bundled sample stats)" in Settings → Data), opponent's played cards, per-card opponent hand tracking (turn drawn, origin, revealed cards, confirmed creator hints and candidate pools only where the rules and current context allow them; hidden card identities stay hidden, and some creators are shown without a pool), turn indicator and timers; draggable, resizable, scalable, per-module toggles, click-through lock (fresh installs start locked; while locked, hold Alt over a panel to interact, and a small lock icon sits in each panel's title row), detached-window mode for a second monitor (one set of windows per game mode, expert mode only; mulligan / draft ratings and opponent hand markers stay on the game screen, secret candidates move to the detached Opponent window). After upgrading from an older version, click "Reset overlay layout" in Settings once so the opponent panel uses the new automatic width
- The added synergy-rule channel marks displayed friendly cards within each branch's hand, deck or board scope and matches exact card IDs. Unknown identities or rule facts are not guessed; existing related-card and dynamic-pool links keep their own matching rules and can coexist with these highlights. HearthMate initially registered 688 of the 721 cards extracted from Firestone 19.3.2 in D63, and `data/rules/highlights.json` now covers 927 rules (904 explicit + 23 `sharedWith`, 1,065 branches). The original omissions and subsequent additions are recorded under [D63](docs/card-support-questions.md#d63).
- Format-aware secret helper with automatic and manual elimination, in-play effects (weapons / quest progress / locations), graveyard panels, 89 mechanic counters, opponent archetype detection (local, data-driven; it names an archetype only on conclusive evidence and records it in match history for the "Archetype matchups" matrix; old matches are re-judged once after an upgrade, after a backup is written)
- Opponent deck-code import with live remaining-cards estimation (counts and odds pause with a notice when the opponent's deck no longer matches the imported list); card details with synergy highlights, related/token pools and golden-quality display (synergy outlines and `#hm-pool-tooltip` / `#hm-played-pool` card-art pools on the overlay; the legacy `#card-pop` full-card zoom modal was retired from both windows)
- Card details with candidate pools: Assemble components show each half's text and pool separately, with candidates taken from Firestone's public Assemble statistics (bundled snapshot, split by Constructed / Arena / Brawl and by player class; only cards seen there, most frequent first; card-text conditions when a card has no statistics) (with the memory reader on, the Assemble choices actually offered on screen are read — not yet verified in live games); multi-branch pools are listed per branch, and pools that depend on the board, hand, deck or player state stay hidden until they can be settled; "from the past" set pools and the official generation limits for Old Gods, Titans and Colossals are covered. Cards like "if your deck has no X" list the "Cards blocking the condition" in your own deck (or show "Condition met"), and two deck-list cards show "Cards you keep if drawn" or split into "You draw" / "Opponent draws". Ongoing spells and 167 player-effect rules (permanent / conditional / temporary / spell-school counts, with progress shown when observed in script data rather than inferred from elapsed turns) are shown on their own. Rules that cannot be confirmed from the logs are treated as unknown internally and nothing that depends on them is shown; cards whose identity the game hides are drawn face down. "Once per game" cards count as used only when the effect actually triggers (played from hand or cast without being countered), after which their candidates and related cards are hidden
- Automatic deck detection when queueing (Constructed / Arena / Underground Arena), manual deck-code import
- Deck library with My decks / Deck builder / Meta decks tabs, inline win-rate bars and mini mana curves (expert mode); match history in Games / Stats / Battlegrounds views with filters, class charts, monthly trends, per-match played-card details and notes, a turn-by-turn review replayed from the saved log snippet ("Board review (log replay)", with replay JSON export; snippets are saved while "Save match replays" is on, the default), rematch history hint, CSV export (follows the current filters); win rates, filters and CSV cover the latest 2,000 matches by default (older ones move to `matches.archive.jsonl` and are included once "Include archived" is ticked); one-click backup from Settings → Data & backups
- Battlegrounds panel (heroes' hp/armor/tier/place, last seen boards, minion pool browser showing each minion's total copies per tier and how many you hold, hero pick stats). **Battlegrounds combat simulation is not provided** in this build (no win / tie / loss probabilities; ROADMAP R1)
- Arena draft recording with run stats and cloud pick-rate hints; with the memory reader on, the three current draft choices are shown on the overlay; in Arena games, when the opponent plays a legendary package's face card the rest of that package is hinted (only packages seen in your own drafts this season)
- Streamer tools: OBS auto-recording (obs-websocket v5), a Twitch chat bot (`!deck` / `!wr`), an OBS browser source (local HTTP deck overlay page), a turn chime, a one-click match-history share image (saved as PNG and copied to the clipboard), and streamer mode (opaque, draggable patches over the opponent's name on screen, for the first 20 s of a game by default or for the whole game; a second patch covers the Battlegrounds leaderboard names; match history and the opponent panel hide the opponent's name)
- QoL: turn taskbar flash, a global hotkey group (show/hide the whole overlay, lock/unlock click-through, per-panel show/hide, next deck — none of these are bound out of the box, set them in Settings; hotkeys you already saved are kept, including the old Alt+H default), tray icon and menu (closing the main window minimizes to the tray by default, "Minimize to tray on close"), auto-launch, clipboard deck-code detection, rolling file logs and a one-click redacted diagnostics bundle; update checks run only after a real release repository is configured and "Check for updates on launch" is turned on (off by default)
- Card art is cached on disk and served through a `card-art://` protocol; window following and focus-loss hiding use the Win32 window APIs and do not depend on the memory reader (D-19)
- Memory reader (on by default; switch "Memory reader"): reads the game process read-only from a thread inside the app (`OpenProcess` + `ReadProcessMemory`; no injection, no changes to the game, no automated play) to get what the logs lack — the scene, rank, the Arena draft choices and the Assemble choices on screen (the Assemble part is not yet verified in live games). The Mono offset table is embedded at compile time, so a Unity upgrade of the game needs a HearthMate update; if attaching fails, the app falls back to log-only mode and says so on the Home page
- Cloud stats (on by default; switch "Cloud stats"): Firestone's public statistics — Battlegrounds hero average placement and top-4 rate, Arena card win and pick rates, Constructed archetype win rates — with a 12-hour disk cache and offline fallback; when every endpoint is serving an expired cache, the Home page says so instead of showing an update time
- Bilingual UI and card names switch together (one `lang` setting; the HearthstoneJSON cache reloads with it)
- Normal / expert UI modes: normal mode (the default) collapses four overlay blocks, shows the Home / Deck / Matches / Settings pages (the Arena page joins once there is Arena activity) and a flat settings page of under twenty rows that still includes the overlay lock, cloud stats and memory reader switches; the deck library, deck builder, per-counter settings, streamer tools, skin customization, the hotkey group and install-path settings live in expert mode; settings group nav shows how many settings in each group differ from the defaults

### User guide

- **Requirements**: Windows 10/11 x64 and the Microsoft Edge WebView2 runtime (built into Windows 11 and most Windows 10 installs; the installer fetches it online when missing — install the Evergreen Standalone package first on offline machines). Run Hearthstone windowed or borderless; nothing can draw over exclusive fullscreen.
- **SmartScreen and antivirus**: the installers are not code-signed. SmartScreen shows "Windows protected your PC": choose "More info" → "Run anyway". Antivirus tools may flag the app because it reads another process's memory, registers global hotkeys and edits `log.config` and the `client.config` in the Hearthstone install folder; whitelist the install folder, or turn off the memory reader and use log-only features (Arena draft choices, rank / Battlegrounds rating and game-screen hover reading then go away; visible card rows still support synergy highlights, and window following and focus-loss hiding keep using the Win32 window APIs). If Battle.net runs as administrator, run HearthMate as administrator too.
- **First run**: the Home page walks through four steps (pinned at the top until done) — install path, `log.config` (adds the `[Power]` `[Decks]` `[LoadingScreen]` `[Arena]` `[Net]` sections, where `[Net]` tracks deleted collection decks; **restart Hearthstone afterwards**), card database download for the current UI language, and UI mode. The app also sets `FileSizeLimit.Int=-1` under `[Log]` in the Hearthstone install folder's `client.config` (no log size cap, as HDT / Firestone do; nothing else changes) — otherwise the game truncates any single log past about 10 MB; if that folder is not writable it does not elevate, and the Home page's Game group shows a "Log size limit" row with the manual fix.
- **Data folders**: user data in `%APPDATA%\HearthMate\` (settings, matches, arena runs, deck library, `cards\` cache and `cards\art\` image cache, `cloud-cache\`, `logs\`, `backups\`, `replays\` (per-game log snippets for the turn-by-turn review; at most 150 snippets or 256 MiB), `skins\`); WebView2 data in `%LOCALAPPDATA%\com.hearthmate.app\`; OBS / Twitch secrets in Windows Credential Manager (generic credentials containing `HearthMate`; never written to `settings.json` or included in backups). Older-format files are not migrated: an unreadable or wrong-version `settings.json` is renamed to `settings.json.corrupt-<ts>` and the app runs on factory settings; an old-format `arena.json` or `quality.json` that cannot be read is renamed or copied to `*.corrupt-<ts>`, the Home page reports the damaged store, and arena runs / card qualities start empty; OBS / Twitch secrets saved by the old Electron version must be re-entered.
- **Network and privacy**: routine data fetching does not upload raw Hearthstone logs, match-history files or Hearthstone account information. If you enable the Twitch bot, `!deck` and `!wr` in chat request a reply with the current deck or a summary of today’s results. Hosts contacted: `api.hearthstonejson.com` (card database), `art.hearthstonejson.com` and `static.firestoneapp.com` (card images), `hearthstone.blizzard.com` (official card library, standard sets, Battlegrounds leaderboards — website endpoints, not the licensed Developer API) and the image CDNs it returns, `webapi.blizzard.cn` and `hs.res.netease.com` (optional China official card-art fallback: only the card name is sent, art is fetched from the China CDN; **off by default**, switch "China official card art fallback"), `static.zerotoheroes.com` (Firestone cloud stats and the four Assemble candidate-pool observation files, refreshed every 12 h while the switch is on; switch "Cloud stats", on by default), `api.github.com` (update checks; only when a release repository is configured and "Check for updates on launch", off by default, is turned on), `irc.chat.twitch.tv` and OBS only when you enable them (only a local OBS by default), and `id.twitch.tv` (Twitch device-code sign-in and token refresh) only in builds configured with a Twitch app ID, after you use "Connect Twitch". At startup a locally installed Firestone (Overwolf) package is read to extract related-card data. The local HTTP overlay page listens on `127.0.0.1` only and needs an access token. HTTP requests for data fetching and Twitch device sign-in follow the system proxy by default (on Windows including PAC scripts and automatic detection). To use a manual proxy, use "Network proxy" and "Proxy address" in Settings (`proxyMode` / `proxyUrl`). Twitch IRC and the OBS WebSocket use their own connections. Card database updates, card art downloads, the official card library and Battlegrounds leaderboard requests have no separate switch. Diagnostics bundles are redacted; CSV exports are not (they contain opponent BattleTags). An optional local `%APPDATA%\HearthMate\cloud-endpoints.json` can override the cloud-stats endpoints (checked field by field: `base` must be https, paths must be relative and keep all their placeholders) and, through the keys `cardsApiBase` / `cardArtBase` / `premiumArtBase` / `cnCardsApiBase` / `officialCardsApiBase`, point the card-database, card-art, premium-art, China card API and official card API roots at https mirrors (no credentials, query string or fragment; a mirror must keep the upstream path layout); an invalid field falls back to the built-in value. Only a local user can put it there (no UI or network path writes it); pointing it at a third-party host sends the match-slice queries and card / art requests to that host.
- **China / Asia servers**: same log folder and `log.config` location; UI and card language follow the `lang` setting; Battlegrounds leaderboards cover US / EU / AP / CN. From mainland China the third-party hosts may be slow or unreachable — the app falls back to caches and the bundled snapshot. Auto-detection may fail for install paths with Chinese characters; set the path manually.
- **Backup and restore**: "Back up data" in the Settings → Data & backups row writes a timestamped folder under `backups\` (replay snippets optional); symbolic links and directory junctions are not followed — skipped ones are listed after the "Backed up N files" notice. "Restore from backup" in the same row picks one and restarts the app; OBS / Twitch secrets stay in Windows Credential Manager, are not backed up and must be re-entered on a new machine. Only backups with a `manifest.json` can be restored; older backups without one are rejected. Clearing all matches first writes a standard backup package `backups\hearthmate-backup-<timestamp>-pre-clear\` (the match files plus the arena run file `arena.json`: clearing also zeroes each arena run's W-L, and undoing brings it back); undo with "Undo" on the result toast, or pick that package in "Restore from backup". Automatic backups (before clearing, before restoring, before re-judging old matches' opponent archetypes) are pruned oldest-first when the "Backup storage limit (GB)" setting is exceeded (default 2, 0 = unlimited; the newest of each kind is kept); manual backups are never deleted automatically — if the limit is still exceeded, a dialog lists all backups to tick and delete, and "Manage backups…" opens the same dialog at any time. Restoring matches from any backup re-judges the restored records under the current rules, so the pre-re-judge backup cannot undo the re-judge.
- **Uninstall**: uninstall from Windows Settings → Apps or Control Panel (msi or nsis). Ticking "Delete the application data" on the NSIS uninstall page removes `%APPDATA%\HearthMate`, the WebView data folder and the four `HearthMate` entries in Windows Credential Manager (`obsPassword.HearthMate`, `twitchOauth.HearthMate`, `twitchRefresh.HearthMate` (present only after "Connect Twitch") and `httpOverlayToken.HearthMate`); MSI never removes user data. A silent uninstall (`uninstall.exe /S`) has no checkbox; add `/DELETEAPPDATA` for the same effect. Known limitation: for a per-machine install uninstalled by a standard user through an administrator prompt (over-the-shoulder elevation), the administrator's data folder and credentials are the ones removed — the standard user's `%APPDATA%\HearthMate` and credentials stay and must be removed from that account. For a manual full cleanup delete `%APPDATA%\HearthMate\`, `%LOCALAPPDATA%\com.hearthmate.app\` and those credentials. The five `log.config` sections can stay (other trackers use them). So can `FileSizeLimit.Int=-1` under `[Log]` in the Hearthstone folder's `client.config` (HDT / Firestone write the same); delete that line to restore the game's default log cap.
- **Known limitations**: reconnects preserve graveyard history, mechanic counters, opponent hand provenance and imported opponent decks; per-card remaining counts may still differ slightly under unusual timing (the observed live deck count remains authoritative). Collection and pack-opening tracking are not provided (that would need deeper memory data, and HearthMate does not scan the game's collection memory). Redirected spells keep the first positive PLAY target (Lady Liadrin, Chatty Macaw); Lady Darkvein's shadow token does not show a bound spell (Firestone 19.3.2, see [bug.md](bug.md) B001 / B002). Major Hearthstone updates occasionally change the log format or memory layout and need a new HearthMate version. The card database checks for a new build at startup, on manual refresh, and through throttled checks when the observed game build is ahead. While the source has not caught up or cannot be reached, new cards may still show as `#dbfId` on patch day; once the database moves to a new build, the "from the past" set pools are given only when the card table is known to be exactly the verified build (currently 260747; a table fetched through the latest alias with only an estimated build does not count) and stay unavailable until an app update instead of being guessed from the old list. Likewise, cards that are new or changed in a new build have no supplementary mechanics data until an app update, and suggestions, counters and hints that depend on them stay hidden.
- **Disclaimer**: the core features read only Hearthstone's own local log files and public aggregate data. The memory reader (on by default, can be turned off in Settings) accesses the game process read-only through `ReadProcessMemory` — no injection, no memory writes, no playing on your behalf — and may touch the data-mining clause of Blizzard's End User License Agreement, which the first-run guide explains. Blizzard's EULA restricts third-party tools: follow Blizzard's terms of service and assess and accept the risk yourself.

### Development

Requires a Rust toolchain pinned by `rust-toolchain.toml` (`x86_64-pc-windows-msvc` on Windows; a `x86_64-pc-windows-gnu` cross build with mingw-w64 elsewhere covers the standalone `HmReader.exe` from `crates/hm-memory/`, kept for external tools only); Node.js / npm are no longer needed (removed in r15). The main window and overlay also need the `wasm32-unknown-unknown` target and trunk 0.21.14, and packaging needs tauri-cli 2.11.5 (the versions CI installs); before any Cargo build, `./scripts/doctor.ps1` checks the toolchain, components and target, trunk, tauri-cli and GNU gzip, and runs a minimal MSVC link and SDK resource-compile probe. The app itself links `hm-memory` as a library and reads memory on an in-process thread; no sidecar executable ships with the installer.

`cargo tauri dev` runs the app (its `beforeDevCommand` runs `cargo xtask build-ui --dev`, `cargo xtask stage-tauri` and `cargo xtask verify-bundle`; `hm-app` embeds `dist/tauri` at compile time, so for a plain `cargo build` run `cargo xtask build-ui && cargo xtask stage-tauri` first — the main window and the overlay / panel windows are the two `crates/hm-ui` WASM bundles); `cargo tauri build` produces the Windows installers. On Windows, `scripts/start-dev.ps1` (`powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/start-dev.ps1`) runs `cargo tauri dev` after lockfile pre-checks under a native heap-debugger runner, keeping logs and crash dumps in `target/dev-sessions/`; only one dev session runs per workspace. CI: `.github/workflows/rust.yml` (which absorbed the former `ci.yml` on 2026-11-06) runs a per-commit golden bless audit together with the i18n audit, the xtask frontend build chain plus fmt / clippy / test / coverage on Ubuntu, a `x86_64-pc-windows-gnu` cross clippy, the tests on Windows, and a `package` job that runs `cargo tauri build` (msi + nsis) followed by a silent NSIS install, `--smoke`, a golden `--replay` and a silent uninstall; `.github/workflows/release.yml` checks that the seven required checks passed on the tagged commit and re-runs the golden bless audit over the full history before building a draft release; `.github/workflows/windows-verify.yml` only builds the standalone `HmReader.exe` artifact (manual / weekly / `v*` tags) and runs a `cargo deny` dependency audit (also on pushes and PRs to `feat/rust-rewrite` / `master`); `.github/workflows/cascade-smoke-rs.yml` adds two required checks (hm-browser fmt / clippy / test and the Rust cascade smoke in headless Chrome); `.github/workflows/bench.yml` runs the ignored benchmarks weekly, outside the required checks. Local gate steps: `cargo xtask pre-push --list`. An optional local pre-push hook is enabled with `git config core.hooksPath scripts/githooks`. Update checks stay off unless `update-repo` under `[package.metadata.hearthmate]` in `crates/hm-app/Cargo.toml` or the `HEARTHMATE_UPDATE_REPO` env var names an `owner/repo` (the env var wins, and an invalid value turns checks off instead of falling back); even then they run only after the "Check for updates on launch" setting (off by default) is turned on. After dependency changes in `Cargo.lock` or `crates/hm-ui/Cargo.lock`, regenerate `THIRD-PARTY-NOTICES.txt` with `cargo xtask notices` — it lists the msvc runtime crates of hearthmate.exe and the wasm32 runtime crates of the embedded hm-ui WASM bundles in separate sections, plus non-crate components including the NSIS / WiX installer pieces, the Tauri NSIS plugin and the embedded WebView2 bootstrapper (needs `cargo install cargo-about --version 0.9.3 --locked --features cli` and network access; `xtask notices` rejects other versions; `cargo xtask notices --check` verifies the dependency closure without fetching upstream license text). Patch-day maintenance is described in `docs/rust/03-补丁日与规则维护.md`. The browser cascade smoke (hm-browser, `cascade-smoke-rs.yml`) loads the staged `dist/tauri`, so run `cargo xtask build-ui && cargo xtask stage-tauri` and `cargo build --manifest-path crates/hm-browser/Cargo.toml` before `HM_CHROMIUM=<chrome> crates/hm-browser/target/debug/hm-browser cascade-smoke --out target/cascade-smoke`. Checks marked `needs_settings_schema` in `CHECKS` use the host schema. Follow the `export_settings_ui_schema_for_smoke` step in `cascade-smoke-rs.yml` and set `HM_SMOKE_SETTINGS_SCHEMA` to the exported JSON. `W-O6` also reads the `skin-vm-ivory-dark.json` produced by the same export in that directory. Without the schema these checks report `SKIP`. CI fails the export step if the host export fails. The five `D63-HIGHLIGHT-*` browser checks use a capture exported from the real host. Formal G1 and browser CI first compare a fresh host export from the same candidate against that capture.

### License

Code: MIT ([LICENSE](LICENSE)). Data sources and third-party software: [NOTICE](NOTICE), [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
