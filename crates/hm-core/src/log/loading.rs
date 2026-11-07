//! `archive/electron-ts:src/main/hs/loadingScreen.ts` 的机械翻译：
//! LoadingScreen.log 解析，追踪当前游戏场景（主界面 / 构筑 / 竞技场 / 对局中…），
//! 另报加载画面的淡入完成（UI-MULL-1：牌桌出现的时刻）。

use std::sync::LazyLock;

use regex::Regex;

/// 只关心 `currMode`；`prevMode` 不捕获（此前捕获组从未使用，L-26）。
static RE_SCENE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"LoadingScreen\.OnSceneLoaded\(\) - prevMode=[0-9A-Za-z_]+ currMode=([0-9A-Za-z_]+)",
    )
    .expect("RE_SCENE")
});

/// 淡入完成行没有参数；`FadeIn()` / `OnFadeOutComplete()` 不能误中。
const FADE_IN_COMPLETE: &str = "LoadingScreen.OnFadeInComplete()";

/// [`LoadingScreenParser::handle_line`] 报出的一件事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadingEvent {
    /// 场景**变化**为该场景（对应 TS 的 `onChange?.(next)`）
    Scene(String),
    /// `LoadingScreen.OnFadeInComplete()`：加载画面淡入完成，每次出现都报
    FadeInComplete,
}

/// TS `LoadingScreenParser`。`on_change` 回调改为 [`LoadingScreenParser::handle_line`] 的返回值。
#[derive(Debug, Clone, Default)]
pub struct LoadingScreenParser {
    /// 当前场景；未知为 `None`（TS 的 `scene?: string`）。
    scene: Option<String>,
}

impl LoadingScreenParser {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前场景。
    #[must_use]
    pub fn scene(&self) -> Option<&str> {
        self.scene.as_deref()
    }

    /// 喂一行：场景变化时报 [`LoadingEvent::Scene`]，淡入完成行报 [`LoadingEvent::FadeInComplete`]，
    /// 其余（含同场景的重复切换）为 `None`。
    pub fn handle_line(&mut self, raw: &str) -> Option<LoadingEvent> {
        if raw.contains(FADE_IN_COMPLETE) {
            return Some(LoadingEvent::FadeInComplete);
        }
        let caps = RE_SCENE.captures(raw)?;
        let next = caps.get(1)?.as_str();
        if self.scene.as_deref() == Some(next) {
            return None;
        }
        self.scene = Some(next.to_owned());
        Some(LoadingEvent::Scene(next.to_owned()))
    }

    pub fn reset(&mut self) {
        self.scene = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{LoadingEvent, LoadingScreenParser};

    #[test]
    fn emits_only_on_change() {
        let mut p = LoadingScreenParser::new();
        let line = "D 10:00:00.0 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY";
        assert_eq!(
            p.handle_line(line),
            Some(LoadingEvent::Scene("GAMEPLAY".into()))
        );
        assert_eq!(p.handle_line(line), None);
        assert_eq!(p.scene(), Some("GAMEPLAY"));
        assert_eq!(p.handle_line("无关行"), None);
        p.reset();
        assert_eq!(p.scene(), None);
    }

    /// 真机 10-14 那局进入对局的一段（`docs/acceptance/wave-b-2026-10-14/hs/LoadingScreen.log.redacted.log`
    /// 30–57 行，略去资源时间戳行）：只有场景切换与淡入完成两类事件，淡出 / 开始淡入不报。
    #[test]
    fn reports_scene_and_every_fade_in_from_the_real_log() {
        let lines = [
            "D 20:25:01.2223616 LoadingScreen.OnScenePreUnload() - prevMode=TOURNAMENT nextMode=GAMEPLAY m_phase=INVALID",
            "D 20:25:01.2223616 LoadingScreen.OnSceneUnloaded() - prevMode=TOURNAMENT nextMode=GAMEPLAY m_phase=WAITING_FOR_SCENE_UNLOAD",
            "D 20:25:04.0922168 LoadingScreen.OnSceneLoaded() - prevMode=TOURNAMENT currMode=GAMEPLAY",
            "D 20:25:08.0796389 LoadingScreen.HackWaitThenStartTransitionEffects() - START",
            "D 20:25:08.0796389 LoadingScreen.FadeOut()",
            "D 20:25:09.1134260 LoadingScreen.OnFadeOutComplete()",
            "D 20:25:09.1134260 LoadingScreen.FinishPreviousScene()",
            "D 20:25:09.1134260 LoadingScreen.FadeIn()",
            "D 20:25:10.1317775 LoadingScreen.OnFadeInComplete()",
            "D 20:31:58.3850659 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=TOURNAMENT",
            "D 20:31:59.4023085 LoadingScreen.FadeIn()",
            "D 20:32:00.4027496 LoadingScreen.OnFadeInComplete()",
            "D 20:32:02.3418421 LoadingScreen.OnSceneLoaded() - prevMode=TOURNAMENT currMode=HUB",
            "D 20:32:02.3418421 LoadingScreen.OnSceneLoaded() - END - INVALID != Phase.WAITING_FOR_SCENE_LOAD",
        ];
        let mut p = LoadingScreenParser::new();
        p.handle_line(
            "D 20:22:38.7585658 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=TOURNAMENT",
        );
        let events: Vec<_> = lines.iter().filter_map(|l| p.handle_line(l)).collect();
        assert_eq!(
            events,
            [
                LoadingEvent::Scene("GAMEPLAY".into()),
                LoadingEvent::FadeInComplete,
                LoadingEvent::Scene("TOURNAMENT".into()),
                LoadingEvent::FadeInComplete,
                LoadingEvent::Scene("HUB".into()),
            ]
        );
        // 淡入不改场景；同一场景里重复的淡入每次都报
        assert_eq!(p.scene(), Some("HUB"));
        assert_eq!(
            p.handle_line("D 20:32:03.0000000 LoadingScreen.OnFadeInComplete()"),
            Some(LoadingEvent::FadeInComplete)
        );
        assert_eq!(p.scene(), Some("HUB"));
    }
}
