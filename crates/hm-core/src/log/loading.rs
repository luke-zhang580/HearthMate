//! `archive/electron-ts:src/main/hs/loadingScreen.ts` 的机械翻译：
//! LoadingScreen.log 解析，追踪当前游戏场景（主界面 / 构筑 / 竞技场 / 对局中…）。

use std::sync::LazyLock;

use regex::Regex;

/// 只关心 `currMode`；`prevMode` 不捕获（此前捕获组从未使用，L-26）。
static RE_SCENE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"LoadingScreen\.OnSceneLoaded\(\) - prevMode=[0-9A-Za-z_]+ currMode=([0-9A-Za-z_]+)",
    )
    .expect("RE_SCENE")
});

/// TS `LoadingScreenParser`。`on_change` 回调改为 [`LoadingScreenParser::handle_line`] 的返回值：
/// 场景变化时返回新场景，否则 `None`。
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

    /// 喂一行；场景**变化**时返回新场景（对应 TS 的 `onChange?.(next)`）。
    pub fn handle_line(&mut self, raw: &str) -> Option<String> {
        let caps = RE_SCENE.captures(raw)?;
        let next = caps.get(1)?.as_str();
        if self.scene.as_deref() == Some(next) {
            return None;
        }
        self.scene = Some(next.to_owned());
        Some(next.to_owned())
    }

    pub fn reset(&mut self) {
        self.scene = None;
    }
}

#[cfg(test)]
mod tests {
    use super::LoadingScreenParser;

    #[test]
    fn emits_only_on_change() {
        let mut p = LoadingScreenParser::new();
        let line = "D 10:00:00.0 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY";
        assert_eq!(p.handle_line(line).as_deref(), Some("GAMEPLAY"));
        assert_eq!(p.handle_line(line), None);
        assert_eq!(p.scene(), Some("GAMEPLAY"));
        assert_eq!(p.handle_line("无关行"), None);
        p.reset();
        assert_eq!(p.scene(), None);
    }
}
