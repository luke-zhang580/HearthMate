//! 卡组切换服务（服务层）：「下一套卡组」的**唯一**实现，供命令面
//! `ipc::deck`（通道 `deck-lib-next`）与全局热键 `hotkeys`（`next-deck`）共用。
//!
//! 放在服务层：热键（服务层）不必向上引用命令面，hotkeys → ipc 不成环；两头都向下调本模块。
//! 本模块通过 `context` 访问存储与引擎宿主，切换成功后经 `bus` 广播；定位策略由引擎命令处理器调用。

use hm_contract::ipc::IpcErrorCode;
use tauri::AppHandle;

use crate::context::AppContext;

/// 「下一套卡组」的结果（热键与 `deck-lib-next` 共用 [`switch_to_next_deck`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NextDeckOutcome {
    /// 已换上卡组库里的下一套（并已广播）。
    Switched,
    /// 卡组库为空。
    Empty,
    /// 库里每一套都与当前卡组同牌表（只存了这一套，或它的几份）：没有可换的。
    NoOther,
    /// 引擎拒绝导入（导入错误码；引擎未装配为 `unavailable`）。
    Failed(IpcErrorCode),
}

/// 切到卡组库里的下一套——「下一套卡组」的**唯一**实现：全局热键
///（`hotkeys::switch_to_next_deck`）与悬浮层工具条（`deck-lib-next`）都走这里，定位规则只在
/// [`hm_domain::policy::next_deck_code`] 一处（同牌表多份跳过、不原地打转）。
///
/// 卡组码先通过卡组库存储锁读取（可能访问磁盘缓存），放锁后提交 `NextDeck` 命令；
/// 「当前是哪套 → 换下一套」在单写者引擎线程的同一次命令内完成（不进 `Ctx`）。真的换了才广播。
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
    let outcome = match ctx.engine().next_deck(codes) {
        Ok(true) => NextDeckOutcome::Switched,
        Ok(false) => NextDeckOutcome::NoOther,
        Err(error) => NextDeckOutcome::Failed(error),
    };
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
            NextDeckOutcome::Failed(hm_contract::ipc::IpcErrorCode::Unavailable)
        );
    }
}
