//! GitHub Releases 更新检查（`src/main/version.ts` 的 Rust 对位）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `isNewerVersion` | [`is_newer_version`] |
//! | `newerReleaseTag` | [`newer_release_tag`] |
//! | `githubReleasesLatestUrl` | [`github_releases_latest_url`] |
//! | `githubReleaseTagName` | [`github_release_tag_name`] |
//! | `updateCheckAllowed` / `githubReleaseShouldNotify` | [`update_check_allowed`] / [`release_should_notify`] |
//! | `githubReleasesFetchHeaders` | [`GITHUB_HEADERS`] |
//! | `readPackageUpdateRepo` / `resolveUpdateRepo` / `UPDATE_REPO_ENV` | [`read_package_update_repo`] / [`resolve_update_repo`] / [`UPDATE_REPO_ENV`] |
//! | `updateCheckErrorMessage` | [`update_check_error_message`] |
//! | `runGithubUpdateCheck` | [`run_update_check`] |
//! | `UPDATE_CHECK_DELAY_MS` / `UPDATE_CHECK_TIMEOUT_MS` | 同名常量 |
//!
//! **默认关**：`checkUpdates` 出厂 false，且 `hearthmate.updateRepo` 为空时整条路径禁用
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
/// 编译期内嵌的仓库根 `package.json`（EN-04）。
///
/// 此前 boot 在**运行期**按 `CARGO_MANIFEST_DIR` 读编译机上的绝对路径，发布件里恒读不到，
/// D3 的「package.json 分支」形同虚设。改成 `include_str!` 后 cargo 会跟踪该文件，
/// 改 `hearthmate.updateRepo` 即触发重编；优先级仍是 `HEARTHMATE_UPDATE_REPO` > 本常量 > 空。
pub const BUNDLED_PACKAGE_JSON: &str = include_str!("../../../package.json");

/// 请求头（TS `githubReleasesFetchHeaders`）。
pub const GITHUB_HEADERS: [(&str, &str); 2] = [
    ("Accept", "application/vnd.github+json"),
    ("User-Agent", "HearthMate"),
];

/// 解析出的版本：`major.minor.patch` + 可选预发行标识。
type Parsed = (u64, u64, u64, String);

fn parse_version(v: &str) -> Option<Parsed> {
    let s = v.trim().strip_prefix('v').unwrap_or(v.trim());
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, p.to_string()),
        None => (s, String::new()),
    };
    if !pre.is_empty()
        && !pre
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return None;
    }
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next()?.parse().ok()?;
    let patch = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

/// 发行版本比较（TS `isNewerVersion`）。
///
/// 只认 `major.minor.patch`，可选 `v` 前缀与 `-pre` 标识；解析失败视为**不更新**
/// ——拿不准的时候不该骚扰用户。
#[must_use]
pub fn is_newer_version(remote: &str, local: &str) -> bool {
    let (Some(r), Some(l)) = (parse_version(remote), parse_version(local)) else {
        return false;
    };
    if (r.0, r.1, r.2) != (l.0, l.1, l.2) {
        return (r.0, r.1, r.2) > (l.0, l.1, l.2);
    }
    // 同核心版本：稳定版高于预发行；两个预发行按标识符字典序做保守比较
    match (r.3.is_empty(), l.3.is_empty()) {
        (true, false) => true,
        (false, true) => false,
        _ => r.3 > l.3,
    }
}

/// GitHub latest tag：比本地新则返回规范化 `vX.Y.Z`；否则 `None`（TS `newerReleaseTag`）。
#[must_use]
pub fn newer_release_tag(tag_name: Option<&Value>, local_version: &str) -> Option<String> {
    let tag = tag_name?.as_str()?.trim();
    if tag.is_empty() {
        return None;
    }
    let remote = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);
    let local = local_version
        .strip_prefix('v')
        .or_else(|| local_version.strip_prefix('V'))
        .unwrap_or(local_version);
    if remote.is_empty() || !is_newer_version(remote, local) {
        return None;
    }
    Some(format!("v{remote}"))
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

/// 允许发起检查：URL 合法 **且** 用户打开了 `checkUpdates`。
#[must_use]
pub fn update_check_allowed(url: Option<&str>, check_updates: bool) -> bool {
    url.is_some_and(|u| !u.is_empty()) && check_updates
}

/// 有新版本才通知。
#[must_use]
pub fn release_should_notify(tag: Option<&str>) -> bool {
    tag.is_some_and(|t| !t.is_empty())
}

/// `package.json` 里的构建期常量 `hearthmate.updateRepo`；缺省 / 非字符串回空串。
#[must_use]
pub fn read_package_update_repo(json: &str) -> String {
    serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|v| {
            v.get("hearthmate")?
                .get("updateRepo")?
                .as_str()
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_default()
}

/// 更新检查源解析（E-07 / ROADMAP D3）。
///
/// 环境变量 `HEARTHMATE_UPDATE_REPO` 优先，其次 `package.json` 的 `hearthmate.updateRepo`。
/// 两者都必须是 `owner/repo` 形状，否则视为未配置（回空串 → 不检查更新）。
pub fn resolve_update_repo(
    env: impl Fn(&str) -> Option<String>,
    read_package_json: impl Fn() -> Option<String>,
) -> String {
    let from_env = env(UPDATE_REPO_ENV).unwrap_or_default().trim().to_string();
    if !from_env.is_empty() {
        return if update_source_configured(&from_env) {
            from_env
        } else {
            String::new()
        };
    }
    let Some(pkg) = read_package_json() else {
        return String::new();
    };
    let from_pkg = read_package_update_repo(&pkg);
    if update_source_configured(&from_pkg) {
        from_pkg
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
    let should = ctx.with(|c| {
        let want = c.settings.flag("checkUpdates");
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
        crate::app::broadcast(&handle);
    });
}

#[cfg(test)]
mod tests {
    use super::{
        github_release_tag_name, github_releases_latest_url, is_newer_version, newer_release_tag,
        read_package_update_repo, release_should_notify, resolve_update_repo, run_update_check,
        update_check_allowed, update_check_error_message, update_source_configured, JsonFetcher,
        UnavailableFetcher, UpdateCheckResult, BUNDLED_PACKAGE_JSON,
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
        assert!(release_should_notify(Some("v1.0.0")));
        assert!(!release_should_notify(None));
        assert!(!release_should_notify(Some("")));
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
        // 未配置 / 开关关掉都不发网
        assert!(!update_check_allowed(None, true));
        assert!(!update_check_allowed(Some("https://x"), false));
        assert!(update_check_allowed(Some("https://x"), true));
    }

    /// EN-04：内嵌的就是仓库根 package.json，且解析口径与运行期读文件一致。
    #[test]
    fn bundled_package_json_is_repo_root_manifest() {
        let v: serde_json::Value =
            serde_json::from_str(BUNDLED_PACKAGE_JSON).expect("package.json");
        assert_eq!(v["name"], "hearthmate");
        assert!(
            v["hearthmate"].get("updateRepo").is_some(),
            "hearthmate.updateRepo 字段须保留（D3）"
        );
        let expected = read_package_update_repo(BUNDLED_PACKAGE_JSON);
        let resolved = resolve_update_repo(|_| None, || Some(BUNDLED_PACKAGE_JSON.to_string()));
        if update_source_configured(&expected) {
            assert_eq!(resolved, expected);
        } else {
            assert_eq!(resolved, "");
        }
        // 环境变量仍优先于内嵌值
        assert_eq!(
            resolve_update_repo(
                |_| Some("env/repo".to_string()),
                || Some(BUNDLED_PACKAGE_JSON.to_string())
            ),
            "env/repo"
        );
    }

    #[test]
    fn repo_resolution_prefers_env_then_package_json() {
        let pkg = || Some(r#"{"hearthmate":{"updateRepo":"pkg/repo"}}"#.to_string());
        assert_eq!(
            resolve_update_repo(|_| Some("env/repo".to_string()), pkg),
            "env/repo"
        );
        assert_eq!(resolve_update_repo(|_| None, pkg), "pkg/repo");
        // 环境变量脏 → 整体视为未配置（不回落 package.json，与 TS 同）
        assert_eq!(
            resolve_update_repo(|_| Some("not a repo".to_string()), pkg),
            ""
        );
        // package.json 读不到 / 无字段
        assert_eq!(resolve_update_repo(|_| None, || None), "");
        assert_eq!(resolve_update_repo(|_| None, || Some("{}".to_string())), "");
        assert_eq!(read_package_update_repo("{ bad json"), "");
        assert_eq!(
            read_package_update_repo(r#"{"hearthmate":{"updateRepo":7}}"#),
            ""
        );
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
