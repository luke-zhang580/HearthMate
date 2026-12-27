//! 加载：本地缓存读取与校验、随包快照、下载计划与分阶段加载、牌集缓存、Firestone 包注入。

use super::*;

impl CardsDb {
    /// 只读本地缓存（不下载）：离线回放工具用。成功返回 `true`。
    pub fn load_cache_only(&mut self, locale: &str) -> bool {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        load_cards_cache_only_phased(&cell, locale)
    }

    /// 测试：不经网络与缓存，直接注入卡牌数据；卡面上的 `mechanics` 就是全部补充事实。
    #[cfg(any(test, feature = "test-support"))]
    pub fn load_from_array(&mut self, raw: Vec<CardDataWire>) {
        self.inject(raw, None, &FactsSource::AsGiven);
    }

    /// 测试（金标读离线快照）：保留快照明确的构建号；没有版本的数组不得继承上次卡库的版本。补充事实按
    /// “卡表就是这个 build”取。
    #[cfg(any(test, feature = "test-support"))]
    pub fn load_from_array_with_build(&mut self, raw: Vec<CardDataWire>, build: Option<i64>) {
        self.inject(raw, build, &FactsSource::exact(build));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn inject(
        &mut self,
        raw: Vec<CardDataWire>,
        build: Option<i64>,
        facts: &FactsSource,
    ) {
        self.index(raw, facts, build);
        self.build = build;
        self.loaded_locale = Some(self.locale.clone());
        self.status = CardsDbStatus::Ready;
        self.mark_changed();
    }

    /// 优先读本地缓存；无缓存、缓存损坏或强制刷新时从 HearthstoneJSON 下载。
    ///
    /// 加载状态约束：
    /// - 磁盘命中为同步读取，不进入 `Downloading` 状态（该状态仅表示真的在走网络）；
    /// - 缓存解析 / 校验失败会删除坏文件并落入网络下载分支（自愈）；
    /// - 下载失败时：目标 locale 有可用数据（内存或磁盘）才报 `Ready`，否则 `Error`。
    ///
    /// 这是独占借用的便捷入口；共享库（[`CardsService`](crate::cards::service::CardsService) 的 `Mutex`）
    /// 走 [`load_cards_phased`]，两者是**同一段**分段流程，只是「锁」换成了 `&mut`。
    pub fn load(&mut self, http: &dyn HttpClient, locale: &str, force_download: bool) {
        self.load_with_progress(http, locale, force_download, |_, _| {});
    }

    /// [`CardsDb::load`] + 卡库正文的流式字节进度。回调只覆盖大卡库正文，
    /// 不把 8 KiB build 探测混入同一个进度条。
    pub fn load_with_progress(
        &mut self,
        http: &dyn HttpClient,
        locale: &str,
        force_download: bool,
        progress: impl FnMut(u64, Option<u64>),
    ) {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        load_cards_phased(&cell, http, locale, force_download, progress);
    }

    /// 分段加载的第一步（锁内、纯内存）：记下目标语言，取一份路径与超时配置；顺手删同语言旧版本缓存。
    pub(super) fn begin_load(&mut self, locale: &str) -> CardsLoadPlan {
        prune_stale_cache_versions(&self.cache_dir, locale);
        self.locale = locale.to_string();
        CardsLoadPlan {
            locale: locale.to_string(),
            cache: self.cache_path(locale),
            meta: self.meta_path(locale),
            bundled_dir: self.bundled_dir.clone(),
            fetch_timeout: self.fetch_timeout,
            cache_ttl_ms: self.cache_ttl_ms,
            download_max_attempts: self.download_max_attempts,
            download_retry_base_delay: self.download_retry_base_delay,
            sources: self.sources.clone(),
            validator: (self.loaded_locale.as_deref() == Some(locale))
                .then(|| self.card_validator.clone())
                .flatten(),
        }
    }

    /// 换上一份在锁外建好的索引（锁内只做字段交换 + 清池缓存）。
    pub(super) fn install_index(&mut self, index: CardIndex, locale: &str) {
        self.card_validator = None;
        self.facts_build = index.facts_build;
        self.index = std::sync::Arc::new(index);
        self.clear_pool_caches();
        self.loaded_locale = Some(locale.to_string());
        self.mark_content_changed();
    }

    /// 落盘结果记账（失败只记 `persist_error`，内存已可用）。
    pub(super) fn note_persist(&mut self, result: Result<(), crate::fs::FsError>) {
        match result {
            Ok(()) => self.persist_error = None,
            Err(err) => {
                tracing::warn!("[cards] cache persist failed: {err}");
                self.persist_error = Some(err.to_string());
            }
        }
    }

    pub(super) fn mark_loaded(&mut self, source: CardsDbSource, build: Option<i64>) {
        self.source = Some(source);
        self.build = build;
        self.status = CardsDbStatus::Ready;
        self.error = None;
        self.mark_changed();
    }

    fn has_loaded_cards(&self, locale: &str) -> bool {
        self.loaded_locale.as_deref() == Some(locale) && !self.index.cards.is_empty()
    }

    fn keep_newer_cards(
        &mut self,
        locale: &str,
        candidate: Option<i64>,
        latest: Option<i64>,
        reject_unverified: bool,
    ) -> bool {
        if !self.has_loaded_cards(locale) {
            return false;
        }
        let Some(loaded) = self.build else {
            return false;
        };
        let keep = match candidate {
            None => reject_unverified,
            Some(candidate) => loaded > candidate,
        };
        if keep {
            if latest.is_some() {
                self.latest_build = latest;
            }
            self.status = CardsDbStatus::Ready;
            self.error = None;
            self.mark_changed();
            return true;
        }
        false
    }

    /// 加载中途 panic：停在「下载中」的状态改成错误。上一次失败的原因不属于这一次，一并清掉。
    pub(in crate::cards) fn abort_download(&mut self) {
        if self.status == CardsDbStatus::Downloading {
            self.status = CardsDbStatus::Error;
            self.error = None;
            self.mark_changed();
        }
    }

    pub(super) fn load_card_sets_cache(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.card_sets_path()) else {
            return;
        };
        let Some(cache) = sets::decode_card_sets_cache(&text) else {
            return;
        };
        self.standard_sets_build = cache.standard_build;
        if let Some(standard) = cache.standard {
            self.derived_standard = Some(standard.into_iter().collect());
        }
        if let Some(arena) = cache.arena {
            if let Some(reason) = arena_season_mismatch(&arena) {
                self.arena_sets_state.last_error = Some(reason);
            } else {
                self.derived_arena = Some(arena.into_iter().collect());
                self.arena_sets_build = cache.arena_build;
            }
        }
    }

    /// 只准备缓存正文；`pool` 盖当前 build 的章，另一份沿用原章。落盘由 phased 入口在锁外执行。
    pub(super) fn stage_card_sets_cache(&self, pool: sets::CardSetsPool) -> CardSetsWrite {
        let sorted = |set: &Option<IndexSet<String>>| -> Option<Vec<String>> {
            set.as_ref().map(|s| {
                let mut v: Vec<String> = s.iter().cloned().collect();
                v.sort();
                v
            })
        };
        let (standard_build, arena_build) = match pool {
            sets::CardSetsPool::Standard => (self.build, self.arena_sets_build),
            sets::CardSetsPool::Arena => (
                self.standard_sets_build,
                self.derived_arena.as_ref().and(self.build),
            ),
        };
        let cache = sets::CardSetsCache::new(
            standard_build,
            arena_build,
            sorted(&self.derived_standard),
            sorted(&self.derived_arena),
        );
        CardSetsWrite {
            path: self.card_sets_path(),
            cache,
        }
    }

    /// 合并本机 Firestone 解包的 `RELATED_CARDS` / `DARK_GIFTS`。
    pub fn load_firestone_pack(&mut self, pack: Option<&FirestonePack>) {
        let empty = firestone::empty_firestone_pack();
        let data = match pack {
            Some(p) if !p.related.is_empty() => p,
            _ => &empty,
        };
        self.firestone_related.clear();
        self.firestone_parents.clear();
        self.dark_gifts.clear();
        self.firestone_groups = data.groups.clone();
        self.firestone_version = (data.version != "0").then(|| data.version.clone());
        self.firestone_related_count = 0;
        for (src, ids) in &data.related {
            if ids.is_empty() {
                continue;
            }
            self.firestone_related_count += 1;
            for key in card_id_lookup_keys(src) {
                self.firestone_related
                    .entry(key)
                    .or_insert_with(|| ids.clone());
            }
            for id in ids {
                for child_key in card_id_lookup_keys(id) {
                    let parents = self.firestone_parents.entry(child_key).or_default();
                    if !parents.iter().any(|p| p == src) {
                        parents.push(src.clone());
                    }
                }
            }
        }
        for id in data.groups.get("DARK_GIFTS").map_or(&[][..], Vec::as_slice) {
            for key in card_id_lookup_keys(id) {
                self.dark_gifts.insert(key);
            }
        }
        self.mark_content_changed();
    }
}

#[derive(Debug)]
pub(super) enum CardsDownload {
    NotModified(CardsValidator),
    Updated {
        cards: Vec<CardDataWire>,
        stamp: Option<i64>,
        validator: Option<CardsValidator>,
        /// 继承比对要用的原始记录；卡表就是审阅过的 build 时不取。
        records: Option<Vec<CardRecord>>,
    },
}

/// 下载到的卡表与上一份审阅过的 build 的比对。
#[derive(Debug)]
pub(super) enum Comparison {
    /// 卡表就是审阅过的 build，或没有可比的。
    NotNeeded,
    /// 比过了，随 meta 落盘；`changed` 为 `None`：数据源没有那份卡表，审阅 build 换掉之前不再试。
    Done {
        from: i64,
        changed: Option<Vec<String>>,
    },
    /// 这次没比成：不留 validator，下回整份重下再比。
    Retry,
}

/// 卡表下载的条数劣化闸门：新卡表不足当前同语言卡库的这个比例即拒收、保留旧库。
pub const CARDS_DOWNLOAD_MIN_RATIO: f64 = 0.9;

/// 卡表缓存文件名里的版本号；卡表形态变了就加一（v7：`card-support-questions.md` Q21 的 `elite`）。
pub(super) const CARDS_CACHE_VERSION: u32 = 7;

/// 同语言旧版本的卡表缓存（`cards-<locale>-v<N>.json` 与 `.meta.json`，N 不是 [`CARDS_CACHE_VERSION`]）不会再被读，
/// 读本地时删掉；缓存能重新下载，不留 `.corrupt-*` 备份。
pub(super) fn prune_stale_cache_versions(dir: &Path, locale: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("cards-{locale}-v");
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(rest) = name
            .strip_prefix(&prefix)
            .and_then(|r| r.strip_suffix(".json"))
        else {
            continue;
        };
        let version = rest.strip_suffix(".meta").unwrap_or(rest);
        if version
            .parse::<u32>()
            .is_ok_and(|v| v != CARDS_CACHE_VERSION)
        {
            if let Err(err) = std::fs::remove_file(entry.path()) {
                tracing::debug!("[cards] stale cache {name} not removed: {err}");
            }
        }
    }
}

impl CardsLoadPlan {
    /// 读本地数据（**无锁**）：损坏的缓存文件就地删除（自愈），与旧 `load_local_data` 同序；同语言旧版本的缓存一并删掉。
    pub(super) fn read_local(&self) -> Option<LocalCardsRead> {
        if let Some(dir) = self.cache.parent() {
            prune_stale_cache_versions(dir, &self.locale);
        }
        if let Some(cached) = read_cached_cards(&self.cache, read_cache_meta_at(&self.meta), |b| {
            self.sources.hsjson_build_cards_url(b, &self.locale)
        }) {
            let build = cached.build;
            // 随包快照比缓存新（较久没联网后升级了 HearthMate，而启动探测 / 下载又失败）
            // 就改用随包——旧实现有缓存就不看随包，离线时旧缓存永远压过更新的随包快照
            if let Some(cached_build) = build {
                let bundled =
                    peek_bundled_snapshot_build(self.bundled_dir.as_deref(), &self.locale);
                if bundled.is_some_and(|b| b > cached_build) {
                    if let Some(snapshot) =
                        load_bundled_snapshot_at(self.bundled_dir.as_deref(), &self.locale)
                    {
                        tracing::info!(
                            "[cards] 随包卡库 build {} 新于缓存 {cached_build}，改用随包",
                            snapshot.build
                        );
                        return Some(LocalCardsRead {
                            source: CardsDbSource::Bundled,
                            build: Some(snapshot.build),
                            exact_build: Some(snapshot.build),
                            facts: FactsSource::exact(Some(snapshot.build)),
                            supersedes_cache: true,
                            cards: snapshot.cards,
                            validator: None,
                        });
                    }
                }
            }
            if build.is_none() {
                if let Some(bundled) = self.bundled_over_unstamped(cached.cards.len()) {
                    return Some(bundled);
                }
            }
            return Some(LocalCardsRead {
                source: CardsDbSource::Cache,
                build,
                exact_build: cached.exact_build,
                facts: cached.facts,
                supersedes_cache: false,
                cards: cached.cards,
                validator: cached
                    .validator
                    .filter(|v| v.locale == self.locale && v.build == build),
            });
        }
        let snapshot = load_bundled_snapshot_at(self.bundled_dir.as_deref(), &self.locale)?;
        Some(LocalCardsRead {
            source: CardsDbSource::Bundled,
            build: Some(snapshot.build),
            exact_build: Some(snapshot.build),
            facts: FactsSource::exact(Some(snapshot.build)),
            supersedes_cache: false,
            cards: snapshot.cards,
            validator: None,
        })
    }

    /// 缓存无法确定 build 时，按张数与随包快照比较：
    /// 随包更多就改用随包，并写成带 build 的缓存。
    pub(super) fn bundled_over_unstamped(&self, cached: usize) -> Option<LocalCardsRead> {
        let snapshot = load_bundled_snapshot_at(self.bundled_dir.as_deref(), &self.locale)?;
        let bundled = snapshot.cards.len();
        if bundled <= cached {
            return None;
        }
        tracing::info!(
            "[cards] 缓存没有 build 记录（{cached} 张），随包卡库 build {} 有 {bundled} 张，改用随包",
            snapshot.build
        );
        Some(LocalCardsRead {
            source: CardsDbSource::Bundled,
            build: Some(snapshot.build),
            exact_build: Some(snapshot.build),
            facts: FactsSource::exact(Some(snapshot.build)),
            supersedes_cache: true,
            cards: snapshot.cards,
            validator: None,
        })
    }

    /// 线上当前 build 号：8 KB 的目录索引，一次尝试 + 短超时（**无锁**）。
    pub(super) fn fetch_latest_build(&self, http: &dyn HttpClient) -> Option<i64> {
        self.probe_latest_build(http).0
    }

    /// [`Self::fetch_latest_build`] 的完整形态：另报这次探测是否**根本没连上**（本端超时 / 传输层失败——
    /// 断网、代理指向死端口、被阻断；服务端回了任何 HTTP 状态都不算）。
    pub(super) fn probe_latest_build(&self, http: &dyn HttpClient) -> (Option<i64>, bool) {
        let req = HttpRequest::new(
            self.sources.hsjson_latest_index_url(),
            LATEST_INDEX_MAX_BYTES,
            self.fetch_timeout.min(Duration::from_millis(8_000)),
        );
        match http.fetch_bytes_limited(&req) {
            Ok(body) => (parse_hsjson_build(&String::from_utf8_lossy(&body)), false),
            Err(e) => (
                None,
                matches!(e, HttpError::Timeout | HttpError::Network(_)),
            ),
        }
    }

    /// 从 HearthstoneJSON 下载并裁剪为 `CardData` 列表（**无锁**）。返回卡表与它**确定**对应的 build。
    ///
    /// `latest/` 别名与目录索引在 CDN 上各自缓存
    /// （`max-age=60, stale-while-revalidate=1800`；实抓到索引 `REVALIDATED` 的同时别名卡表
    /// `UPDATING`、`age: 284`，即正拿旧副本应答），上游发布也要先传 build 目录、约 3 s 后才拷到
    /// `latest/`。所以「按别名下载、再探一次索引盖章」会把旧卡表盖成新 build，之后直到下一个 build
    /// 都不再更新。知道线上 build 时改取**该 build 的目录**（`/v1/<build>/<locale>/cards.json`，
    /// `max-age=600, s-maxage=60`，无 stale 应答），返回 `Some(build)`。
    ///
    /// 镜像没有逐 build 目录（403 / 404）或 build 未知时回落到 `latest/` 别名，返回 `None`，由调用方
    /// 按下载前后两次探测保守盖章。其它失败（超时 / 断网 / 5xx）直接报错，不再多等一轮别名。
    pub(super) fn download(
        &self,
        http: &dyn HttpClient,
        build: Option<i64>,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<CardsDownload, CardsDownloadError> {
        let latest_url = self.sources.hsjson_cards_url(&self.locale);
        let (response, url, stamp) = match build {
            Some(build) => {
                let url = self.sources.hsjson_build_cards_url(build, &self.locale);
                match self.fetch_cards_response(http, &url, Some(build), progress) {
                    Ok(response) => (response, url, Some(build)),
                    Err(HttpError::Status(status @ (403 | 404))) => {
                        tracing::info!(
                            "[cards] 数据源没有 build {build} 的目录（HTTP {status}），改取 latest 别名"
                        );
                        let response =
                            self.fetch_cards_response(http, &latest_url, Some(build), progress)?;
                        (response, latest_url, None)
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            None => {
                let response = self.fetch_cards_response(http, &latest_url, None, progress)?;
                (response, latest_url, None)
            }
        };
        if response.status == 304 {
            let mut validator = self
                .validator
                .as_ref()
                .filter(|v| v.matches(&url, &self.locale, build))
                .cloned()
                .ok_or(CardsDownloadError::NotModifiedWithoutCache)?;
            validator.etag = response.etag.or(validator.etag);
            validator.last_modified = response.last_modified.or(validator.last_modified);
            return Ok(CardsDownload::NotModified(validator));
        }
        if !(200..300).contains(&response.status) {
            return Err(HttpError::Status(response.status).into());
        }
        let json: Value = serde_json::from_slice(&response.body)?;
        let cards = map_hsjson_cards(&json)?;
        let records = (!stamp.is_some_and(mechanics::covers_build))
            .then(|| mechanics::card_records(json))
            .flatten();
        let validator =
            (response.etag.is_some() || response.last_modified.is_some()).then(|| CardsValidator {
                url,
                locale: self.locale.clone(),
                build,
                etag: response.etag,
                last_modified: response.last_modified,
                cache_hash: String::new(),
            });
        Ok(CardsDownload::Updated {
            cards,
            stamp,
            validator,
            records,
        })
    }

    /// 下载到的卡表的补充事实：卡表就是审阅过的 build 时直接用；否则取上一份审阅过的 build 的同语言
    /// 记录（按 build 目录）逐卡比对，记录相同的卡沿用它的事实。
    pub(super) fn download_facts(
        &self,
        http: &dyn HttpClient,
        stamp: Option<i64>,
        records: Option<Vec<CardRecord>>,
    ) -> (FactsSource, Comparison) {
        if let Some(build) = stamp.filter(|b| mechanics::covers_build(*b)) {
            return (FactsSource::Exact(build), Comparison::NotNeeded);
        }
        let (Some(records), Some(from)) = (records, mechanics::inheritance_source()) else {
            return (FactsSource::Unknown, Comparison::NotNeeded);
        };
        let req = HttpRequest::new(
            self.sources.hsjson_build_cards_url(from, &self.locale),
            CARDS_JSON_MAX_BYTES,
            self.fetch_timeout,
        )
        .with_attempts(self.download_max_attempts, self.download_retry_base_delay);
        let reviewed = match http.fetch_bytes_limited(&req) {
            Ok(body) => serde_json::from_slice(&body)
                .ok()
                .and_then(mechanics::card_records),
            Err(HttpError::Status(403 | 404)) => None,
            Err(error) => {
                tracing::warn!(
                    "[cards] 取 build {from} 的卡表做补充事实比对失败，下次整份重下再比：{error}"
                );
                return (FactsSource::Unknown, Comparison::Retry);
            }
        };
        let Some(reviewed) = reviewed else {
            tracing::warn!("[cards] 数据源没有 build {from} 的可用卡表，补充事实未知");
            return (
                FactsSource::Unknown,
                Comparison::Done {
                    from,
                    changed: None,
                },
            );
        };
        let changed = mechanics::changed_cards(&records, reviewed);
        tracing::info!(
            "[cards] 卡表不是审阅过的 build：沿用 build {from} 的补充事实，{} 张新卡或改过的卡事实未知",
            changed.len()
        );
        (
            FactsSource::Inherit {
                from,
                changed: changed.clone(),
            },
            Comparison::Done {
                from,
                changed: Some(changed.into_iter().collect()),
            },
        )
    }

    /// 取一份卡表正文（带重试与读体进度，**无锁**）。
    pub(super) fn fetch_cards_response(
        &self,
        http: &dyn HttpClient,
        url: &str,
        build: Option<i64>,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
        let mut req = HttpRequest::new(url, CARDS_JSON_MAX_BYTES, self.fetch_timeout)
            .with_attempts(self.download_max_attempts, self.download_retry_base_delay);
        if let Some(validator) = self
            .validator
            .as_ref()
            .filter(|v| v.matches(url, &self.locale, build))
        {
            if let Some(etag) = &validator.etag {
                req = req.with_header("If-None-Match", etag);
            } else if let Some(modified) = &validator.last_modified {
                req = req.with_header("If-Modified-Since", modified);
            }
        }
        http.fetch_response_limited_with_progress(&req, progress)
    }

    /// mtime TTL：只在探测不到 build 号时兜底（**无锁**）。
    pub(super) fn cache_is_fresh(&self) -> bool {
        let Ok(meta) = std::fs::metadata(&self.cache) else {
            return false;
        };
        let Some(mtime) = file_mtime_ms(&meta) else {
            return false;
        };
        is_card_cache_fresh(mtime, system_now_ms(), self.cache_ttl_ms)
    }

    /// 落盘卡表 + build 元数据（**无锁**）。
    ///
    /// `exact`：卡表确定就是 `build`（按 build 目录下载 / 随包快照）。只有这时 meta 才记正文摘要，
    /// 读回时据此把 `build` 当补充事实的版本；按 `latest/` 别名下载的只盖比新旧用的 build。
    /// `comparison`：与上一份审阅过的 build 的比对，连同正文摘要记进 meta。
    pub(super) fn persist(
        &self,
        raw: &[CardDataWire],
        build: Option<i64>,
        exact: bool,
        comparison: Comparison,
        validator: &mut Option<CardsValidator>,
    ) -> Result<(), crate::fs::FsError> {
        // 先写正文，失败时旧 meta 不动；只有对应正文已经落盘才提交 validator。正文可再生：
        // 读回校验不过即删掉重下，meta 按正文摘要核对，不付 fsync。
        let bytes = crate::fs::to_json_bytes(&raw, None)?;
        let hash = hm_core::util::sha256_hex(&bytes);
        if let Some(v) = validator {
            v.cache_hash.clone_from(&hash);
        }
        crate::fs::write_file_atomic(&self.cache, &bytes, crate::fs::AtomicWriteOptions::fast())?;
        let facts_inherit = match comparison {
            Comparison::Done { from, changed } => Some(FactsInherit {
                from,
                body_sha256: hash.clone(),
                changed,
            }),
            Comparison::NotNeeded | Comparison::Retry => None,
        };
        self.persist_meta(
            build,
            validator.clone(),
            exact.then_some(hash),
            facts_inherit,
        )
    }

    pub(super) fn persist_meta(
        &self,
        build: Option<i64>,
        validator: Option<CardsValidator>,
        body_sha256: Option<String>,
        facts_inherit: Option<FactsInherit>,
    ) -> Result<(), crate::fs::FsError> {
        let meta = CardsCacheMeta {
            v: CARDS_META_VERSION,
            build,
            fetched_at: Some(system_now_ms()),
            validator,
            body_sha256,
            facts_inherit,
        };
        super::super::write_json_atomic(&self.meta, &meta)
    }
}

/// meta 与正文分别原子写：正文提交后 meta 写入失败时，旧 meta 的 validator 与 build 都不能套在新正文上，
/// 所以两者都按正文摘要核对。validator 对不上就作废；`build` 照旧用于比新旧，但只有证明卡表就是这个 build
/// 才当补充事实的版本：meta 记的正文摘要一致，或摘要一致的 validator 来自这个 build 的目录（`build_url`）。
/// 继承比对同样要正文摘要一致，且比的是当前的继承来源；比对缺失或过时（审阅 build 已换）时作废 validator，
/// 让下一次下载整份重下、重新比对。
pub(super) fn read_cached_cards(
    cache: &Path,
    meta: Option<CardsCacheMeta>,
    build_url: impl Fn(i64) -> String,
) -> Option<CachedCards> {
    let wants_hash = meta.as_ref().is_some_and(|m| {
        m.validator.is_some() || m.body_sha256.is_some() || m.facts_inherit.is_some()
    });
    let (cards, hash) = read_cards_cache_body(cache, wants_hash)?;
    let (build, validator, body_sha256, facts_inherit) = meta
        .map_or((None, None, None, None), |m| {
            (m.build, m.validator, m.body_sha256, m.facts_inherit)
        });
    let validator = validator.filter(|v| hash.as_deref() == Some(v.cache_hash.as_str()));
    let exact = (body_sha256.is_some() && body_sha256 == hash)
        || validator
            .as_ref()
            .zip(build)
            .is_some_and(|(v, b)| v.build == Some(b) && v.url == build_url(b));
    let exact_build = build.filter(|_| exact);
    let facts = match exact_build.filter(|b| mechanics::covers_build(*b)) {
        Some(build) => Some(FactsSource::Exact(build)),
        None => facts_inherit
            .filter(|f| {
                hash.as_deref() == Some(f.body_sha256.as_str())
                    && mechanics::inheritance_source() == Some(f.from)
            })
            .map(|f| match f.changed {
                Some(changed) => FactsSource::Inherit {
                    from: f.from,
                    changed: changed.into_iter().collect(),
                },
                None => FactsSource::Unknown,
            }),
    };
    Some(CachedCards {
        cards,
        build,
        exact_build,
        validator: validator.filter(|_| facts.is_some()),
        facts: facts.unwrap_or(FactsSource::Unknown),
    })
}

/// 读一份 `cards-*.json` 缓存正文；缺失返回 `None`，解析 / 校验失败删除坏文件后返回 `None`（自愈）。
/// `with_hash` 时一并算出正文的 SHA-256（与 [`CardsLoadPlan::persist`] 记下的同口径）。
///
/// **读失败（I/O）不删**——杀软 / 共享冲突占用一次就删掉 6.5 MB 缓存、整份重下，
/// 旧实现把读失败与内容损坏混为一谈。读按字节 + 退避重试，有损解码。
pub(super) fn read_cards_cache_body(
    cache: &Path,
    with_hash: bool,
) -> Option<(Vec<CardDataWire>, Option<String>)> {
    if !cache.exists() {
        return None;
    }
    let text = match crate::fs::read_text_file_with_retry(cache) {
        Ok(read) => read.text,
        Err(error) => {
            tracing::warn!(
                "[cards] 卡库缓存读取失败（保留文件，下次再读）：{} {error}",
                cache.display()
            );
            return None;
        }
    };
    let hash = with_hash.then(|| hm_core::util::sha256_hex(text.as_bytes()));
    // 直接反序列化成类型化结构：旧实现先整棵 `serde_json::Value` 校验、再 `from_value`
    // 二次反序列化，读盘瞬时文本 + Value 树 + 类型化三份并存（卡库常驻数十 MB 的量级）
    match serde_json::from_str::<Vec<CardDataWire>>(&text) {
        Ok(cards) if super::super::valid_wire_cards(&cards) => Some((cards, hash)),
        _ => {
            crate::fs::remove_file_logged(cache, "[cards] 删除读不懂的卡库缓存");
            None
        }
    }
}

/// 缓存元数据（build 号）；缺失 / 损坏返回 `None`。
pub(super) fn read_cache_meta_at(meta_path: &Path) -> Option<CardsCacheMeta> {
    let text = std::fs::read_to_string(meta_path).ok()?;
    let parsed: Value = serde_json::from_str(&text).ok()?;
    let o = parsed.as_object()?;
    if o.get("v").and_then(Value::as_i64) != Some(CARDS_META_VERSION) {
        return None;
    }
    let build = o
        .get("build")
        .and_then(Value::as_i64)
        .filter(|b| *b > 0 && *b <= 9_007_199_254_740_991);
    Some(CardsCacheMeta {
        v: CARDS_META_VERSION,
        build,
        fetched_at: o.get("fetchedAt").and_then(Value::as_i64),
        validator: o
            .get("validator")
            .and_then(|v| serde_json::from_value::<CardsValidator>(v.clone()).ok()),
        body_sha256: o
            .get("bodySha256")
            .and_then(Value::as_str)
            .map(str::to_owned),
        facts_inherit: o
            .get("factsInherit")
            .and_then(|v| serde_json::from_value::<FactsInherit>(v.clone()).ok()),
    })
}

/// 随包的拼装统计快照（`card-support-questions.md` Q3）；读不到或形状不对时为空，拼装候选回落到卡面规则。
pub(super) fn load_assemble_pools(dir: &Path) -> AssemblePools {
    let path = dir.join(assemble_pools::SNAPSHOT_FILE);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    "[cards] assemble pools snapshot unreadable: {} {err}",
                    path.display()
                );
            }
            return AssemblePools::default();
        }
    };
    let reader = flate2::read::GzDecoder::new(std::io::BufReader::new(file));
    match serde_json::from_reader::<_, Value>(reader) {
        Ok(raw) => AssemblePools::from_snapshot(&raw),
        Err(err) => {
            tracing::warn!(
                "[cards] assemble pools snapshot unreadable: {} {err}",
                path.display()
            );
            AssemblePools::default()
        }
    }
}

/// 只看随包快照的 build 号：解压开头 4 KB、找头部的 `"locale"` 与 `"build"`，
/// 不解析整份卡表——每次有缓存的启动都要比一次，不能多付一次完整解压。
pub(super) fn peek_bundled_snapshot_build(dir: Option<&Path>, locale: &str) -> Option<i64> {
    use std::io::Read as _;
    let file = dir?.join(cards_snapshot_file_name(locale));
    let handle = std::fs::File::open(file).ok()?;
    let mut head = Vec::new();
    flate2::read::GzDecoder::new(handle)
        .take(4096)
        .read_to_end(&mut head)
        .ok()?;
    let text = String::from_utf8_lossy(&head);
    let field = |name: &str| -> Option<&str> {
        let at = text.find(&format!("\"{name}\":"))? + name.len() + 3;
        Some(text[at..].trim_start())
    };
    let locale_ok = field("locale")?.starts_with(&format!("\"{locale}\""));
    let digits: String = field("build")?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    locale_ok.then(|| digits.parse().ok()).flatten()
}

/// 首装离线兜底：解压随包裁剪快照，卡名立即可用。
pub(super) fn load_bundled_snapshot_at(
    dir: Option<&Path>,
    locale: &str,
) -> Option<snapshot::CardsSnapshot> {
    let dir = dir?;
    let file = dir.join(cards_snapshot_file_name(locale));
    let gz = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("[cards] bundled snapshot unreadable: {err}");
            }
            return None;
        }
    };
    let plain = match gunzip_limited(&gz, CARDS_JSON_MAX_BYTES) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("[cards] bundled snapshot unreadable: {err}");
            return None;
        }
    };
    let text = String::from_utf8_lossy(&plain);
    match snapshot::decode_cards_snapshot(&text) {
        Some(s) if s.locale == locale => Some(s),
        _ => {
            tracing::warn!("[cards] bundled snapshot rejected (locale {locale})");
            None
        }
    }
}

/// 分段加载：与旧的整段 `load` 逐步同义，但**每次持锁只做内存操作**。
///
/// | 段 | 持锁 | 做什么 |
/// | --- | --- | --- |
/// | plan | 是 | 记目标语言、取路径与超时 |
/// | 读本地 | 否 | v7 → 随包快照；坏文件就地删 |
/// | 建索引 | 否 | [`CardIndex::build`] |
/// | commit 本地 | 是 | 换索引 + `mark_loaded` |
/// | 探 build | 否 | 8 KB 目录索引（有本地数据时：决定要不要下载） |
/// | 标 `Downloading` | 是 | 读者此刻能看到正在检查或下载卡库 |
/// | 补探 build | 否 | 强制刷新 / 无本地数据：选取哪个 build 目录 |
/// | 下载 + 重探 build + 建索引 | 否 | 最长 3×15 s |
/// | commit 下载 | 是 | 换索引 + `mark_loaded(Network)` |
/// | 落盘 | 否 | 卡表 + meta，结果回锁内记账 |
///
/// 并发的两次 load 由 CardsService 的加载闸串行；本函数不自带互斥，
/// 以免读者被加载者挡住。
///
/// 返回卡表有没有换（装了新索引）：`false` 时工作库的卡表原样，调用方不必换只读快照、不必重推
/// 引擎（追版本刷新每 30 min 一轮，旧实现每轮都换快照，引擎池缓存全作废）。
pub fn load_cards_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    http: &dyn HttpClient,
    locale: &str,
    force_download: bool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> bool {
    let (mut plan, has_cards) = db.with_db(|d| (d.begin_load(locale), d.has_loaded_cards(locale)));

    // 已按这个语言装好时先探 build，不重读缓存。线上更旧或离线保留内存；相同 build
    // 也条件复核（同号可能重传），304 保留索引，200 仍过完整校验。
    // 追版本刷新期间，上游可能没有为客户端热修 build 单独发布数据，或暂时连不上；
    // 此时保留已有索引与池缓存，避免重复读盘和推送未变的卡表。
    // 冷启动强制刷新也先读同语言的离线卡库，供版本比较和失败时使用。
    let mut skip_local = force_download && has_cards;
    // 本轮探到的线上 build（外层 `Some` = 这一轮探过；内层 `None` = 探测失败）。下载按它的 build 目录取，
    // 不拿上一轮留下的 `latest_build`（会话中途可能已换了补丁）。
    let mut probed: Option<Option<i64>> = None;
    if !force_download {
        let loaded_build = db.with_db(|d| {
            (d.status == CardsDbStatus::Ready && d.has_loaded_cards(locale))
                .then_some(d.build)
                .flatten()
        });
        if let Some(build) = loaded_build {
            let latest = plan.fetch_latest_build(http);
            match latest {
                Some(latest) if latest >= build => {
                    db.with_db(|d| d.latest_build = Some(latest));
                    probed = Some(Some(latest));
                    skip_local = true;
                }
                Some(latest) => {
                    db.with_db(|d| {
                        d.latest_build = Some(latest);
                        d.error = None;
                    });
                    return false;
                }
                None => {
                    db.with_db(|d| d.latest_build = None);
                    return false;
                }
            }
        }
    }

    let local = if skip_local { None } else { plan.read_local() };
    if let Some(local) = local {
        plan.validator = local.validator.clone();
        let bundled_cards = (local.source == CardsDbSource::Bundled
            && (!force_download || local.supersedes_cache))
            .then(|| local.cards.clone());
        let index = CardIndex::build(local.cards, &local.facts, local.exact_build);
        db.with_db(|d| {
            d.install_index(index, locale);
            d.mark_loaded(local.source, local.build);
            d.card_validator = local.validator;
        });
        // 随包顶替了更旧的缓存——立刻落成用户缓存，离线也不再回到旧缓存
        if local.supersedes_cache {
            if let Some(cards) = bundled_cards.as_ref() {
                let result =
                    plan.persist(cards, local.build, true, Comparison::NotNeeded, &mut None);
                db.with_db(|d| d.note_persist(result));
            }
        }
        if !force_download {
            // 用单调递增的 HearthstoneJSON build 判断是否过期，探测不到才查缓存的 mtime。
            // 相同 build 继续条件复核。随包快照没有可信 mtime，探测失败时仍尝试下载。
            let latest = plan.fetch_latest_build(http);
            probed = Some(latest);
            db.with_db(|d| d.latest_build = latest);
            let current = match latest {
                None => local.source != CardsDbSource::Bundled && plan.cache_is_fresh(),
                Some(latest) => local.build.is_some_and(|b| b > latest),
            };
            if current {
                // 随包快照新于线上时落成用户缓存，之后启动不必再解压一遍。
                if let Some(cards) = bundled_cards {
                    let result =
                        plan.persist(&cards, local.build, true, Comparison::NotNeeded, &mut None);
                    db.with_db(|d| d.note_persist(result));
                }
                return true;
            }
        }
    }

    // 先标 `Downloading`、报 0 字节，再补探 build。
    // 补探只是在选取哪个 build 目录，属于下载这一段。先探再标的话，强制刷新 / 无本地数据时，
    // 界面在这次出网（最长 8 s 超时）期间停在旧状态：点「重试」后「卡牌数据错误」原样挂着，
    // 无本地数据时停在 idle；帧也要等补探结束才广播。这与「一开始下载就看得到」不一致。
    db.with_db(|d| {
        d.status = CardsDbStatus::Downloading;
        d.mark_changed();
    });
    progress(0, None);

    // 要下载哪个 build：本轮还没探过（强制刷新 / 无本地数据）就先探一次
    let target = match probed {
        Some(latest) => latest,
        None => {
            let (latest, unreachable) = plan.probe_latest_build(http);
            db.with_db(|d| d.latest_build = latest);
            // 同一数据源的目录索引都没连上（断网 / 代理指向死端口 / 被阻断）时，卡表正文
            // 大概率同样连不上——只试一次，不再按 3 次 + 退避等满；「刷新卡牌数据」尽快落到失败与短因上
            // 探测有应答（含 4xx / 5xx）时照旧重试。
            if unreachable {
                plan.download_max_attempts = 1;
            }
            latest
        }
    };

    if db.with_db(|d| d.keep_newer_cards(locale, target, target, !force_download)) {
        return !skip_local;
    }

    let downloaded = plan
        .download(http, target, &mut progress)
        .and_then(|download| {
            let CardsDownload::Updated { cards: raw, .. } = &download else {
                return Ok(download);
            };
            // 条数劣化闸门——HSJSON 某次发布不完整（合法 JSON、卡数骤减）时整份替换会让
            // 大量卡名退化成 cardId 直到下个 build；不足当前同语言卡库的 90% 即拒收、保留旧库
            let current = db.with_db(|d| {
                if d.loaded_locale.as_deref() == Some(locale) {
                    d.index.cards.len()
                } else {
                    0
                }
            });
            match snapshot_regression("card table", raw.len(), current, CARDS_DOWNLOAD_MIN_RATIO) {
                Some(reason) => Err(CardsDownloadError::Regression(reason)),
                None => Ok(download),
            }
        });
    match downloaded {
        Ok(CardsDownload::NotModified(validator)) => {
            // 正文没变：上一份 meta 记的正文摘要与继承比对仍属于它（同一 build 才有 304，validator 按 build 匹配）
            let (body_sha256, facts_inherit) = read_cache_meta_at(&plan.meta)
                .filter(|m| m.build == validator.build)
                .map_or((None, None), |m| (m.body_sha256, m.facts_inherit));
            let result = plan.persist_meta(
                validator.build,
                Some(validator.clone()),
                body_sha256,
                facts_inherit,
            );
            db.with_db(|d| {
                if result.is_ok() {
                    d.card_validator = Some(validator);
                }
                d.note_persist(result);
                d.status = CardsDbStatus::Ready;
                d.error = None;
                d.mark_changed();
            });
            // 冷启动已经装过本地索引；运行中的 304 保持同一 Arc 与发布修订号。
            !skip_local
        }
        Ok(CardsDownload::Updated {
            cards: raw,
            stamp,
            mut validator,
            records,
        }) => {
            // 按 build 目录下载的：卡表就是这个 build，直接盖章。
            // 回落到 `latest/` 别名的（build 未知 / 镜像没有逐 build 目录）：下载后**重探**，
            // 避免会话中途上游更新时沿用旧探测值；与下载前探到的
            // 不一致时取**较小**的——下载期间上游换了 build 时别名给的可能仍是旧卡表，盖大号会把它标成新
            // build、直到下一个 build 都不再更新；盖小号最多让下一轮多下一次。
            // 前后两次探测都失败时不再继承上一轮遗留的 `d.latest_build`，避免把无版本别名错盖旧章或覆盖已带版本号的卡库。
            let after = if stamp.is_none() {
                plan.fetch_latest_build(http)
            } else {
                None
            };
            let build = match (stamp, target, after) {
                (Some(build), _, _) => Some(build),
                (None, Some(before), Some(after)) => Some(before.min(after)),
                (None, before, after) => after.or(before),
            };
            let latest = after.or(target).or(build);
            if db.with_db(|d| d.keep_newer_cards(locale, build, latest, !force_download)) {
                return !skip_local;
            }
            // 审阅过的 build 只认按 build 目录取到的卡表：别名卡表盖的 build 只是保守估计，与其它卡表
            // 一样逐卡比对上一份审阅过的 build
            let (facts, comparison) = plan.download_facts(http, stamp, records);
            if matches!(comparison, Comparison::Retry) {
                validator = None;
            }
            let index = CardIndex::build(raw.clone(), &facts, stamp);
            // 先入内存再 best-effort 落盘。
            db.with_db(|d| {
                d.install_index(index, locale);
                d.latest_build = latest;
                d.mark_loaded(CardsDbSource::Network, build);
            });
            if let Some(v) = &mut validator {
                v.build = build;
            }
            let result = plan.persist(&raw, build, stamp.is_some(), comparison, &mut validator);
            db.with_db(|d| {
                if result.is_ok() {
                    d.card_validator = validator;
                }
                d.note_persist(result);
                d.mark_changed();
            });
            true
        }
        Err(e) => {
            let kept = db.with_db(|d| {
                d.error = Some(e.host_error());
                // 同语言旧数据仍在内存（含内置快照）：刷新失败不降级
                let kept = d.has_loaded_cards(locale);
                if kept {
                    d.status = CardsDbStatus::Ready;
                    d.mark_changed();
                }
                kept
            });
            // 下载失败或新数据校验未通过时，旧卡表原样留着。读盘的那一段（skip_local 为假时）
            // 已经在上面装过本地索引，那种情况返回 true
            if kept {
                return !skip_local;
            }
            let fallback = read_cached_cards(&plan.cache, read_cache_meta_at(&plan.meta), |b| {
                plan.sources.hsjson_build_cards_url(b, &plan.locale)
            })
            .map(|cached| {
                (
                    CardIndex::build(cached.cards, &cached.facts, cached.exact_build),
                    cached.build,
                )
            });
            db.with_db(|d| {
                match fallback {
                    Some((index, build)) => {
                        d.install_index(index, locale);
                        d.source = Some(CardsDbSource::Cache);
                        d.build = build;
                        d.status = CardsDbStatus::Ready;
                    }
                    None => d.status = CardsDbStatus::Error,
                }
                d.mark_changed();
            });
            true
        }
    }
}

/// [`CardsDb::load_cache_only`] 的分段版：读文件与建索引都在锁外。
pub fn load_cards_cache_only_phased<A: CardsDbAccess + ?Sized>(db: &A, locale: &str) -> bool {
    let plan = db.with_db(|d| d.begin_load(locale));
    let loaded = read_cached_cards(&plan.cache, read_cache_meta_at(&plan.meta), |b| {
        plan.sources.hsjson_build_cards_url(b, &plan.locale)
    })
    .map(|cached| {
        (
            CardIndex::build(cached.cards, &cached.facts, cached.exact_build),
            cached.build,
        )
    });
    let Some((index, build)) = loaded else {
        return false;
    };
    db.with_db(|d| {
        d.install_index(index, locale);
        d.build = build;
        d.status = CardsDbStatus::Ready;
        d.error = None;
        d.mark_changed();
    });
    true
}

/// 标准/竞技场共写一份缓存；调用方必须与卡库加载一起串行调度，锁外写盘后才提交持久化 build 章。
pub(super) fn persist_card_sets<A: CardsDbAccess + ?Sized>(db: &A, job: Option<CardSetsWrite>) {
    let Some(job) = job else { return };
    match super::super::write_json_atomic(&job.path, &job.cache) {
        Ok(()) => db.with_db(|d| {
            d.standard_sets_build = job.cache.standard_build;
            d.arena_sets_build = job.cache.arena_build;
        }),
        Err(err) => tracing::warn!("[cards] card sets cache persist failed: {err}"),
    }
}

/// 分段派生竞技场系列：锁内更新集合，锁外保存缓存。与标准系列刷新、卡库加载共用调用方的串行闸。
pub fn apply_arena_discover_pool_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    card_ids: &[String],
) -> bool {
    let (changed, job) = db.with_db(|d| d.commit_arena_discover_pool(card_ids));
    persist_card_sets(db, job);
    changed
}

/// 分段刷新标准系列：判跳过（锁内）→ 抓官网分页（无锁）→ 派生（锁内）→ 落盘（无锁）→ 盖章（锁内）。
///
/// 语义与 [`CardsDb::refresh_standard_sets`] 相同（后者就是走这里）。
/// 调用方须与竞技场系列刷新、卡库加载串行调度，防止两份缓存写入覆盖。
pub fn refresh_standard_sets_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    http: &dyn HttpClient,
    force: bool,
) -> bool {
    let Some((timeout, retry_delay, api_base)) = db.with_db(|d| {
        d.standard_sets_plan(force)
            .map(|(timeout, delay)| (timeout, delay, d.sources.official_cards_api.clone()))
    }) else {
        return false;
    };
    let fetched = fetch_official_standard_dbf_ids_with(http, &api_base, timeout, retry_delay);
    let (changed, job) = db.with_db(|d| d.commit_standard_sets(fetched));
    persist_card_sets(db, job);
    changed
}

#[derive(Debug, thiserror::Error)]
pub(super) enum StandardSetsFetchError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("unexpected official cards payload at page {page}")]
    Payload { page: i64 },
}

pub(super) fn fetch_official_standard_dbf_ids_with(
    http: &dyn HttpClient,
    api_base: &str,
    timeout: Duration,
    retry_delay: Duration,
) -> Result<Vec<i64>, StandardSetsFetchError> {
    let mut ids = Vec::new();
    let mut page_count = 1i64;
    let mut page = 1i64;
    while page <= page_count {
        let req = HttpRequest::new(
            sets::official_standard_page_url(api_base, page as u32),
            sets::OFFICIAL_STANDARD_MAX_BYTES,
            timeout,
        )
        .with_attempts(2, retry_delay);
        let json = http.fetch_json_limited(&req)?;
        let parsed = sets::parse_official_cards_page(&json)
            .ok_or(StandardSetsFetchError::Payload { page })?;
        ids.extend(parsed.dbf_ids);
        page_count = parsed.page_count;
        page += 1;
    }
    Ok(ids)
}

impl CardsValidator {
    pub(super) fn matches(&self, url: &str, locale: &str, build: Option<i64>) -> bool {
        self.url == url
            && self.locale == locale
            && self.build == build
            && (self.etag.is_some() || self.last_modified.is_some())
    }
}

/// token 命名约定：`<母卡id>t` 后只允许 0–4 个小写字母 / 数字。
pub(super) fn token_suffix_ok(suffix: &str) -> bool {
    suffix.len() <= 4
        && suffix
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

pub(super) fn file_mtime_ms(meta: &std::fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as i64)
}
