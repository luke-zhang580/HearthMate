//! 持久化数据与云统计到对局视图的纯投影。
//! 宿主只负责取快照、决定更新时机与投递。

use crate::cloud::parse::BgHeroCloudStat;
use indexmap::IndexMap;
use std::sync::Arc;

pub use crate::matches::view::MatchLite;

/// 卡组库里一套的极简投影（[`StoreLookups::deck_lib`]）：认「当前卡组是库里哪一套」只要 id、码与牌表指纹。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckLibLite {
    /// `SavedDeck.id`
    pub id: String,
    /// `SavedDeck.code`
    pub code: String,
    /// `code` 的牌表指纹（`hm_core::deckstring::deck_list_fingerprint`，随卡组库版本号算一次；解不开为 `None`）
    pub fingerprint: Option<String>,
}

/// 宿主按发布快照的修订号获取查表面，帧装配只做纯查表。
///
/// `Stores::state_lookups_at` 接收已采样的云统计和战绩快照，再读取卡组库快照。
/// 发布槽与记忆化缓存各用短锁取得或更新 `Arc`；版本未变时复用已有查表面。
/// `DataPlane::collect` 准备查表面后，`compose_frame` 在引擎锁与上下文锁外按键叠加。
#[derive(Debug, Default)]
pub struct StoreLookups {
    /// 卡组库版本，与 `deck_lib` 来自同一份存储快照。
    pub deck_lib_revision: u64,
    /// 活动集战绩（`MatchStore::list` 的极简投影）
    pub matches: Arc<Vec<MatchLite>>,
    pub personal_mulligan: Arc<crate::matches::insights::PersonalMulliganIndex>,
    /// 发现助手抽到胜率：键与 `MetaStatsDb` 内部的 `cards` 同键，查询侧复现它的归一化回退
    pub discover_wr: Arc<IndexMap<String, (f64, Option<f64>)>>,
    /// 云端战棋英雄场均 / 前四 / 第一
    pub bg_heroes: Arc<IndexMap<String, BgHeroCloudStat>>,
    /// 官方战棋榜（对手 MMR）
    pub leaderboard: Arc<Vec<hm_core::bg::leaderboard::BgLeaderboardRow>>,
    /// 榜单的单人 / Duo 口径，与 `leaderboard` 来自同一云快照。
    pub leaderboard_duo: bool,
    /// 云端战棋饰品统计（云统计关闭时为空）
    pub bg_trinkets: Arc<IndexMap<String, crate::cloud::bg_trinkets::BgTrinketCloudStat>>,
    /// 本机战绩派生的饰品 / 黑暗赠礼统计（单人 / Duo 分桶）
    pub bg_offer_mine: Arc<hm_core::bg::offers::BgOfferPersonalStats>,
    /// 卡组库逐套的极简投影，顺序同 `deck-lib-list` 的回包（`DeckVM.libDeckId` 的数据源）
    pub deck_lib: Vec<DeckLibLite>,
}

impl StoreLookups {
    /// 当前卡组码在卡组库里是哪一套：先认码文本相同的第一套
    /// （常见路径），认不出再按牌表指纹认第一套（`sameDeckList`：同一张牌表的码可以有不止一种写法）；`code` 为空、
    /// 或库里没有同牌表的一套时 `None`。`code_fingerprint` 是当前码的指纹（帧里只算一次）。
    #[must_use]
    pub fn deck_lib_id_of(&self, code: &str, code_fingerprint: Option<&str>) -> Option<&str> {
        if code.is_empty() {
            return None;
        }
        self.deck_lib
            .iter()
            .find(|d| d.code == code)
            .or_else(|| {
                let fp = code_fingerprint?;
                self.deck_lib
                    .iter()
                    .find(|d| d.fingerprint.as_deref() == Some(fp))
            })
            .map(|d| d.id.as_str())
    }

    /// `MetaStatsDb::get` 的同款归一化回退：先按归一 id 查，再按原样查。
    #[must_use]
    pub fn discover_wr_of(&self, card_id: &str) -> Option<(f64, Option<f64>)> {
        if card_id.is_empty() {
            return None;
        }
        self.discover_wr
            .get(crate::archetypes::normalize_card_id(card_id))
            .or_else(|| self.discover_wr.get(card_id))
            .copied()
    }
}

/// 计算当前卡组对阵本局对手职业的历史战绩（样本为 0 或未知职业时回 `None`）。
#[must_use]
pub fn vs_class_record_of(
    lk: &StoreLookups,
    code: Option<&str>,
    opp_class: Option<&str>,
) -> Option<hm_contract::deck_panel::DeckVsClassVM> {
    let code = code.filter(|c| !c.is_empty())?;
    let opp_class = opp_class.filter(|k| !k.is_empty())?;
    let code_fp = hm_core::deckstring::deck_list_fingerprint(Some(code));
    let results: Vec<&str> = lk
        .matches
        .iter()
        .filter(|m| !hm_contract::game_type::is_deckless_type(m.game_type.as_deref()))
        .filter(|m| m.opp_class.as_deref() == Some(opp_class))
        .filter(|m| m.shares_deck_list(code, code_fp.as_deref()))
        .map(|m| m.result.as_str())
        .collect();
    let wl = crate::matches::record::match_wl_of(&results);
    (wl.total > 0).then(|| hm_contract::deck_panel::DeckVsClassVM {
        opp_class: opp_class.to_owned(),
        w: wl.w,
        l: wl.l,
        rate: wl.rate as f64,
    })
}

/// 将存储查询快照叠到对局视图上；只查内存，不持锁、不执行 IO。
pub fn attach_store_lookups(snapshot: &mut hm_contract::types::AppState, lk: &StoreLookups) {
    // `deck.record`：同牌表战绩。按 `matchesShareDeckList` 比牌表，不是比卡组码字符串，
    // 于是换了个名字 / 换了英雄皮肤的同一套牌仍然算同一套。
    if let Some(deck) = snapshot.deck.as_mut() {
        if let Some(code) = deck.code.as_deref().filter(|c| !c.is_empty()) {
            // 当前码的指纹每帧只算一次；每行那一份在 `Stores::state_lookups()` 里按版本号算过了
            let code_fingerprint = hm_core::deckstring::deck_list_fingerprint(Some(code));
            // `deck.libDeckId` 标识当前卡组在卡组库中的位置，供悬浮层切换弹层标记选中项。
            let lib_deck_id = lk
                .deck_lib_id_of(code, code_fingerprint.as_deref())
                .map(str::to_owned);
            // 战棋 / 佣兵不用构筑卡组——旧版本「先构筑后战棋」时把卡组码照写进了这类记录
            // （盘上不动），读时排除，否则战棋前四（WON）会算进这副卡组的战绩。
            // 主窗「当前卡组」与悬浮层卡组面板读的都是这一个 `deck.record`。
            let results: Vec<&str> = lk
                .matches
                .iter()
                .filter(|m| !hm_contract::game_type::is_deckless_type(m.game_type.as_deref()))
                .filter(|m| m.shares_deck_list(code, code_fingerprint.as_deref()))
                .map(|m| m.result.as_str())
                .collect();
            let wl = crate::matches::record::match_wl_of(&results);
            // 门限用 total 而不是 decided：整套牌只打出过平局时仍然显示 0-0，
            // 「没有这一行」与「打过但没分出胜负」是两回事
            deck.record = (wl.total > 0).then_some(hm_contract::types::DeckRecord {
                w: wl.w,
                l: wl.l,
                rate: wl.rate as f64,
                // 卡组页战绩胶囊的形状通道。
                rate_tone: hm_core::match_stats::wr_tone(wl.rate as f64),
            });
            deck.lib_deck_id = lib_deck_id;
        }
    }

    // `opp.history`：与这个对手的重逢战绩（精确 BattleTag，0-0 不填）
    if let Some(name) = snapshot.opp.name.clone().filter(|n| !n.is_empty()) {
        let mut wins = 0_i64;
        let mut losses = 0_i64;
        for m in lk.matches.iter() {
            if m.opp_name.as_deref() != Some(name.as_str()) {
                continue;
            }
            // 战棋没有「对手」，名次换算的 WON / LOST 也不是胜负：旧记录若带了大厅玩家名也不算
            if hm_contract::game_type::is_battlegrounds_type(m.game_type.as_deref()) {
                continue;
            }
            match m.result.as_str() {
                "WON" => wins += 1,
                "LOST" => losses += 1,
                _ => {}
            }
        }
        snapshot.opp.history =
            (wins > 0 || losses > 0).then_some(hm_contract::types::OppHistoryVM { wins, losses });
    }

    // `discover.cards[].wr`：发现助手的抽到胜率。样本库与 `wrReliable === false` 在
    // 预取时就已经被 `discover_wr_from_stats` 挡掉了，这里查到什么就是什么。
    if let Some(discover) = snapshot
        .discover
        .as_mut()
        .filter(|_| !hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref()))
    {
        for card in &mut discover.cards {
            if card.assemble_half.is_some() {
                continue;
            }
            if let Some((wr, n)) = lk.discover_wr_of(&card.card_id) {
                card.wr = Some(wr);
                card.wr_n = n.map(|v| v as i64);
            }
        }
    }

    // 饰品 / 黑暗赠礼候选叠云端（Firestone，云统计开关下）与本机统计。
    // 本机统计按当前模式分桶：Duo 名次 1–4，不能与单人混算。
    let offer_bucket = lk.bg_offer_mine.bucket(snapshot.game.game_type.as_deref());
    if let Some(offer) = snapshot.bg.as_mut().and_then(|bg| bg.offer.as_mut()) {
        attach_bg_offer_stats(offer, &lk.bg_trinkets, offer_bucket);
    }

    // 战棋：云端英雄场均 / 前四 / 第一叠到已入场英雄与英雄选择候选上；官方榜 MMR 按名字查。
    if let Some(bg) = snapshot.bg.as_mut() {
        if !lk.bg_heroes.is_empty() {
            // 云端统计的键是基础英雄 id，用皮肤的英雄去掉 `_SKIN_*` 再查
            let cloud_stat = |id: &str| {
                lk.bg_heroes.get(id).or_else(|| {
                    lk.bg_heroes
                        .get(hm_core::bg::hero_picks::bg_hero_base_id(id))
                })
            };
            for hero in &mut bg.heroes {
                if let Some(st) = cloud_stat(&hero.hero_card_id) {
                    hero.avg_place = Some(st.avg_place);
                    hero.cloud_n = Some(st.n.round() as i64);
                    // 缺分布时不透出 0：渲染层按「有没有这个字段」隐藏，插值出「0%」更糟
                    hero.top4_pct = st.top4.filter(|v| v.is_finite());
                    hero.top1_pct = st.top1.filter(|v| v.is_finite());
                }
            }
            // 决策发生在选之前，候选也要叠同一份
            if let Some(picks) = bg.hero_picks.as_mut() {
                for pick in picks {
                    if let Some(st) = cloud_stat(&pick.hero_card_id) {
                        pick.avg_place = Some(st.avg_place);
                        pick.cloud_n = Some(st.n.round() as i64);
                        pick.top4_pct = st.top4.filter(|v| v.is_finite());
                        pick.top1_pct = st.top1.filter(|v| v.is_finite());
                    }
                }
            }
        }
        // 切换 Solo / Duo 后，新榜尚未返回时不能把上一模式的分数叠进当前局。
        bg.opp_mmr = None;
        if lk.leaderboard_duo
            == hm_contract::game_type::is_battlegrounds_duo(snapshot.game.game_type.as_deref())
            && !lk.leaderboard.is_empty()
        {
            let names: Vec<Option<String>> = bg
                .heroes
                .iter()
                .filter(|h| h.is_mine != Some(true))
                .map(|h| h.player_name.clone())
                .collect();
            let mmr = hm_core::bg::leaderboard::lookup_opp_mmr(&lk.leaderboard, &names);
            if !mmr.is_empty() {
                bg.opp_mmr = Some(mmr);
            }
        }
    }
}

/// 给饰品 / 黑暗赠礼候选叠统计（纯查表）。
///
/// - 云端只有饰品（Firestone 没有公开的黑暗赠礼统计）；查不到就不写，界面那一栏为空；
/// - 本机统计出现过就写出现 / 选取次数（0 次选取也写，界面照常给选取率与次数）。
fn attach_bg_offer_stats(
    offer: &mut hm_contract::bg::BgOfferVM,
    cloud: &indexmap::IndexMap<String, crate::cloud::bg_trinkets::BgTrinketCloudStat>,
    mine: &indexmap::IndexMap<String, hm_core::bg::offers::BgOfferPersonalStat>,
) {
    let trinket = offer.kind == hm_contract::bg::BgOfferKind::Trinket;
    for c in &mut offer.candidates {
        let Some(id) = c.stat_id.clone() else {
            continue;
        };
        if trinket {
            if let Some(st) = cloud.get(&id) {
                c.cloud_avg_place = Some(st.avg_place).filter(|v| v.is_finite());
                c.cloud_pick_pct = st.pick_rate.map(|r| r * 100.0).filter(|v| v.is_finite());
                c.cloud_n = Some(st.n.round() as i64);
            }
        }
        if let Some(st) = mine.get(&id) {
            c.my_offered = Some(st.offered);
            c.my_picked = Some(st.picked);
            c.my_avg_place = st.avg_place();
        }
    }
}
