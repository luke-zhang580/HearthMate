//! GitHub Releases 更新检查（`archive/electron-ts:src/main/version.ts` 的 Rust 对位）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `isNewerVersion` | [`is_newer_version`] |
//! | `newerReleaseTag` | [`newer_release_tag`] |
//! | `githubReleasesLatestUrl` | [`github_releases_latest_url`] |
//! | `githubReleaseTagName` | [`github_release_tag_name`] |
//! | `updateCheckAllowed` / `githubReleaseShouldNotify` | 内联在 [`schedule_update_check`] / [`run_update_check`] |
//! | `githubReleasesFetchHeaders` | [`GITHUB_HEADERS`] |
//! | `readPackageUpdateRepo` / `resolveUpdateRepo` / `UPDATE_REPO_ENV` | [`BUNDLED_UPDATE_REPO`]（Cargo 元数据，不再读 package.json）/ [`resolve_update_repo`] / [`UPDATE_REPO_ENV`] |
//! | `updateCheckErrorMessage` | [`update_check_error_message`] |
//! | `runGithubUpdateCheck` | [`run_update_check`] |
//! | `UPDATE_CHECK_DELAY_MS` / `UPDATE_CHECK_TIMEOUT_MS` | 同名常量 |
//!
//! **默认关**：`checkUpdates` 出厂 false，且内嵌更新源（hm-app `Cargo.toml` 的
//! `[package.metadata.hearthmate] update-repo`，见 [`BUNDLED_UPDATE_REPO`]）为空时整条路径禁用
//! （设置页开关呈禁用态；这一位经 `app::DataPlane::update_source_configured` 进
//! `hs.updateSourceConfigured`）。HTTP 那一段由 [`JsonFetcher`] 注入，生产实现是
//! [`NetFetcher`]（`hm_data::net` 的受限 fetch：重定向白名单 / 5 跳 / 体积上限 / 超时）。

use serde_json::Value;
use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;

/// 启动后延迟检查，避免抢启动带宽。
pub const UPDATE_CHECK_DELAY_MS: u64 = 10_000;
/// GitHub latest 检查单次超时（挂起不得占住整次启动后检查）。
pub const UPDATE_CHECK_TIMEOUT_MS: u64 = 12_000;
/// 响应体上限。
pub const UPDATE_CHECK_MAX_BYTES: usize = 2 * 1024 * 1024;
/// 运行期覆盖更新检查源的环境变量名（开发 / 自建发布仓库时用）。
pub const UPDATE_REPO_ENV: &str = "HEARTHMATE_UPDATE_REPO";
/// 编译期内嵌的更新检查源（`owner/repo`；空 = 未配置，EN-04 / D3）。
///
/// 来源是本 crate `Cargo.toml` 的 `[package.metadata.hearthmate] update-repo`，由 `build.rs` 经
/// `HM_UPDATE_REPO` 编进二进制，改它即触发重编。沿革：boot 曾在**运行期**按 `CARGO_MANIFEST_DIR` 读编译机上的
/// package.json（发布件恒读不到，EN-04），后改为 `include_str!` 仓库根 package.json 的 `hearthmate.updateRepo`；
/// r7-wasm0a（WASM 重写批 0）起 Rust 不再读 npm 物件，这一项搬进 Cargo 元数据。
/// 优先级仍是 `HEARTHMATE_UPDATE_REPO` > 本常量 > 空（[`resolve_update_repo`]）。
pub const BUNDLED_UPDATE_REPO: &str = env!("HM_UPDATE_REPO");

/// 请求头（TS `githubReleasesFetchHeaders`）。
pub const GITHUB_HEADERS: [(&str, &str); 2] = [
    ("Accept", "application/vnd.github+json"),
    ("User-Agent", "HearthMate"),
];

fn parse_version(v: &str) -> Option<semver::Version> {
    let s = v.trim();
    semver::Version::parse(s.strip_prefix(['v', 'V']).unwrap_or(s)).ok()
}

/// 发行版本比较（TS `isNewerVersion`）。
///
/// 按 SemVer 比较（预发布数字按数值排序、构建元数据不影响优先级），允许 `v` / `V` 前缀；解析失败视为**不更新**
/// ——拿不准的时候不该骚扰用户。
#[must_use]
pub fn is_newer_version(remote: &str, local: &str) -> bool {
    let (Some(r), Some(l)) = (parse_version(remote), parse_version(local)) else {
        return false;
    };
    r.cmp_precedence(&l).is_gt()
}

/// GitHub latest tag：比本地新则返回规范化 `vX.Y.Z`；否则 `None`（TS `newerReleaseTag`）。
///
/// 前缀只认一个 `v` / `V`（`vv1.2.3` 非法）；返回的标签由解析出的版本重新拼出，不回显原串。
#[must_use]
pub fn newer_release_tag(tag_name: Option<&Value>, local_version: &str) -> Option<String> {
    let remote = parse_version(tag_name?.as_str()?)?;
    let local = parse_version(local_version)?;
    remote
        .cmp_precedence(&local)
        .is_gt()
        .then(|| format!("v{remote}"))
}

/// GitHub latest 发行接口；仅放行 `owner/repo`，空串与脏路径不发网。
#[must_use]
pub fn github_releases_latest_url(owner_repo: &str) -> Option<String> {
    let repo = owner_repo.trim();
    let (owner, name) = repo.split_once('/')?;
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    if !ok(owner) || !ok(name) {
        return None;
    }
    Some(format!(
        "https://api.github.com/repos/{repo}/releases/latest"
    ))
}

/// 响应体里的 `tag_name`（TS `githubReleaseTagName`）。
#[must_use]
pub fn github_release_tag_name(data: &Value) -> Option<&Value> {
    data.as_object()?.get("tag_name")
}

/// 更新源已配置（设置页开关据此判定是否可用）。
#[must_use]
pub fn update_source_configured(owner_repo: &str) -> bool {
    github_releases_latest_url(owner_repo).is_some()
}

/// 更新检查源解析（E-07 / ROADMAP D3）。
///
/// 环境变量 `HEARTHMATE_UPDATE_REPO` 优先，其次编译期内嵌的 `bundled`（生产传 [`BUNDLED_UPDATE_REPO`]）。
/// 两者都必须是 `owner/repo` 形状，否则视为未配置（回空串 → 不检查更新）；环境变量填了非法值即明确关闭，
/// 不回落内嵌值。
pub fn resolve_update_repo(env: impl Fn(&str) -> Option<String>, bundled: &str) -> String {
    let from_env = env(UPDATE_REPO_ENV).unwrap_or_default().trim().to_string();
    if !from_env.is_empty() {
        return if update_source_configured(&from_env) {
            from_env
        } else {
            String::new()
        };
    }
    let bundled = bundled.trim();
    if update_source_configured(bundled) {
        bundled.to_string()
    } else {
        String::new()
    }
}

/// 失败文案（TS `updateCheckErrorMessage`）。
#[must_use]
pub fn update_check_error_message(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        "update check failed".to_string()
    } else {
        t.to_string()
    }
}

/// 一次检查的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateCheckResult {
    /// 检测到的新版本号（如 `v1.2.3`）
    pub available: Option<String>,
    /// 失败原因；成功 / 无更新时 `None`
    pub error: Option<String>,
}

/// HTTP 那一段的注入点。
///
/// 生产实现是 [`NetFetcher`]（`hm_data::net` 的受限 fetch：重定向白名单 / 5 跳 /
/// 体积上限 / 超时）；测试用假实现。
/// 返回 `Err(status)` 表示 HTTP 状态码错误，`Err(0)` 表示传输层失败。
pub trait JsonFetcher {
    /// 拉一份 JSON。
    ///
    /// # Errors
    ///
    /// 传输失败或状态码非 2xx。
    fn fetch_json(&self, url: &str) -> Result<Value, (u16, String)>;
}

/// 受限 fetch 的注入：走 `hm_data::net` 的 [`hm_data::net::HttpClient`]。
///
/// 体积上限 [`UPDATE_CHECK_MAX_BYTES`]、超时 [`UPDATE_CHECK_TIMEOUT_MS`]、
/// 重定向白名单与 5 跳上限由 `hm_data::net::policy` 统一执行。
#[derive(Debug)]
pub struct NetFetcher {
    client: std::sync::Arc<dyn hm_data::net::HttpClient>,
}

impl NetFetcher {
    /// 用给定客户端建一个取数器。
    #[must_use]
    pub fn new(client: std::sync::Arc<dyn hm_data::net::HttpClient>) -> Self {
        Self { client }
    }
}

impl JsonFetcher for NetFetcher {
    fn fetch_json(&self, url: &str) -> Result<Value, (u16, String)> {
        let mut req = hm_data::net::HttpRequest::new(
            url,
            UPDATE_CHECK_MAX_BYTES as u64,
            std::time::Duration::from_millis(UPDATE_CHECK_TIMEOUT_MS),
        );
        for (name, value) in GITHUB_HEADERS {
            req = req.with_header(name, value);
        }
        self.client.fetch_json_limited(&req).map_err(|e| match e {
            hm_data::net::HttpError::Status(code) => (code, format!("HTTP {code}")),
            other => (0, other.to_string()),
        })
    }
}

/// 未接网时的占位（`reqwest-net` 关掉、或上下文取不到存储）：直接报「不可用」。
#[derive(Debug, Default)]
pub struct UnavailableFetcher;

impl JsonFetcher for UnavailableFetcher {
    fn fetch_json(&self, _url: &str) -> Result<Value, (u16, String)> {
        Err((0, "update fetch not wired".to_string()))
    }
}

/// 拉取 GitHub latest 并比较本地版本（TS `runGithubUpdateCheck`）。失败只回 `error`，不 panic。
pub fn run_update_check(
    url: &str,
    local_version: &str,
    fetcher: &impl JsonFetcher,
) -> UpdateCheckResult {
    match fetcher.fetch_json(url) {
        Ok(data) => UpdateCheckResult {
            available: newer_release_tag(github_release_tag_name(&data), local_version),
            error: None,
        },
        // 404 = 仓库尚无发行版（或仓库私有）：不算失败，不给用户报「更新检查失败」
        Err((404, _)) => UpdateCheckResult::default(),
        Err((_, message)) => UpdateCheckResult {
            available: None,
            error: Some(update_check_error_message(&message)),
        },
    }
}

/// 排一次启动后检查（TS `scheduleUpdateCheck`）。
///
/// 未配置更新源 / 用户没开 `checkUpdates` 时是空操作。
pub fn schedule_update_check(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let repo = ctx.update_repo().to_string();
    let Some(url) = github_releases_latest_url(&repo) else {
        return;
    };
    let want = ctx.read_settings(|c| c.settings.flag("checkUpdates"));
    let should = ctx.with(|c| {
        if !crate::policy::update_check_should_schedule(want, c.update_check_scheduled) {
            return false;
        }
        c.update_check_scheduled = true;
        true
    });
    if !should {
        return;
    }
    let handle = app.clone();
    let local = ctx.app_version().to_string();
    let client = ctx.stores().http();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(UPDATE_CHECK_DELAY_MS)).await;
        // 阻塞取数放进 spawn_blocking，不占 tokio 工作线程
        let (u, l) = (url.clone(), local.clone());
        let result = tauri::async_runtime::spawn_blocking(move || {
            run_update_check(&u, &l, &NetFetcher::new(client))
        })
        .await
        .unwrap_or_else(|_| UpdateCheckResult {
            available: None,
            error: Some(update_check_error_message("join")),
        });
        let Some(ctx) = handle.try_state::<AppContext>() else {
            return;
        };
        ctx.with(|c| {
            c.update_check_scheduled = false;
            if let Some(e) = result.error.clone() {
                tracing::warn!("[update] 检查失败：{e}");
                c.update_check_error = Some(e);
                return;
            }
            c.update_check_error = None;
            if let Some(tag) = result.available.clone() {
                tracing::info!("[update] 有新版本：{tag}");
                c.update_available = Some(tag);
            }
        });
        crate::bus::broadcast(&handle);
    });
}

#[cfg(test)]
mod tests {
    use super::{
        github_release_tag_name, github_releases_latest_url, is_newer_version, newer_release_tag,
        resolve_update_repo, run_update_check, update_check_error_message,
        update_source_configured, JsonFetcher, UnavailableFetcher, UpdateCheckResult,
        BUNDLED_UPDATE_REPO,
    };
    use serde_json::{json, Value};

    #[test]
    fn version_comparison_matches_ts() {
        assert!(is_newer_version("1.2.4", "1.2.3"));
        assert!(is_newer_version("1.3.0", "1.2.9"));
        assert!(is_newer_version("2.0.0", "1.99.99"));
        assert!(!is_newer_version("1.2.3", "1.2.3"));
        assert!(!is_newer_version("1.2.2", "1.2.3"));
        assert!(is_newer_version("v1.2.4", "1.2.3"));
        // 稳定版高于预发行
        assert!(is_newer_version("1.2.3", "1.2.3-beta"));
        assert!(!is_newer_version("1.2.3-beta", "1.2.3"));
        assert!(is_newer_version("1.2.3-beta2", "1.2.3-beta1"));
        // 解析失败一律不更新
        assert!(!is_newer_version("1.2", "1.2.3"));
        assert!(!is_newer_version("nightly", "1.2.3"));
        assert!(!is_newer_version("1.2.3.4", "1.2.3"));
        assert!(!is_newer_version("1.2.3", "garbage"));
    }

    #[test]
    fn prerelease_versions_follow_semver_precedence() {
        let versions = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0-rc.2",
            "1.0.0-rc.10",
            "1.0.0",
        ];
        for pair in versions.windows(2) {
            assert!(is_newer_version(pair[1], pair[0]), "{pair:?}");
            assert!(!is_newer_version(pair[0], pair[1]), "{pair:?}");
        }
        assert!(!is_newer_version("1.0.0+build.2", "1.0.0+build.1"));
        assert!(!is_newer_version("1.0.0+build.1", "1.0.0+build.2"));
        assert!(is_newer_version("V1.0.1+build.1", "v1.0.0"));
        for invalid in ["01.0.1", "1.0.1-", "1.0.1-rc..1", "1.0.1-01", "1.0.1+"] {
            assert!(!is_newer_version(invalid, "1.0.0"), "{invalid}");
            assert!(!is_newer_version("2.0.0", invalid), "{invalid}");
        }
    }

    #[test]
    fn release_tag_is_normalized() {
        assert_eq!(
            newer_release_tag(Some(&json!("v0.9.1")), "0.9.0").as_deref(),
            Some("v0.9.1")
        );
        assert_eq!(
            newer_release_tag(Some(&json!("0.9.1")), "0.9.0").as_deref(),
            Some("v0.9.1")
        );
        assert!(newer_release_tag(Some(&json!("0.9.0")), "0.9.0").is_none());
        assert!(newer_release_tag(Some(&json!("")), "0.9.0").is_none());
        assert!(newer_release_tag(Some(&json!(7)), "0.9.0").is_none());
        assert!(newer_release_tag(None, "0.9.0").is_none());
    }

    /// APP-6：前缀只剥一次，标签按解析出的版本重新拼。
    #[test]
    fn release_tag_prefix_is_stripped_once() {
        let tag = |remote: &str, local: &str| newer_release_tag(Some(&json!(remote)), local);
        for doubled in ["vv1.2.3", "vV1.2.3", "Vv1.2.3", "VV1.2.3", "v v1.2.3", "v"] {
            assert_eq!(tag(doubled, "1.0.0"), None, "{doubled}");
            assert!(!is_newer_version(doubled, "1.0.0"), "{doubled}");
        }
        assert_eq!(tag("1.2.3", "vv1.0.0"), None, "本地版本同口径");
        assert_eq!(tag("V1.2.3", "1.0.0").as_deref(), Some("v1.2.3"));
        assert_eq!(tag(" v1.2.3 ", "v1.0.0").as_deref(), Some("v1.2.3"));
        assert_eq!(
            tag("v1.2.3-rc.1+build.7", "1.2.2").as_deref(),
            Some("v1.2.3-rc.1+build.7")
        );
    }

    #[test]
    fn url_only_for_clean_owner_repo() {
        assert_eq!(
            github_releases_latest_url("me/hearthmate").as_deref(),
            Some("https://api.github.com/repos/me/hearthmate/releases/latest")
        );
        assert!(github_releases_latest_url("").is_none());
        assert!(github_releases_latest_url("me").is_none());
        assert!(github_releases_latest_url("me/repo/extra").is_none());
        assert!(github_releases_latest_url("me/../etc").is_none());
        assert!(github_releases_latest_url("me/repo?x=1").is_none());
        assert!(!update_source_configured(""));
        assert!(update_source_configured(" me/repo "));
    }

    /// EN-04 / r7-wasm0a：内嵌的更新源来自 hm-app `Cargo.toml` 的 `[package.metadata.hearthmate]`
    /// （`build.rs` → `HM_UPDATE_REPO`），不再 `include_str!` 仓库根 package.json；解析口径与环境变量同。
    #[test]
    fn bundled_update_repo_comes_from_cargo_metadata() {
        let manifest = include_str!("../Cargo.toml");
        assert!(
            manifest.contains("[package.metadata.hearthmate]"),
            "hm-app Cargo.toml 须保留 [package.metadata.hearthmate]（D3 更新源）"
        );
        let line = manifest
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with("update-repo"))
            .expect("hm-app Cargo.toml 缺 update-repo 行（D3）");
        assert!(
            line.contains(&format!("\"{BUNDLED_UPDATE_REPO}\"")),
            "build.rs 读出的 {BUNDLED_UPDATE_REPO:?} 与 Cargo.toml 的 `{line}` 不一致"
        );
        let resolved = resolve_update_repo(|_| None, BUNDLED_UPDATE_REPO);
        if update_source_configured(BUNDLED_UPDATE_REPO) {
            assert_eq!(resolved, BUNDLED_UPDATE_REPO.trim());
        } else {
            assert_eq!(resolved, "");
        }
        // 环境变量仍优先于内嵌值
        assert_eq!(
            resolve_update_repo(|_| Some("env/repo".to_string()), BUNDLED_UPDATE_REPO),
            "env/repo"
        );
    }

    #[test]
    fn repo_resolution_prefers_env_then_bundled() {
        assert_eq!(
            resolve_update_repo(|_| Some("env/repo".to_string()), "pkg/repo"),
            "env/repo"
        );
        assert_eq!(resolve_update_repo(|_| None, "pkg/repo"), "pkg/repo");
        assert_eq!(resolve_update_repo(|_| None, " pkg/repo "), "pkg/repo");
        // 环境变量为空串等于没设，回落内嵌值
        assert_eq!(
            resolve_update_repo(|_| Some(String::new()), "pkg/repo"),
            "pkg/repo"
        );
        // 环境变量脏 → 整体视为未配置（不回落内嵌值，与 TS 同）
        assert_eq!(
            resolve_update_repo(|_| Some("not a repo".to_string()), "pkg/repo"),
            ""
        );
        // 内嵌值为空 / 形状不对
        assert_eq!(resolve_update_repo(|_| None, ""), "");
        assert_eq!(resolve_update_repo(|_| None, "not a repo"), "");
    }

    struct Fake(Result<Value, (u16, String)>);
    impl JsonFetcher for Fake {
        fn fetch_json(&self, _url: &str) -> Result<Value, (u16, String)> {
            self.0.clone()
        }
    }

    #[test]
    fn check_maps_404_to_no_error() {
        let r = run_update_check("u", "0.9.0", &Fake(Err((404, "not found".to_string()))));
        assert_eq!(r, UpdateCheckResult::default());
        let bad = run_update_check("u", "0.9.0", &Fake(Err((500, "  ".to_string()))));
        assert_eq!(bad.error.as_deref(), Some("update check failed"));
        let ok = run_update_check("u", "0.9.0", &Fake(Ok(json!({ "tag_name": "v0.9.5" }))));
        assert_eq!(ok.available.as_deref(), Some("v0.9.5"));
        assert!(ok.error.is_none());
        // 占位 fetcher 恒失败但不 panic
        let stub = run_update_check("u", "0.9.0", &UnavailableFetcher);
        assert!(stub.error.is_some());
        assert!(stub.available.is_none());
    }

    #[test]
    fn tag_name_extraction_is_defensive() {
        assert!(github_release_tag_name(&json!([])).is_none());
        assert!(github_release_tag_name(&json!("x")).is_none());
        assert_eq!(
            github_release_tag_name(&json!({"tag_name": "v1"})),
            Some(&json!("v1"))
        );
        assert_eq!(update_check_error_message("  boom  "), "boom");
    }
}
