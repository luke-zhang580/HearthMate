//! 卡组切换服务（L3 服务，WP-2C W4 / P4-2，切法 B9）：「下一套卡组」的**唯一**实现，供命令面
//! `ipc::deck`（通道 `deck-lib-next`）与全局热键 `hotkeys`（`next-deck`）共用。
//!
//! 原在 `src/ipc/deck.rs`：热键（L3 服务）为此向上引用命令面（L5），hotkeys → ipc 成了模块环的一条边。
//! 抽到这里后两头都向下调本模块；本模块只依赖 `context`（L2）、`bus`（L2.5）与 `policy`（hm-domain 垫片）。

use tauri::AppHandle;

use crate::context::AppContext;

/// 「下一套卡组」的结果（IR2-C-06：热键与 `deck-lib-next` 共用 [`switch_to_next_deck`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NextDeckOutcome {
    /// 已换上卡组库里的下一套（并已广播）。
    Switched,
    /// 卡组库为空。
    Empty,
    /// 库里每一套都与当前卡组同牌表（只存了这一套，或它的几份）：没有可换的。
    NoOther,
    /// 引擎拒绝导入（导入错误码；引擎未装配为 `unavailable`）。
    Failed(String),
}

/// 切到卡组库里的下一套——「下一套卡组」的**唯一**实现（IR2-C-06）：全局热键
///（`hotkeys::switch_to_next_deck`）与悬浮层工具条（`deck-lib-next`）都走这里，定位规则只在
/// [`crate::policy::next_deck_code`] 一处（同牌表多份跳过、不原地打转）。
///
/// 卡组码取自卡组库（锁外：`DeckLibrary` 的读会碰磁盘缓存）；「当前是哪套 → 换下一套」在同一次
/// 引擎持锁内（S5：不进 `Ctx`）。真的换了才广播。
pub(crate) fn switch_to_next_deck<R: tauri::Runtime>(
    app: &AppHandle<R>,
    ctx: &AppContext,
) -> NextDeckOutcome {
    let codes: Vec<String> = ctx
        .stores()
        .with_deck_lib(|lib| lib.list().into_iter().map(|d| d.code).collect());
    if codes.is_empty() {
        return NextDeckOutcome::Empty;
    }
    let outcome = ctx
        .engine()
        .with(
            |e| match crate::policy::next_deck_code(&codes, e.deck_code().as_deref()) {
                None => NextDeckOutcome::NoOther,
                Some(code) => e
                    .import_deck(&code)
                    .map_or(NextDeckOutcome::Switched, NextDeckOutcome::Failed),
            },
        )
        .unwrap_or_else(|| NextDeckOutcome::Failed("unavailable".to_string()));
    if outcome == NextDeckOutcome::Switched {
        crate::bus::broadcast(app);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::{switch_to_next_deck, NextDeckOutcome};
    use crate::context::AppContext;
    use hm_data::decklib::DeckPatch;
    use tauri::Manager as _;

    /// 卡组库为空：直接 `Empty`，不看引擎（夹具没装引擎，也不会落到 `unavailable`）。
    #[test]
    fn empty_library_is_empty_before_the_engine_is_consulted() {
        let (app, _dir) = crate::test_support::mock_app_with_ctx(&[]);
        let ctx = app.state::<AppContext>();
        assert_eq!(
            switch_to_next_deck(app.handle(), &ctx),
            NextDeckOutcome::Empty
        );
    }

    /// 库里有卡组、引擎未装配：`Failed("unavailable")`（热键记一条警告，`deck-lib-next` 回 `unavailable`）。
    #[test]
    fn library_without_engine_is_unavailable() {
        let (app, _dir) = crate::test_support::mock_app_with_ctx(&[]);
        let ctx = app.state::<AppContext>();
        ctx.stores()
            .with_deck_lib_mut(|lib| {
                lib.save(&DeckPatch {
                    name: Some("甲".to_string()),
                    code: Some("AAECAQcGkAI=".to_string()),
                    klass: Some("MAGE".to_string()),
                    tags: None,
                    notes: None,
                })
            })
            .expect("保存");
        assert_eq!(
            switch_to_next_deck(app.handle(), &ctx),
            NextDeckOutcome::Failed("unavailable".to_string())
        );
    }
}
