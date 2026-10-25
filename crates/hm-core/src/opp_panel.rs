//! 构筑对手面板的宿主投影：标题、原型云胜率、区块显隐、预览与告警。
//!
//! [`opp_panel_vm`] 接收 Tracker 的完整快照，以及设置、云统计、预览开关和脱敏后的身份。
//! 宿主帧装配在锁外调用，将投影写入 `AppState.oppPanel`；原型云胜率由 [`cloud_wr_of`] 给出。
//! 只依赖对局快照的字段计算定义在 [`crate::game_view`]，这里重导出旧函数路径供调用方兼容。
//! Tracker 直接依赖该纯计算模块，不经过宿主面板。
//!
//! 契约类型定义在 `hm_contract::opp_panel`。本模块对应历史 TS 的
//! `overlayConstructed/opp.ts`、`shared/lookup.ts` 与 `overlayMath.ts` 的云切片标签；
//! 卡名、图标、逐行文案排列等仍由渲染层读取语义字段后拼装。

pub use hm_contract::opp_panel::*;

// 对局快照的原公开路径保留为重导出，宿主共享同一份统计。
pub use crate::game_view::{
    decorate_board_minion, decorate_effect, decorate_grave, decorate_opp_hand,
    secret_possible_count, sort_secret_candidates,
};

use serde_json::Value;

use crate::deck_panel::{sort_alerts, IngestAlertFlags, PanelAlertVM};
use crate::game_type::is_arena_type;
use crate::jsfmt::js_to_fixed;
use crate::types::{
    CloudArchetypeStat, GameVM, OppArchetypeVM, OppVM, SecretVM, StatusTone, UiText,
};

/* ─────────────────────────── 原型 → 云端环境胜率 ─────────────────────────── */

/// JS 正则 `\s`：`char::is_whitespace`（Unicode White_Space）去掉 U+0085、补上 U+FEFF。
fn js_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// TS `lookupArchetypeStat` 的三级回退：精确 → 全小写 → 小写后每段空白改一个连字符；不反向猜 slug。
/// 键存在就算命中（值是什么由调用方判），与 TS `Object.hasOwn` 同口径（`0` / 空值不穿透到下一级）。
fn lookup_archetype_entry<'m>(
    name: &str,
    map: &'m serde_json::Map<String, Value>,
) -> Option<&'m Value> {
    if name.is_empty() {
        return None;
    }
    if let Some(hit) = map.get(name) {
        return Some(hit);
    }
    let lower = name.to_lowercase();
    if let Some(hit) = map.get(&lower) {
        return Some(hit);
    }
    let mut slug = String::with_capacity(lower.len());
    let mut in_space = false;
    for c in lower.chars() {
        if js_space(c) {
            if !in_space {
                slug.push('-');
            }
            in_space = true;
        } else {
            slug.push(c);
            in_space = false;
        }
    }
    map.get(&slug)
}

/// 云端表里的一条（`CloudArchetypeStat` 的 JSON 形态）；形状不对按查不到。
fn stat_of(entry: &Value) -> Option<CloudArchetypeStat> {
    Some(CloudArchetypeStat {
        wr: entry.get("wr")?.as_f64()?,
        n: entry.get("n")?.as_i64()?,
    })
}

/// 对手原型 → 云端环境胜率（TS `lookupOppArchetypeStat`，IR-G3-01）：`cloud` 是云统计分片（`AppState.cloud` 的 JSON
/// 形态，关着时是 `null`）。云端表以 Firestone 原型 slug 为键：宿主给了 `cloudKey` 就只按键查（稳定口径；查不到即云端
/// 没有这个原型，不再拿显示名去猜——中文显示名按名字永远查不到 slug）；没有键时退回按名字的三级回退。
#[must_use]
pub fn cloud_wr_of(archetype: &OppArchetypeVM, cloud: &Value) -> Option<CloudArchetypeStat> {
    let map = cloud.get("archetypes")?.as_object()?;
    let entry = match archetype.cloud_key.as_deref().filter(|k| !k.is_empty()) {
        Some(key) => map.get(key),
        None => lookup_archetype_entry(&archetype.name, map),
    }?;
    stat_of(entry)
}

/* ─────────────────────────── 对手面板 VM ─────────────────────────── */

/// [`opp_panel_vm`] 读的设置开关（宿主读下发给渲染层的那份脱敏设置分片——都不是密钥）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OppPanelFlags {
    /// `uiMode === 'expert'`
    pub expert: bool,
    pub show_secrets: bool,
    pub show_grave: bool,
    pub show_effects: bool,
    pub show_play_order: bool,
    pub show_opp_deck_guess: bool,
    pub overlay_preview: bool,
}

impl OppPanelFlags {
    /// 从设置的 JSON 形态取；缺键 / 类型不符按 `false`（`uiMode` 缺省按普通模式）。
    #[must_use]
    pub fn from_settings_json(settings: &Value) -> Self {
        let flag = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(false);
        OppPanelFlags {
            expert: settings.get("uiMode").and_then(Value::as_str) == Some("expert"),
            show_secrets: flag("showSecrets"),
            show_grave: flag("showGrave"),
            show_effects: flag("showEffects"),
            show_play_order: flag("showPlayOrder"),
            show_opp_deck_guess: flag("showOppDeckGuess"),
            overlay_preview: flag("overlayPreview"),
        }
    }
}

/// 构筑云统计的切片（`CloudVM.constructed` 的四项）：副标题提示里「Firestone · 标准 · 传说–钻石 · 本补丁」那一行的变量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CloudSlice<'a> {
    pub source: &'a str,
    pub format: &'a str,
    pub rank: &'a str,
    pub time: &'a str,
}

/// 对象里一个字符串字段；缺 / 不是字符串按空串（TS 把空值写成 `''`）。
fn str_field<'v>(obj: &'v serde_json::Map<String, Value>, key: &str) -> &'v str {
    obj.get(key).and_then(Value::as_str).unwrap_or("")
}

impl<'a> CloudSlice<'a> {
    /// 从云统计分片（`AppState.cloud` 的 JSON 形态）取；没有 `constructed`（云统计关着 / 还没拉到）时 `None`。
    #[must_use]
    pub fn from_cloud_json(cloud: &'a Value) -> Option<Self> {
        let c = cloud.get("constructed")?.as_object()?;
        Some(CloudSlice {
            source: str_field(c, "source"),
            format: str_field(c, "format"),
            rank: str_field(c, "rank"),
            time: str_field(c, "time"),
        })
    }
}

/// [`opp_panel_vm`] 的输入：本帧已叠好（历史交手 / 云端胜率 / 主播脱敏之后）的几片 + 构筑云统计切片 + 设置开关。
#[derive(Debug, Clone, Copy)]
pub struct OppPanelInput<'a> {
    pub opp: &'a OppVM,
    pub secrets: Option<&'a SecretVM>,
    pub game: &'a GameVM,
    /// 构筑云统计切片（[`CloudSlice::from_cloud_json`]）；只在原型查到云端胜率时用
    pub slice: Option<CloudSlice<'a>>,
    pub flags: OppPanelFlags,
    /// 「整局视图可能不可信」三条告警的判定输入（`IngestAlertFlags::of(game, hs)`，与卡组面板 / 战棋面板告警行同一份；r14）
    pub ingest: IngestAlertFlags,
}

/// 本帧的对手面板（`AppState.oppPanel`）。纯函数：同输入同输出、不读时钟。
#[must_use]
pub fn opp_panel_vm(input: &OppPanelInput<'_>) -> OppPanelVM {
    let opp = input.opp;
    let (chips, sub_tip) = header(opp, input.slice);
    let (hand_count, mulligan) = hand_head(opp);
    let has_guess = opp.guess.as_ref().is_some_and(|g| !g.is_empty());
    let flags = input.flags;
    let sections = OppPanelSectionsVM {
        // 普通模式只回答「对手打出过什么」：奥秘候选搬去贴屏浮窗
        secrets: flags.expert && flags.show_secrets,
        // TS `gravePanelVisible`：墓地不是专家专属，普通模式（含「简洁」档）必显
        grave: !flags.expert || flags.show_grave,
        effects: flags.show_effects,
        play_order: flags.show_play_order,
        // TS `oppDeckGuessVisible`
        guess: flags.show_opp_deck_guess && (opp.deck_imported || has_guess),
    };
    // WP-4A / F1-09：宿主给了逐张概率 = 这一段是推测，不让百分比冒充确定结论
    let guess_inferred = !opp.deck_imported
        && opp
            .guess
            .as_ref()
            .is_some_and(|g| g.iter().any(|c| c.prob.is_some()));
    OppPanelVM {
        chips,
        sub_tip,
        hand_count,
        mulligan,
        alerts: opp_alerts(opp, sections.guess),
        ingest_alerts: ingest_alerts(input.ingest),
        // TS 只在推测段显示时建这枚分节标题
        guess_tip: if sections.guess {
            guess_tip(opp, guess_inferred)
        } else {
            None
        },
        sections,
        guess_inferred,
        secrets: secrets_section(input),
    }
}

/// 对手面板自己的告警（TS `opp.ts` `buildOppBody` 657–660）：牌库推测段显示时，导入了对手卡组但模型不可信 →
/// 「推算不可靠」（unknown；不再在列表里占一行 `.placeholder`，合并进告警行）。
fn opp_alerts(opp: &OppVM, guess_shown: bool) -> Option<Vec<PanelAlertVM>> {
    (guess_shown && opp.deck_imported && !opp.deck_model_reliable).then(|| {
        vec![PanelAlertVM {
            tone: StatusTone::Unknown,
            text: UiText::key("overlay.oppDeckGuessUnreliable"),
        }]
    })
}

/// 对手面板要带的整局告警（TS `opp.ts` `oppIngestAlerts` 124–134 → `ingestAlertKeys`；排序同 `renderAlertLine` 的
/// `ALERT_RANK`）。「接不接」（独立对手窗 / 卡组面板被热键收起）是窗口里的会话状态，留给渲染层；这里恒按本帧事实给。
fn ingest_alerts(ingest: IngestAlertFlags) -> Option<Vec<PanelAlertVM>> {
    let mut alerts = ingest.alerts();
    sort_alerts(&mut alerts);
    (!alerts.is_empty()).then_some(alerts)
}

/// 牌库推测分节标题的键值提示（TS `opp.ts` `buildOppBody` 606–627 的 `sepTip`）：原型置信度
/// （`Math.round(confidence × 100)`，有才给）；「推测」时再给依据（本机样本局数 > 0 写复数句，否则「核心牌先验」）。
fn guess_tip(opp: &OppVM, inferred: bool) -> Option<Vec<OppKvRowVM>> {
    let archetype = opp.archetype.as_ref();
    let mut rows = Vec::new();
    if let Some(confidence) = archetype.and_then(|a| a.confidence) {
        let n = js_round(confidence * 100.0) as i64;
        rows.push(OppKvRowVM {
            key: UiText::key("overlay.oppDeckGuess"),
            value: UiText::with_vars(
                "overlay.archetypeConfidence",
                [("n", UiText::raw(n.to_string()))],
            ),
        });
    }
    if inferred {
        let games = archetype.and_then(|a| a.history_games).unwrap_or(0);
        let no_vars: [(&'static str, UiText); 0] = [];
        rows.push(OppKvRowVM {
            key: UiText::key("overlay.guessInferred"),
            value: if games > 0 {
                UiText::plural("overlay.guessBasis", games, no_vars)
            } else {
                UiText::key("overlay.guessBasisCore")
            },
        });
    }
    (!rows.is_empty()).then_some(rows)
}

/// JS `Math.round`：恰好一半时朝 +∞（Rust `round` 是远离 0）。
fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

fn chip(kind: OppSubChipKind, text: UiText, prio: i64) -> OppSubChipVM {
    OppSubChipVM { kind, text, prio }
}

/// 悬浮层 `tEnum('class', klass)`（`overlay/panel.ts` `i18nEnumValue`）：键 `class.<KLASS>`，缺键回退原文。
fn class_text(klass: &str) -> UiText {
    UiText::key(format!("class.{klass}")).or_missing(UiText::raw(klass))
}

/// BattleTag 的昵称段（`#` 之前）。
fn battle_tag_nick(name: &str) -> &str {
    name.split('#').next().unwrap_or_default()
}

/// 疑似套路的标签：`fmtOr('overlay.archetypeCount', '{label} ({n})', …)`，label 在存疑时换「（存疑）」那一句——
/// 并列第一的猜测不能冒充结论。
fn archetype_label(archetype: &OppArchetypeVM) -> UiText {
    let name = || [("name", UiText::raw(archetype.name.clone()))];
    let label = if archetype.ambiguous == Some(true) {
        UiText::with_vars("overlay.archetypeAmbiguous", name())
    } else {
        UiText::with_vars("overlay.archetype", name())
    };
    let n = archetype.matched_count.to_string();
    let fallback = UiText::join(vec![label.clone(), UiText::raw(format!(" ({n})"))], "");
    UiText::with_vars(
        "overlay.archetypeCount",
        [("label", label), ("n", UiText::raw(n))],
    )
    .or_missing(fallback)
}

/// 云统计切片值（段位 / 时间窗）→ 文案键（TS `overlayMath.ts` `CLOUD_SLICE_I18N`）；表里没有的原样回显。
const CLOUD_SLICE_I18N: [(&str, &str); 15] = [
    ("legend-diamond", "slice.legend-diamond"),
    ("legend", "slice.legend"),
    ("diamond", "rank.diamond"),
    ("platinum", "rank.platinum"),
    ("gold", "rank.gold"),
    ("silver", "rank.silver"),
    ("bronze", "rank.bronze"),
    ("last-patch", "slice.last-patch"),
    ("past-seven", "slice.past-seven"),
    ("past-three", "slice.past-three"),
    ("current-season", "slice.current-season"),
    ("past-3", "slice.past-3"),
    ("past-7", "slice.past-7"),
    ("past-20", "slice.past-20"),
    ("mmr-100", "slice.mmr-100"),
];

/// 构筑格式 slug → 与主窗同一组 `ft.*` 文案（TS `CLOUD_FORMAT_I18N`）。
const CLOUD_FORMAT_I18N: [(&str, &str); 4] = [
    ("standard", "ft.FT_STANDARD"),
    ("wild", "ft.FT_WILD"),
    ("classic", "ft.FT_CLASSIC"),
    ("twist", "ft.FT_TWIST"),
];

/// TS `cloudSliceLabel` / `cloudFormatLabel`：空值写空串；表里有的走文案键（缺键回退原文），没有的原样。
fn table_label(table: &[(&str, &str)], value: &str) -> UiText {
    if value.is_empty() {
        return UiText::raw("");
    }
    match table.iter().find(|(slug, _)| *slug == value) {
        Some((_, key)) => UiText::key(*key).or_missing(UiText::raw(value)),
        None => UiText::raw(value),
    }
}

/// 头部副标题：chip（§6.7 行 2：职业 / 昵称 / 疑似套路 / 历史交手；放不下时先删推断类，职业 / 昵称是对局事实，
/// 留到最后——D2-04）与完整提示（各段 ` · ` 连接，存疑说明、云端环境胜率与切片各占一行）。
fn header(opp: &OppVM, slice: Option<CloudSlice<'_>>) -> (Vec<OppSubChipVM>, Option<UiText>) {
    let mut chips = Vec::new();
    let mut parts = Vec::new();
    if let Some(klass) = opp.klass.as_deref().filter(|k| !k.is_empty()) {
        let text = class_text(klass);
        chips.push(chip(OppSubChipKind::Klass, text.clone(), 4));
        parts.push(text);
    }
    if let Some(nick) = opp
        .name
        .as_deref()
        .map(battle_tag_nick)
        .filter(|n| !n.is_empty())
    {
        chips.push(chip(OppSubChipKind::Name, UiText::raw(nick), 3));
        parts.push(UiText::raw(nick));
    }
    let archetype = opp.archetype.as_ref();
    if let Some(a) = archetype {
        let label = archetype_label(a);
        parts.push(label.clone());
        chips.push(chip(OppSubChipKind::Archetype, label, 1));
    }
    if let Some(history) = &opp.history {
        let wl = || {
            [
                ("w", UiText::raw(history.wins.to_string())),
                ("l", UiText::raw(history.losses.to_string())),
            ]
        };
        // 完整句进提示；chip 里是短版（英文全句在 280px 面板的副标题里放不下，UI-16）
        parts.push(UiText::with_vars("overlay.rematch", wl()));
        chips.push(chip(
            OppSubChipKind::History,
            UiText::with_vars("overlay.rematchShort", wl()),
            2,
        ));
    }

    let mut lines = Vec::new();
    if !parts.is_empty() {
        lines.push(UiText::join(parts, " · "));
    }
    if archetype.is_some_and(|a| a.ambiguous == Some(true)) {
        lines.push(UiText::key("overlay.archetypeAmbiguousTip"));
    }
    if let Some(stat) = archetype.and_then(|a| a.cloud_wr.as_ref()) {
        lines.push(UiText::with_vars(
            "cloud.archetypeWrSample",
            [
                ("wr", UiText::raw(js_to_fixed(stat.wr, 1))),
                ("n", UiText::raw(stat.n.to_string())),
            ],
        ));
        if let Some(s) = slice {
            lines.push(UiText::with_vars(
                "cloud.slice",
                [
                    ("source", UiText::raw(s.source)),
                    ("format", table_label(&CLOUD_FORMAT_I18N, s.format)),
                    ("rank", table_label(&CLOUD_SLICE_I18N, s.rank)),
                    ("time", table_label(&CLOUD_SLICE_I18N, s.time)),
                ],
            ));
        }
    }
    let tip = (!lines.is_empty()).then(|| UiText::join(lines, "\n"));
    (chips, tip)
}

/// 对手手牌分区标题上的两样（只在有手牌行时出——空手牌整段不出，不留空标题）：
/// - 「已知 M / N」（IR2-F-19）：总数以 `handSize` 为准，逐张列表漏了牌（重连、日志缺口）才写；一致时不写，
///   手牌总数只在头部胶囊写一次；
/// - 「调度换 N 张」：真换过才出，0 张不占位。
fn hand_head(opp: &OppVM) -> (Option<UiText>, Option<UiText>) {
    if opp.hand.is_empty() {
        return (None, None);
    }
    let known = len_i64(opp.hand.len());
    let total = opp.hand_size.max(known);
    let count = (known < total).then(|| {
        UiText::with_vars(
            "overlay.oppHandKnownOf",
            [
                ("m", UiText::raw(known.to_string())),
                ("n", UiText::raw(total.to_string())),
            ],
        )
    });
    let mulligan = (opp.mulligan_count > 0).then(|| {
        UiText::with_vars(
            "overlay.oppHandMulligan",
            [("n", UiText::raw(opp.mulligan_count.to_string()))],
        )
    });
    (count, mulligan)
}

/// 奥秘助手区块（TS `secretSection` + `renderSecretCandidates` 的显示门）。
///
/// - 演示数据（TS `secretsUseDemo`）：不在对局、开了预览、又没有真实奥秘——标题加「(预览示例)」；
/// - 竞技场局：候选按本赛季竞技场池收（B2-05），标题加「(竞技场池)」说明口径与天梯不同（IR-F-11）；
/// - 「可能 x/y」：候选非空才出；
/// - 贴屏浮窗门：对手场上仍有未破的奥秘（为 0 说明候选池只是残留）、且有已确认或候选的牌。
fn secrets_section(input: &OppPanelInput<'_>) -> Option<OppSecretsVM> {
    let demo = !input.game.in_game && input.flags.overlay_preview && input.secrets.is_none();
    let (count, possible, total) = if demo {
        (
            DEMO_SECRET_COUNT,
            len_i64(DEMO_SECRETS.iter().filter(|d| d.possible).count()),
            len_i64(DEMO_SECRETS.len()),
        )
    } else {
        let live = input.secrets?;
        (
            live.count,
            secret_possible_count(&live.candidates),
            len_i64(live.candidates.len()),
        )
    };
    let mut title = vec![
        UiText::key("overlay.secrets"),
        UiText::raw(format!(" ×{count}")),
    ];
    let note = if demo {
        Some("overlay.secretsDemoNote")
    } else if is_arena_type(input.game.game_type.as_deref()) {
        Some("overlay.secretsArenaNote")
    } else {
        None
    };
    if let Some(note) = note {
        title.push(UiText::raw(" "));
        title.push(UiText::key(note));
    }
    let float_ready = !demo
        && input.secrets.is_some_and(|s| {
            s.count > 0
                && (s.known.as_ref().is_some_and(|k| !k.is_empty()) || !s.candidates.is_empty())
        });
    Some(OppSecretsVM {
        title: UiText::join(title, ""),
        possible: (total > 0).then(|| {
            UiText::with_vars(
                "overlay.secretsPossible",
                [
                    ("x", UiText::raw(possible.to_string())),
                    ("y", UiText::raw(total.to_string())),
                ],
            )
        }),
        demo,
        float_ready,
    })
}

fn len_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        CardLiteVM, OppGuessCardVM, OppHandCardVM, OppHandOrigin, OppHistoryVM, SecretCardVM,
    };
    use serde_json::json;

    fn raw(s: &str) -> UiText {
        UiText::raw(s)
    }

    fn hand_card(turn: i64, origin: OppHandOrigin) -> OppHandCardVM {
        OppHandCardVM {
            turn,
            origin,
            ..OppHandCardVM::default()
        }
    }

    fn cand(id: &str, possible: bool) -> SecretCardVM {
        SecretCardVM {
            card_id: id.into(),
            possible,
            ..SecretCardVM::default()
        }
    }

    /* ── 原型 → 云端胜率：sharedModules.test.ts「IR-G3-02 / IR-G3-01」逐条平移 ── */

    fn stat(wr: f64, n: i64) -> CloudArchetypeStat {
        CloudArchetypeStat { wr, n }
    }

    fn arch(name: &str, cloud_key: Option<&str>) -> OppArchetypeVM {
        OppArchetypeVM {
            name: name.into(),
            matched_count: 3,
            cloud_key: cloud_key.map(str::to_owned),
            ..OppArchetypeVM::default()
        }
    }

    #[test]
    fn archetype_lookup_falls_back_three_levels() {
        let cloud = json!({ "archetypes": {
            "Aggro Druid": { "wr": 1.0, "n": 1 },
            "big-shaman": { "wr": 2.0, "n": 2 },
            "zero": { "wr": 0.0, "n": 0 },
        }});
        let by_name = |name: &str| cloud_wr_of(&arch(name, None), &cloud);
        assert_eq!(by_name("Aggro Druid"), Some(stat(1.0, 1)));
        assert_eq!(by_name("BIG-SHAMAN"), Some(stat(2.0, 2)), "小写");
        assert_eq!(by_name("Big Shaman"), Some(stat(2.0, 2)), "空白改连字符");
        assert_eq!(
            by_name("Big \u{3000}\t Shaman"),
            Some(stat(2.0, 2)),
            "一段空白只换一个连字符"
        );
        assert_eq!(by_name("zero"), Some(stat(0.0, 0)), "0 不当「没有」");
        assert_eq!(by_name("big_shaman"), None, "不反向猜 slug");
        assert_eq!(by_name("constructor"), None);
        assert_eq!(by_name("__proto__"), None);
        assert_eq!(by_name(""), None);
        assert_eq!(
            cloud_wr_of(&arch("Aggro Druid", None), &Value::Null),
            None,
            "云统计关着"
        );
        assert_eq!(cloud_wr_of(&arch("Aggro Druid", None), &json!({})), None);
    }

    #[test]
    fn cloud_key_is_the_only_lookup_when_given() {
        let cloud = json!({ "archetypes": { "treant-druid": { "wr": 55.0, "n": 1000 } } });
        assert_eq!(
            cloud_wr_of(&arch("攻击德（树人德）", Some("treant-druid")), &cloud),
            Some(stat(55.0, 1000))
        );
        assert_eq!(
            cloud_wr_of(&arch("Treant Druid", Some("other")), &cloud),
            None
        );
        assert_eq!(
            cloud_wr_of(&arch("Treant Druid", None), &cloud),
            Some(stat(55.0, 1000)),
            "旧数据没有键时退回按名字"
        );
        // 形状不对的条目按查不到（不冒充 0）
        let broken = json!({ "archetypes": { "x": { "wr": "55" } } });
        assert_eq!(cloud_wr_of(&arch("x", None), &broken), None);
    }

    /* ── 头部：overlayOppDom (2) 存疑套路 / overlayOppArchetypeCloudDom 云端胜率 ── */

    fn input<'a>(opp: &'a OppVM, game: &'a GameVM, flags: OppPanelFlags) -> OppPanelInput<'a> {
        OppPanelInput {
            opp,
            secrets: None,
            game,
            slice: None,
            flags,
            ingest: IngestAlertFlags::default(),
        }
    }

    #[test]
    fn header_chips_follow_dom_order_and_prio() {
        let opp = OppVM {
            klass: Some("MAGE".into()),
            name: Some("Foo#1234".into()),
            archetype: Some(OppArchetypeVM {
                ambiguous: Some(true),
                ..arch("奇迹贼", None)
            }),
            history: Some(OppHistoryVM { wins: 3, losses: 2 }),
            ..OppVM::default()
        };
        let game = GameVM::default();
        let vm = opp_panel_vm(&input(&opp, &game, OppPanelFlags::default()));
        let kinds: Vec<(OppSubChipKind, i64)> = vm.chips.iter().map(|c| (c.kind, c.prio)).collect();
        assert_eq!(
            kinds,
            [
                (OppSubChipKind::Klass, 4),
                (OppSubChipKind::Name, 3),
                (OppSubChipKind::Archetype, 1),
                (OppSubChipKind::History, 2),
            ]
        );
        assert_eq!(
            vm.chips[0].text,
            UiText::key("class.MAGE").or_missing(raw("MAGE"))
        );
        assert_eq!(vm.chips[1].text, raw("Foo"), "昵称只取 BattleTag 的 # 之前");
        let ambiguous = UiText::with_vars("overlay.archetypeAmbiguous", [("name", raw("奇迹贼"))]);
        let label = UiText::with_vars(
            "overlay.archetypeCount",
            [("label", ambiguous.clone()), ("n", raw("3"))],
        )
        .or_missing(UiText::join(vec![ambiguous, raw(" (3)")], ""));
        assert_eq!(vm.chips[2].text, label);
        let wl = || [("w", raw("3")), ("l", raw("2"))];
        assert_eq!(
            vm.chips[3].text,
            UiText::with_vars("overlay.rematchShort", wl())
        );
        // 完整提示：首行各段 ` · ` 连接（历史交手写全句），存疑说明另起一行；云统计没开不写胜率
        let tip = vm.sub_tip.expect("有提示");
        assert_eq!(
            tip,
            UiText::join(
                vec![
                    UiText::join(
                        vec![
                            UiText::key("class.MAGE").or_missing(raw("MAGE")),
                            raw("Foo"),
                            label,
                            UiText::with_vars("overlay.rematch", wl()),
                        ],
                        " · "
                    ),
                    UiText::key("overlay.archetypeAmbiguousTip"),
                ],
                "\n"
            )
        );
    }

    #[test]
    fn header_tip_carries_cloud_winrate_and_slice() {
        let opp = OppVM {
            archetype: Some(OppArchetypeVM {
                cloud_wr: Some(stat(55.0, 1000)),
                ..arch("攻击德（树人德）", Some("treant-druid"))
            }),
            ..OppVM::default()
        };
        let game = GameVM::default();
        let cloud = json!({ "constructed": {
            "source": "Firestone", "format": "standard", "rank": "legend-diamond", "time": "past-20x",
        }});
        let vm = opp_panel_vm(&OppPanelInput {
            slice: CloudSlice::from_cloud_json(&cloud),
            ..input(&opp, &game, OppPanelFlags::default())
        });
        let tip = vm.sub_tip.expect("有提示");
        let lines = tip.parts.expect("分行");
        assert_eq!(lines.len(), 3, "原型名 / 环境胜率 / 切片");
        assert_eq!(
            lines[1],
            UiText::with_vars(
                "cloud.archetypeWrSample",
                [("wr", raw("55.0")), ("n", raw("1000"))]
            )
        );
        assert_eq!(
            lines[2],
            UiText::with_vars(
                "cloud.slice",
                [
                    ("source", raw("Firestone")),
                    (
                        "format",
                        UiText::key("ft.FT_STANDARD").or_missing(raw("standard"))
                    ),
                    (
                        "rank",
                        UiText::key("slice.legend-diamond").or_missing(raw("legend-diamond"))
                    ),
                    // 表里没有的值原样回显
                    ("time", raw("past-20x")),
                ]
            )
        );
        // 没有构筑切片时只写胜率行；查不到胜率时连切片也不写
        let no_slice = opp_panel_vm(&input(&opp, &game, OppPanelFlags::default()));
        assert_eq!(
            no_slice.sub_tip.and_then(|t| t.parts).map(|p| p.len()),
            Some(2)
        );
        let plain = OppVM {
            archetype: Some(arch("攻击德", None)),
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&OppPanelInput {
            slice: CloudSlice::from_cloud_json(&cloud),
            ..input(&plain, &game, OppPanelFlags::default())
        });
        assert_eq!(vm.sub_tip.and_then(|t| t.parts).map(|p| p.len()), Some(1));
        // 空对手：没有 chip、没有提示
        let empty = opp_panel_vm(&input(&OppVM::default(), &game, OppPanelFlags::default()));
        assert!(empty.chips.is_empty());
        assert_eq!(empty.sub_tip, None);
        assert_eq!(CloudSlice::from_cloud_json(&Value::Null), None);
    }

    /* ── 手牌分区：overlayOppDom ④⑤⑦（调度换牌数 / 空手牌不出 / 已知 M-N） ── */

    #[test]
    fn hand_count_and_mulligan_only_with_hand_rows() {
        let game = GameVM::default();
        let opp = OppVM {
            hand_size: 3,
            mulligan_count: 2,
            hand: vec![hand_card(1, OppHandOrigin::Drawn)],
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&input(&opp, &game, OppPanelFlags::default()));
        assert_eq!(
            vm.hand_count,
            Some(UiText::with_vars(
                "overlay.oppHandKnownOf",
                [("m", raw("1")), ("n", raw("3"))]
            ))
        );
        assert_eq!(
            vm.mulligan,
            Some(UiText::with_vars(
                "overlay.oppHandMulligan",
                [("n", raw("2"))]
            ))
        );
        // 逐张与总数一致：不写计数（总数只在头部胶囊写一次）；没换牌不占位
        let even = OppVM {
            hand_size: 1,
            hand: vec![hand_card(1, OppHandOrigin::Drawn)],
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&input(&even, &game, OppPanelFlags::default()));
        assert_eq!((vm.hand_count, vm.mulligan), (None, None));
        // 没有手牌行：整段不出，计数与调度标签都缺省
        let empty = OppVM {
            hand_size: 4,
            mulligan_count: 1,
            ..OppVM::default()
        };
        let vm = opp_panel_vm(&input(&empty, &game, OppPanelFlags::default()));
        assert_eq!((vm.hand_count, vm.mulligan), (None, None));
    }

    /* ── 区块显隐：overlayCounters.test.ts（gravePanelVisible / oppDeckGuessVisible）+ buildOppBody ── */

    #[test]
    fn sections_follow_mode_and_switches() {
        let game = GameVM::default();
        let guess = |prob: Option<f64>| {
            Some(vec![OppGuessCardVM {
                card_id: "G".into(),
                prob,
                ..OppGuessCardVM::default()
            }])
        };
        let all_on = OppPanelFlags {
            show_secrets: true,
            show_grave: false,
            show_effects: true,
            show_play_order: true,
            show_opp_deck_guess: true,
            ..OppPanelFlags::default()
        };
        let opp = OppVM {
            guess: guess(Some(0.4)),
            ..OppVM::default()
        };
        let normal = opp_panel_vm(&input(&opp, &game, all_on)).sections;
        assert_eq!(
            normal,
            OppPanelSectionsVM {
                secrets: false,
                grave: true,
                effects: true,
                play_order: true,
                guess: true,
            },
            "普通模式：奥秘助手不进面板，墓地关开关也显示"
        );
        let expert = opp_panel_vm(&input(
            &opp,
            &game,
            OppPanelFlags {
                expert: true,
                ..all_on
            },
        ))
        .sections;
        assert!(expert.secrets);
        assert!(!expert.grave, "专家模式才认 showGrave");
        let expert_grave = OppPanelFlags {
            expert: true,
            show_grave: true,
            ..all_on
        };
        assert!(
            opp_panel_vm(&input(&opp, &game, expert_grave))
                .sections
                .grave
        );
        // oppDeckGuessVisible(true, false) === false：既没导入也没推测行
        let bare = OppVM::default();
        assert!(!opp_panel_vm(&input(&bare, &game, all_on)).sections.guess);
        let imported = OppVM {
            deck_imported: true,
            ..OppVM::default()
        };
        assert!(
            opp_panel_vm(&input(&imported, &game, all_on))
                .sections
                .guess
        );
        let off = OppPanelFlags {
            show_opp_deck_guess: false,
            ..all_on
        };
        assert!(!opp_panel_vm(&input(&imported, &game, off)).sections.guess);
        // 推测标签：未导入且宿主给了逐张概率
        assert!(opp_panel_vm(&input(&opp, &game, all_on)).guess_inferred);
        let core_only = OppVM {
            guess: guess(None),
            ..OppVM::default()
        };
        assert!(!opp_panel_vm(&input(&core_only, &game, all_on)).guess_inferred);
        let imported_with_prob = OppVM {
            deck_imported: true,
            guess: guess(Some(0.4)),
            ..OppVM::default()
        };
        assert!(!opp_panel_vm(&input(&imported_with_prob, &game, all_on)).guess_inferred);
    }

    /* ── r14 告警行：opp.ts `buildOppBody` 657–660（推算不可靠）+ 124–134 `oppIngestAlerts`（整局告警） ── */

    /// 「推算不可靠」：推测段显示（`oppDeckGuessVisible`）、导入了对手卡组、模型不可信三者同时才有；色档 unknown。
    /// 平移 `overlayOppDom` 的 opp.ts 末尾分支（hm-ui 过渡读法 `guess::unreliable_alert` 同式）。
    #[test]
    fn unreliable_guess_alert_needs_shown_imported_and_unreliable() {
        let game = GameVM::default();
        let guess_on = OppPanelFlags {
            show_opp_deck_guess: true,
            ..OppPanelFlags::default()
        };
        let imported = OppVM {
            deck_imported: true,
            deck_model_reliable: false,
            ..OppVM::default()
        };
        assert_eq!(
            opp_panel_vm(&input(&imported, &game, guess_on)).alerts,
            Some(vec![PanelAlertVM {
                tone: StatusTone::Unknown,
                text: UiText::key("overlay.oppDeckGuessUnreliable"),
            }])
        );
        // 模型可信：不报
        let reliable = OppVM {
            deck_model_reliable: true,
            ..imported.clone()
        };
        assert_eq!(
            opp_panel_vm(&input(&reliable, &game, guess_on)).alerts,
            None
        );
        // 推测段关着（showOppDeckGuess 关）：段不出、告警也不出（TS 在段内 push）
        assert_eq!(
            opp_panel_vm(&input(&imported, &game, OppPanelFlags::default())).alerts,
            None
        );
        // 没导入：推测行的「不可靠」不是这一条
        let guessing = OppVM {
            guess: Some(vec![OppGuessCardVM::default()]),
            ..OppVM::default()
        };
        assert_eq!(
            opp_panel_vm(&input(&guessing, &game, guess_on)).alerts,
            None
        );
    }

    /// 整局告警：`ingestAlertKeys` 出处序（本地玩家未解析 err → 追赶丢事件 warn → 日志摄入异常 err）按
    /// `ALERT_RANK` 稳定排好（err 两条保持出处序在前、warn 在后），与 `DeckPanelVM.alerts` 里那三条逐字相同；
    /// 一条都没有时缺省。平移 `overlayR5Dom` IR-F-07-r1 / `overlaySoloEntryDom` IR-F-07 的告警内容
    /// （接不接归渲染层）。
    #[test]
    fn ingest_alerts_are_ranked_and_match_the_deck_panel_three() {
        let game = GameVM::default();
        let opp = OppVM::default();
        let all = IngestAlertFlags {
            local_unresolved: true,
            pending_overflow: true,
            log_ingest: true,
        };
        let vm = opp_panel_vm(&OppPanelInput {
            ingest: all,
            ..input(&opp, &game, OppPanelFlags::default())
        });
        let got: Vec<(StatusTone, Option<String>)> = vm
            .ingest_alerts
            .expect("三条都在")
            .into_iter()
            .map(|a| (a.tone, a.text.key))
            .collect();
        assert_eq!(
            got,
            [
                (StatusTone::Err, Some("overlay.localUnresolved".to_string())),
                (StatusTone::Err, Some("overlay.logIngest".to_string())),
                (
                    StatusTone::Warn,
                    Some("overlay.pendingOverflow".to_string())
                ),
            ]
        );
        // 只有追赶丢事件一条
        let vm = opp_panel_vm(&OppPanelInput {
            ingest: IngestAlertFlags {
                pending_overflow: true,
                ..IngestAlertFlags::default()
            },
            ..input(&opp, &game, OppPanelFlags::default())
        });
        assert_eq!(vm.ingest_alerts.map(|a| a.len()), Some(1), "单条也照给");
        // 没有告警：缺省（不是空表）
        assert_eq!(
            opp_panel_vm(&input(&opp, &game, OppPanelFlags::default())).ingest_alerts,
            None
        );
        // 判定输入与卡组面板同一份：`of(game, hs)` 读 game.localUnresolved / inGame + pendingOverflow / hs.logIngestError
        let live = GameVM {
            in_game: true,
            local_unresolved: Some(true),
            pending_overflow: Some(true),
            ..GameVM::default()
        };
        let hs = crate::types::HsVM {
            log_ingest_error: Some("boom".to_string()),
            ..crate::types::HsVM::default()
        };
        assert_eq!(IngestAlertFlags::of(&live, &hs), all);
    }

    /* ── r14 推测分节提示：opp.ts `buildOppBody` 606–627 的 `sepTip` ── */

    /// 置信度行：`Math.round(confidence × 100)`（0.825 → 83，JS 平局朝 +∞）；「推测」行：本机样本局数 > 0 写
    /// `fmtPlural('overlay.guessBasis', games)`，否则 `overlay.guessBasisCore`；两行都没有、或推测段不显示时缺省。
    /// 平移 `overlayOppGuessDom` ①（hm-ui 过渡读法 `guess::guess_sep_tip` 同式）。
    #[test]
    fn guess_tip_rows_follow_confidence_and_basis() {
        let game = GameVM::default();
        let guess_on = OppPanelFlags {
            show_opp_deck_guess: true,
            ..OppPanelFlags::default()
        };
        let guess = |prob: Option<f64>| {
            Some(vec![OppGuessCardVM {
                card_id: "G".into(),
                prob,
                ..OppGuessCardVM::default()
            }])
        };
        let archetype = |confidence: Option<f64>, games: Option<i64>| OppArchetypeVM {
            confidence,
            history_games: games,
            ..arch("奥秘法", None)
        };
        let inferred = |a: OppArchetypeVM| OppVM {
            archetype: Some(a),
            guess: guess(Some(0.4)),
            ..OppVM::default()
        };
        let conf_row = |n: &str| OppKvRowVM {
            key: UiText::key("overlay.oppDeckGuess"),
            value: UiText::with_vars("overlay.archetypeConfidence", [("n", raw(n))]),
        };
        let no_vars: [(&'static str, UiText); 0] = [];
        let basis_row = |value: UiText| OppKvRowVM {
            key: UiText::key("overlay.guessInferred"),
            value,
        };

        let opp = inferred(archetype(Some(0.825), Some(9)));
        let vm = opp_panel_vm(&input(&opp, &game, guess_on));
        assert!(vm.guess_inferred);
        assert_eq!(
            vm.guess_tip,
            Some(vec![
                conf_row("83"),
                basis_row(UiText::plural("overlay.guessBasis", 9, no_vars)),
            ])
        );
        // 没有本机样本局：核心牌先验
        let opp = inferred(archetype(Some(0.5), None));
        assert_eq!(
            opp_panel_vm(&input(&opp, &game, guess_on)).guess_tip,
            Some(vec![
                conf_row("50"),
                basis_row(UiText::key("overlay.guessBasisCore")),
            ])
        );
        // 旧口径（只给核心牌、没有概率）：不是推测，只剩置信度行
        let legacy = OppVM {
            archetype: Some(archetype(Some(0.3), Some(4))),
            guess: guess(None),
            ..OppVM::default()
        };
        assert_eq!(
            opp_panel_vm(&input(&legacy, &game, guess_on)).guess_tip,
            Some(vec![conf_row("30")])
        );
        // 没有置信度也不是推测：两行都没有 → 缺省
        let bare = OppVM {
            archetype: Some(archetype(None, Some(4))),
            guess: guess(None),
            ..OppVM::default()
        };
        assert_eq!(opp_panel_vm(&input(&bare, &game, guess_on)).guess_tip, None);
        // 推测段不显示：不给
        let opp = inferred(archetype(Some(0.825), Some(9)));
        assert_eq!(
            opp_panel_vm(&input(&opp, &game, OppPanelFlags::default())).guess_tip,
            None
        );
        assert_eq!(js_round(82.5), 83.0);
        assert_eq!(js_round(-0.5), 0.0);
    }

    /* ── 奥秘助手：overlayCounters.test.ts「secretsUseDemo」+ secretSection 标题 + overlayBoard 浮窗门 ── */

    #[test]
    fn secrets_demo_only_out_of_game_with_preview() {
        let preview = OppPanelFlags {
            overlay_preview: true,
            ..OppPanelFlags::default()
        };
        let opp = OppVM::default();
        let out_of_game = GameVM::default();
        let sec = opp_panel_vm(&input(&opp, &out_of_game, preview))
            .secrets
            .expect("局外 + 预览 = 演示数据");
        assert!(sec.demo);
        assert!(!sec.float_ready, "演示数据不进贴屏浮窗");
        assert_eq!(
            sec.title,
            UiText::join(
                vec![
                    UiText::key("overlay.secrets"),
                    raw(" ×1"),
                    raw(" "),
                    UiText::key("overlay.secretsDemoNote"),
                ],
                ""
            )
        );
        assert_eq!(
            sec.possible,
            Some(UiText::with_vars(
                "overlay.secretsPossible",
                [("x", raw("2")), ("y", raw("3"))]
            ))
        );
        // secretsUseDemo(true, true, false) === false：对局中不演示
        let in_game = GameVM {
            in_game: true,
            ..GameVM::default()
        };
        assert_eq!(opp_panel_vm(&input(&opp, &in_game, preview)).secrets, None);
        // 没开预览也不演示
        assert_eq!(
            opp_panel_vm(&input(&opp, &out_of_game, OppPanelFlags::default())).secrets,
            None
        );
    }

    #[test]
    fn live_secrets_title_count_and_float_gate() {
        let opp = OppVM::default();
        let arena = GameVM {
            in_game: true,
            game_type: Some("GT_UNDERGROUND_ARENA".into()),
            ..GameVM::default()
        };
        let live = SecretVM {
            count: 2,
            candidates: vec![cand("b", true), cand("a", false)],
            ..SecretVM::default()
        };
        let preview = OppPanelFlags {
            overlay_preview: true,
            ..OppPanelFlags::default()
        };
        let vm = opp_panel_vm(&OppPanelInput {
            secrets: Some(&live),
            ..input(&opp, &arena, preview)
        });
        let sec = vm.secrets.expect("有真实奥秘");
        assert!(!sec.demo, "有真实奥秘时不演示");
        assert!(sec.float_ready);
        assert_eq!(
            sec.title,
            UiText::join(
                vec![
                    UiText::key("overlay.secrets"),
                    raw(" ×2"),
                    raw(" "),
                    UiText::key("overlay.secretsArenaNote"),
                ],
                ""
            ),
            "竞技场局标题注明候选口径"
        );
        assert_eq!(
            sec.possible,
            Some(UiText::with_vars(
                "overlay.secretsPossible",
                [("x", raw("1")), ("y", raw("2"))]
            ))
        );
        // 天梯局不加小注；候选为空（只有已确认的）不写「可能 0/0」，浮窗照样有内容
        let ranked = GameVM {
            in_game: true,
            game_type: Some("GT_RANKED".into()),
            ..GameVM::default()
        };
        let known_only = SecretVM {
            count: 1,
            candidates: Vec::new(),
            known: Some(vec![CardLiteVM {
                card_id: "K".into(),
                ..CardLiteVM::default()
            }]),
            ..SecretVM::default()
        };
        let sec = opp_panel_vm(&OppPanelInput {
            secrets: Some(&known_only),
            ..input(&opp, &ranked, OppPanelFlags::default())
        })
        .secrets
        .expect("有真实奥秘");
        assert_eq!(
            sec.title,
            UiText::join(vec![UiText::key("overlay.secrets"), raw(" ×1")], "")
        );
        assert_eq!(sec.possible, None);
        assert!(sec.float_ready);
        // 在场奥秘数为 0：候选池只是残留，浮窗不出
        let stale = SecretVM {
            count: 0,
            candidates: vec![cand("b", true)],
            ..SecretVM::default()
        };
        let sec = opp_panel_vm(&OppPanelInput {
            secrets: Some(&stale),
            ..input(&opp, &ranked, OppPanelFlags::default())
        })
        .secrets
        .expect("有奥秘 VM");
        assert!(!sec.float_ready);
    }

    #[test]
    fn flags_from_settings_json() {
        let flags = OppPanelFlags::from_settings_json(&json!({
            "uiMode": "expert",
            "showSecrets": true,
            "showGrave": false,
            "showEffects": true,
            "showPlayOrder": true,
            "showOppDeckGuess": true,
            "overlayPreview": true,
        }));
        assert_eq!(
            flags,
            OppPanelFlags {
                expert: true,
                show_secrets: true,
                show_grave: false,
                show_effects: true,
                show_play_order: true,
                show_opp_deck_guess: true,
                overlay_preview: true,
            }
        );
        // 缺键按关、缺 uiMode 按普通模式
        assert_eq!(
            OppPanelFlags::from_settings_json(&json!({})),
            OppPanelFlags::default()
        );
        assert!(!OppPanelFlags::from_settings_json(&json!({ "uiMode": "normal" })).expert);
    }

    /// 整枚 VM 的线上形状：可选字段缺省不写出、区块显隐与推测标签恒写。
    #[test]
    fn panel_wire_shape() {
        let game = GameVM::default();
        let vm = opp_panel_vm(&input(&OppVM::default(), &game, OppPanelFlags::default()));
        let v = serde_json::to_value(&vm).expect("序列化");
        assert_eq!(
            v,
            json!({
                "chips": [],
                "sections": {
                    "secrets": false,
                    "grave": true,
                    "effects": false,
                    "playOrder": false,
                    "guess": false,
                },
                "guessInferred": false,
            })
        );
        let back: OppPanelVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, vm);
    }
}
