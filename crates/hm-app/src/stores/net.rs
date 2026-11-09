//! 取数客户端与国服网络：建客户端（手动 / 跟随系统代理）、系统代理签名与节流复查、出站记账装饰器、
//! 数据源基址、网络健康与国服官网卡库兜底。

use super::*;

/// 生产客户端外面套记账装饰器：离线快照模式下收紧超时、取消重试，结果记回 `health`。
pub(super) fn tracked(
    client: Arc<dyn HttpClient>,
    health: &Arc<NetHealthTracker>,
) -> Arc<dyn HttpClient> {
    Arc::new(HealthTrackingHttpClient::new(client, Arc::clone(health)))
}

impl Stores {
    /// 单测用：换取数客户端（生产路径经 [`Stores::apply_proxy`]）。
    #[cfg(test)]
    pub fn set_http_for_test(&self, http: Arc<dyn HttpClient>) {
        let mut slot = self.http.write();
        slot.client = http;
        slot.system_sig = None;
    }

    /// 单测用：换系统代理签名的探针（生产读注册表 / 环境变量）并按「跟随系统代理」重建。
    #[cfg(test)]
    pub fn set_system_proxy_probe_for_test(&self, probe: Arc<dyn Fn() -> String + Send + Sync>) {
        let mut slot = self.http.write();
        slot.system_sig = Some(probe());
        slot.probe = probe;
    }

    /// 当前取数客户端（跟随 `proxyMode` / `proxyUrl` 变化）。
    ///
    /// 「跟随系统代理」时，系统代理设置只在建客户端那一刻读一次（Windows：IE 代理设置——自动检测 /
    /// 设置脚本 / 固定代理 / 绕过表，IR2-D-02 起经 WinHTTP 逐地址解析；其它平台：代理环境变量）。这里出网前
    /// 比对签名（节流 [`PROXY_PROBE_INTERVAL_MS`]），变了就按同一设置重建——开机自启时 HearthMate 先于
    /// Clash / v2rayN 起来、或中途开关系统代理 / 改 PAC 地址 / 勾「自动检测设置」，都不必再重启。
    #[must_use]
    pub fn http(&self) -> Arc<dyn HttpClient> {
        let (client, sig, probe) = {
            let slot = self.http.read();
            (
                Arc::clone(&slot.client),
                slot.system_sig.clone(),
                Arc::clone(&slot.probe),
            )
        };
        let Some(sig) = sig else {
            return client;
        };
        let now = Clock::System.now_ms();
        let last = self.proxy_checked_at.load(Ordering::Relaxed);
        if last != 0 && now - last < PROXY_PROBE_INTERVAL_MS {
            return client;
        }
        self.proxy_checked_at.store(now, Ordering::Relaxed);
        let current = probe();
        if current == sig {
            return client;
        }
        let mut slot = self.http.write();
        if slot.system_sig.as_deref() != Some(sig.as_str()) {
            // 别的线程已经重建过
            return Arc::clone(&slot.client);
        }
        let snapshot = SettingsSnapshot {
            proxy_mode: slot.proxy_mode.clone(),
            proxy_url: slot.proxy_url.clone(),
            ..SettingsSnapshot::default()
        };
        tracing::info!(
            "[net] 系统代理变了，重建取数客户端（{}）",
            describe_system_proxy(&current)
        );
        slot.client = tracked(build_http_client(&snapshot), &self.net_health);
        slot.system_sig = Some(current);
        // 网络路径变了：离线快照模式重新判定
        self.net_health.reset();
        Arc::clone(&slot.client)
    }

    /// 出网整轮失败后调：下一次 [`Stores::http`] 立即重新比对系统代理（不等节流窗）。
    pub fn recheck_system_proxy(&self) {
        self.proxy_checked_at.store(0, Ordering::Relaxed);
    }

    /// 设置里的代理变了：重建取数客户端。
    pub fn apply_proxy(&self, settings: &SettingsSnapshot) -> Result<(), ProxyApplyError> {
        let (client, applied) = build_http_client_checked(settings);
        let next = tracked(client, &self.net_health);
        {
            let mut slot = self.http.write();
            let probe = Arc::clone(&slot.probe);
            *slot = HttpSlot::new(next, settings);
            slot.probe = Arc::clone(&probe);
            if slot.system_sig.is_some() {
                slot.system_sig = Some(probe());
            }
        }
        // 换了代理就重新判定离线快照模式；国服兜底开关同属网络组设置
        self.net_health.reset();
        self.cn_fallback_enabled
            .store(settings.cn_cards_fallback, Ordering::Relaxed);
        let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
        tracing::info!(
            "[net] 代理口径：{}",
            hm_data::net::policy::proxy_config_summary(&config)
        );
        applied
    }

    /// 数据源基址（镜像覆盖后的）。
    #[must_use]
    pub fn data_sources(&self) -> &DataSourceBases {
        &self.data_sources
    }

    /// 出站请求记账（离线快照模式）。
    #[cfg(test)]
    #[must_use]
    pub fn net_health(&self) -> &Arc<NetHealthTracker> {
        &self.net_health
    }

    /// 国服官网卡库兜底的状态。
    #[must_use]
    pub fn cn_fallback(&self) -> &CnCardsFallback {
        &self.cn_fallback
    }

    /// 设置里开了国服官网卡库兜底。
    #[must_use]
    pub fn cn_fallback_enabled(&self) -> bool {
        self.cn_fallback_enabled.load(Ordering::Relaxed)
    }

    /// 单测用：直接拨国服兜底开关（生产路径经 [`Stores::apply_proxy`]，那条会重建取数客户端）。
    #[cfg(test)]
    pub fn set_cn_fallback_enabled_for_test(&self, on: bool) {
        self.cn_fallback_enabled.store(on, Ordering::Relaxed);
    }

    /// `hs.netHealth`：离线快照模式，或国服兜底已开启但最近一次失败时下发；一切正常时 `None`。
    #[must_use]
    pub fn net_health_vm(&self) -> Option<hm_contract::types::NetHealthVM> {
        let status = self.net_health.status();
        let cn_fallback_error = if self.cn_fallback_enabled() {
            self.cn_fallback.last_error()
        } else {
            None
        };
        if !status.slow && cn_fallback_error.is_none() {
            return None;
        }
        Some(hm_contract::types::NetHealthVM {
            slow: status.slow,
            slow_since: status.slow_since,
            cn_fallback_error,
        })
    }

    /// 离线快照模式翻转过 / 国服兜底可用性翻转过、该广播一帧了（取走标记）。
    pub fn take_net_health_dirty(&self) -> bool {
        let net = self.net_health.take_changed();
        let cn = self.cn_fallback.take_changed();
        net || cn
    }
}

/// 系统代理签名的最短比对间隔。
pub(super) const PROXY_PROBE_INTERVAL_MS: i64 = 2_000;

impl std::fmt::Debug for HttpSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpSlot")
            .field("proxy_mode", &self.proxy_mode)
            .field("system_sig", &self.system_sig)
            .finish_non_exhaustive()
    }
}

impl HttpSlot {
    pub(super) fn new(client: Arc<dyn HttpClient>, settings: &SettingsSnapshot) -> Self {
        let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
        let follows_system = config.mode == Some("system");
        let probe: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(system_proxy_signature);
        Self {
            client,
            proxy_mode: settings.proxy_mode.clone(),
            proxy_url: settings.proxy_url.clone(),
            system_sig: follows_system.then(|| probe()),
            probe,
        }
    }
}

/// 系统代理签名：Windows 读 `HKCU\…\Internet Settings` 的
/// `ProxyEnable` / `ProxyServer` / `ProxyOverride` / `AutoConfigURL`，外加经 WinHTTP 读的「自动检测设置」
/// （它不在这几个字符串值里；这几项都进「跟随系统」的解析计划，变了就重建客户端、重读计划）；
/// 其它平台读代理环境变量。
#[cfg(windows)]
pub(super) fn system_proxy_signature() -> String {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
    else {
        return String::new();
    };
    let enable: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    let server: String = key.get_value("ProxyServer").unwrap_or_default();
    let bypass: String = key.get_value("ProxyOverride").unwrap_or_default();
    let pac: String = key.get_value("AutoConfigURL").unwrap_or_default();
    let auto = u8::from(crate::system_proxy::ie_auto_detect());
    format!("enable={enable}|server={server}|bypass={bypass}|pac={pac}|auto={auto}")
}

#[cfg(not(windows))]
pub(super) fn system_proxy_signature() -> String {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ]
    .iter()
    .map(|k| format!("{k}={}", std::env::var(k).unwrap_or_default()))
    .collect::<Vec<_>>()
    .join("|")
}

/// 日志用：签名里带设置脚本（PAC）或「自动检测设置」（WPAD）时点明按 WinHTTP 逐地址解析；
/// PAC 地址去掉账号口令与查询串（有的带令牌）。
pub(super) fn describe_system_proxy(sig: &str) -> String {
    use hm_data::net::system_proxy::redact_pac_url;
    let mut auto_sources: Vec<String> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for kv in sig.split('|') {
        match kv.strip_prefix("pac=").filter(|url| !url.is_empty()) {
            Some(url) => {
                let url = redact_pac_url(url);
                auto_sources.push(format!("设置脚本 PAC（{url}）"));
                shown.push(format!("pac={url}"));
            }
            None => {
                if kv == "auto=1" {
                    auto_sources.insert(0, "自动检测（WPAD）".to_string());
                }
                shown.push(kv.to_string());
            }
        }
    }
    let shown = shown.join("|");
    if auto_sources.is_empty() {
        return shown;
    }
    format!(
        "{shown}；系统代理用 {}，按 WinHTTP 逐地址解析，都不可用时回落固定代理 / 直连",
        auto_sources.join(" + ")
    )
}

/// 按设置里的代理口径建一个 [`HttpClient`]。
///
/// `proxyMode = manual` 且地址合法 → 走该代理；`direct` → 不走代理；
/// 其余（含 `manual` 但地址非法）→ 跟随系统：Windows 按 WinHTTP 解析 PAC / WPAD / 固定代理
/// （[`crate::system_proxy::system_mode_proxy`]），其它平台沿用 reqwest 的环境变量口径。
/// 每次建都改写诊断摘要 [`crate::system_proxy::proxy_route_report`]。
#[must_use]
pub fn build_http_client(settings: &SettingsSnapshot) -> Arc<dyn HttpClient> {
    build_http_client_checked(settings).0
}

#[derive(Debug, thiserror::Error)]
pub enum ProxyApplyError {
    #[error("manual proxy URL is invalid; using system proxy")]
    InvalidManualUrl,
    #[error("manual proxy URL was rejected: {0}; using system proxy")]
    Rejected(String),
}

pub(super) fn build_http_client_checked(
    settings: &SettingsSnapshot,
) -> (Arc<dyn HttpClient>, Result<(), ProxyApplyError>) {
    let mut config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    let applied = if settings.proxy_mode == "manual" && config.proxy_rules.is_none() {
        Err(ProxyApplyError::InvalidManualUrl)
    } else {
        Ok(())
    };
    let applied = match &config.proxy_rules {
        Some(rules) => reqwest::Proxy::all(hm_data::net::policy::reqwest_proxy_url(rules))
            .map(|_| ())
            .map_err(|error| ProxyApplyError::Rejected(error.to_string())),
        None => applied,
    };
    if applied.is_err() {
        config = resolve_proxy_config(Some("system"), None);
    }
    let client = build_http_client_from(&config);
    if let Err(error) = &applied {
        tracing::warn!("[net] {error}");
        crate::system_proxy::set_proxy_route_report(format!(
            "manual invalid, fell back to system: {error}"
        ));
    }
    (client, applied)
}

/// 按设置里的代理口径建一个**原始** reqwest 阻塞客户端（不跟随重定向；手动 / 直连两路不改写诊断摘要，
/// 跟随系统一路由 [`crate::system_proxy::system_mode_proxy`] 照常写——同一份设置，写的内容与取数客户端一致）。
///
/// 给要自己读 4xx 响应体的调用方用（Twitch 授权，[`crate::integrations::twitch_auth`]）；
/// 取数一律走 [`build_http_client`]。建不起来把 reqwest 的错误原样交回，由调用方决定怎么降级。
pub fn build_raw_http_client(
    settings: &SettingsSnapshot,
) -> Result<reqwest::blocking::Client, reqwest::Error> {
    let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    reqwest_builder_from(&config, false).build()
}

/// 建连（TCP + 代理隧道 + TLS 握手）的超时上限（真机验收 H-2）。此前只有每次请求的总超时：代理指向不应答的
/// 地址 / 连接被阻断时，每次尝试都要等满总超时（卡表正文 15 s × 3 次），「刷新卡牌数据」半分钟以上没有结论。
/// 取 8 s：与 build 探测的总超时同值，慢链路上正常的握手远不到这个数。
pub(crate) const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// 按代理口径配好 reqwest 构建器（不跟随重定向、建连超时 [`HTTP_CONNECT_TIMEOUT`]）。`report` 为真时手动 / 直连
/// 两路改写诊断摘要 [`crate::system_proxy::proxy_route_report`]（取数客户端报；旁路客户端不覆盖它）。
pub(super) fn reqwest_builder_from(
    config: &hm_data::net::policy::ProxyConfig,
    report: bool,
) -> reqwest::blocking::ClientBuilder {
    let set_report = |text: String| {
        if report {
            crate::system_proxy::set_proxy_route_report(text);
        }
    };
    let mut builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(HTTP_CONNECT_TIMEOUT);
    if config.mode == Some("direct") {
        builder = builder.no_proxy();
        set_report("direct".to_string());
    } else if let Some(rules) = &config.proxy_rules {
        // socks 需要 reqwest 的 `socks` 特性（工作区 Cargo.toml）；绕过串要换成
        // reqwest 的逗号口径，否则分号串整条被当成一个域名、本机地址也走代理。
        match reqwest::Proxy::all(hm_data::net::policy::reqwest_proxy_url(rules)) {
            Ok(proxy) => {
                let bypass = hm_data::net::policy::reqwest_no_proxy_list(
                    config.proxy_bypass_rules.as_deref().unwrap_or_default(),
                );
                builder = builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_string(&bypass)));
                set_report(format!("manual {rules}"));
            }
            Err(e) => {
                tracing::warn!("[net] 手动代理地址不可用，回落 reqwest 的系统代理口径：{e}");
                set_report(format!(
                    "manual {rules} rejected by reqwest, fell back to reqwest system proxy"
                ));
            }
        }
    } else if let Some(proxy) = crate::system_proxy::system_mode_proxy() {
        // 跟随系统：Windows 上逐地址解析 PAC / WPAD / 固定代理（自定义代理会关掉 reqwest
        // 自带的系统代理匹配器，由解析器管全部来源）；`None` = 沿用 reqwest（其它平台 / 环境变量优先）
        builder = builder.proxy(proxy);
    }
    builder
}

pub(super) fn build_http_client_from(
    config: &hm_data::net::policy::ProxyConfig,
) -> Arc<dyn HttpClient> {
    use hm_data::net::http_client::ReqwestHttpClient;
    match reqwest_builder_from(config, true).build() {
        Ok(client) => Arc::new(ReqwestHttpClient::with_client(client)),
        Err(e) => {
            tracing::error!("[net] 取数客户端构建失败，本次会话离线：{e}");
            Arc::new(hm_data::net::http_client::OfflineHttpClient)
        }
    }
}
