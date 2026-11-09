use super::*;
use serde_json::json;
use std::collections::VecDeque;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().expect("测试锁")
}

fn reply(status: u16, body: Value) -> Result<(u16, String), IpcErrorCode> {
    Ok((status, body.to_string()))
}

fn device_body() -> Value {
    json!({
        "device_code": "dev-123",
        "user_code": "ABCD-EFGH",
        "verification_uri": "https://www.twitch.tv/activate?device-code=ABCD-EFGH",
        "expires_in": 1800,
        "interval": 5
    })
}

fn record_json(refresh_token: &str, expires_at: i64, oauth: &str) -> String {
    RefreshRecord {
        refresh_token: refresh_token.to_owned(),
        expires_at,
        access_fp: access_fp(oauth),
    }
    .to_json()
}

/// 脚本桩：按顺序吐预设回包（吐完回 `network`），记下每次发出的请求；`cancel_at = (n, flow)` 时在第 n 次
/// POST 返回之前取消流程（模拟「令牌已到手、用户先点了取消」）；`reset_on_validate` 时在取登录名返回之前取消流程
/// （模拟「`fetch_login` 那至多 15 s 里用户取消 / 重新开始」）。
#[derive(Debug, Default)]
struct ScriptHttp {
    posts: Mutex<VecDeque<Result<(u16, String), IpcErrorCode>>>,
    validate: Mutex<Option<(u16, String)>>,
    sent: Mutex<Vec<String>>,
    cancel_at: Option<(usize, Arc<AuthFlow>)>,
    reset_on_validate: Option<Arc<AuthFlow>>,
}

impl ScriptHttp {
    fn new(replies: Vec<Result<(u16, String), IpcErrorCode>>) -> Self {
        Self {
            posts: Mutex::new(replies.into()),
            ..Self::default()
        }
    }

    fn sent(&self) -> Vec<String> {
        lock(&self.sent).clone()
    }
}

impl TokenHttp for ScriptHttp {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), IpcErrorCode> {
        let n = {
            let mut sent = lock(&self.sent);
            sent.push(format!("{url} {}", form_urlencode(form)));
            sent.len()
        };
        if let Some((at, flow)) = &self.cancel_at {
            if *at == n {
                flow.reset();
            }
        }
        lock(&self.posts).pop_front().unwrap_or(Err(ERR_NETWORK))
    }

    fn get_oauth(&self, url: &str, _access_token: &str) -> Result<(u16, String), IpcErrorCode> {
        assert_eq!(url, VALIDATE_URL);
        if let Some(flow) = &self.reset_on_validate {
            flow.reset();
        }
        lock(&self.validate).clone().ok_or(ERR_NETWORK)
    }
}

/// 续期请求在途时先跑 `during`（模拟此刻点了断开 / 手工换了令牌），再吐 `reply`。`during` 里取落盘闸：续期若持着闸发
/// 请求，这里会死锁。
struct DuringHttp<'a> {
    store: &'a MemStore,
    during: fn(&MemStore),
    reply: Mutex<Option<Result<(u16, String), IpcErrorCode>>>,
}

impl std::fmt::Debug for DuringHttp<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DuringHttp")
    }
}

impl<'a> DuringHttp<'a> {
    fn new(
        store: &'a MemStore,
        during: fn(&MemStore),
        reply: Result<(u16, String), IpcErrorCode>,
    ) -> Self {
        Self {
            store,
            during,
            reply: Mutex::new(Some(reply)),
        }
    }
}

impl TokenHttp for DuringHttp<'_> {
    fn post_form(&self, url: &str, _form: &[(&str, &str)]) -> Result<(u16, String), IpcErrorCode> {
        assert_eq!(url, TOKEN_URL);
        (self.during)(self.store);
        lock(&self.reply).take().unwrap_or(Err(ERR_NETWORK))
    }

    fn get_oauth(&self, _url: &str, _access_token: &str) -> Result<(u16, String), IpcErrorCode> {
        Err(ERR_NETWORK)
    }
}

/// 内存 store：`pause` 推进时钟（不真睡）；设置写成功即落到身份上（同生产：之后读到新值）。
#[derive(Debug, Default)]
struct MemStore {
    now: Mutex<i64>,
    identity: Mutex<TwitchIdentity>,
    record: Mutex<Option<String>>,
    writes: Mutex<Vec<Map<String, Value>>>,
    fail_settings: Mutex<bool>,
    fail_record_writes: Mutex<bool>,
}

impl MemStore {
    fn with(oauth: &str, record: Option<String>, now: i64) -> Self {
        let store = Self::default();
        lock(&store.identity).oauth = oauth.to_owned();
        *lock(&store.record) = record;
        *lock(&store.now) = now;
        store
    }

    fn record(&self) -> Option<RefreshRecord> {
        lock(&self.record).as_deref().and_then(RefreshRecord::parse)
    }

    fn writes(&self) -> Vec<Map<String, Value>> {
        lock(&self.writes).clone()
    }
}

impl AuthStore for MemStore {
    fn now_ms(&self) -> i64 {
        *lock(&self.now)
    }

    fn pause(&self, step: Duration) {
        *lock(&self.now) += i64::try_from(step.as_millis()).expect("步长");
    }

    fn identity(&self) -> TwitchIdentity {
        lock(&self.identity).clone()
    }

    fn write_settings(&self, patch: &Map<String, Value>) -> Result<(), IpcErrorCode> {
        if *lock(&self.fail_settings) {
            return Err(ERR_WRITE);
        }
        lock(&self.writes).push(patch.clone());
        let mut id = lock(&self.identity);
        for (key, value) in patch {
            let value = value.as_str().unwrap_or_default().to_owned();
            match key.as_str() {
                "twitchOauth" => id.oauth = value,
                "twitchChannel" => id.channel = value,
                "twitchNick" => id.nick = value,
                _ => {}
            }
        }
        Ok(())
    }

    fn read_record(&self) -> Result<Option<String>, IpcErrorCode> {
        Ok(lock(&self.record).clone())
    }

    fn write_record(&self, raw: &str) -> Result<(), IpcErrorCode> {
        if *lock(&self.fail_record_writes) {
            return Err(ERR_SECRET);
        }
        *lock(&self.record) = Some(raw.to_owned());
        Ok(())
    }

    fn delete_record(&self) -> Result<(), IpcErrorCode> {
        *lock(&self.record) = None;
        Ok(())
    }
}

/* ── 纯函数 ── */

#[test]
fn form_urlencode_escapes_everything_but_unreserved() {
    assert_eq!(
        form_urlencode(&[("client_id", "abc123"), ("scopes", SCOPES)]),
        "client_id=abc123&scopes=chat%3Aread+chat%3Aedit"
    );
    assert_eq!(
        form_urlencode(&[("k", "a&b=c/d?é")]),
        "k=a%26b%3Dc%2Fd%3F%C3%A9"
    );
    assert_eq!(form_urlencode(&[("x", "A-z_0.9*~")]), "x=A-z_0.9*%7E");
    assert_eq!(form_urlencode(&[]), "");
}

#[test]
fn device_start_needs_every_field_and_a_trusted_page() {
    let ok = parse_device_start(200, &device_body().to_string()).expect("合法回包");
    assert_eq!(
        ok,
        DeviceStart {
            device_code: "dev-123".to_owned(),
            user_code: "ABCD-EFGH".to_owned(),
            verification_uri: "https://www.twitch.tv/activate?device-code=ABCD-EFGH".to_owned(),
            expires_in_s: 1800,
            interval_s: 5,
        }
    );
    let mut body = device_body();
    body.as_object_mut().expect("对象").remove("interval");
    let parsed = parse_device_start(200, &body.to_string()).expect("缺 interval 用缺省");
    assert_eq!(parsed.interval_s, 5);
    body["interval"] = json!(600);
    let parsed = parse_device_start(200, &body.to_string()).expect("interval 封顶");
    assert_eq!(parsed.interval_s, 60);

    assert_eq!(
        parse_device_start(400, &device_body().to_string()),
        Err(ERR_HTTP)
    );
    assert_eq!(parse_device_start(200, "not json"), Err(ERR_BAD_REPLY));
    assert_eq!(parse_device_start(200, "[]"), Err(ERR_BAD_REPLY));
    for key in ["device_code", "user_code", "verification_uri", "expires_in"] {
        let mut body = device_body();
        body.as_object_mut().expect("对象").remove(key);
        assert_eq!(
            parse_device_start(200, &body.to_string()),
            Err(ERR_BAD_REPLY),
            "缺 {key}"
        );
    }
    for (key, bad) in [
        ("user_code", json!("   ")),
        ("expires_in", json!(0)),
        ("expires_in", json!("1800")),
        (
            "verification_uri",
            json!("https://twitch.tv.evil.com/activate"),
        ),
        ("verification_uri", json!("http://www.twitch.tv/activate")),
    ] {
        let mut body = device_body();
        body[key] = bad.clone();
        assert_eq!(
            parse_device_start(200, &body.to_string()),
            Err(ERR_BAD_REPLY),
            "{key} = {bad}"
        );
    }
}

#[test]
fn token_replies_are_classified() {
    assert_eq!(
        classify_token_reply(
            200,
            r#"{"access_token":"abc123","refresh_token":"r1","expires_in":14000}"#
        ),
        PollOutcome::Granted(TokenGrant {
            access_token: "abc123".to_owned(),
            refresh_token: Some("r1".to_owned()),
            expires_in_s: 14000,
        })
    );
    assert_eq!(
        classify_token_reply(200, r#"{"access_token":"abc"}"#),
        PollOutcome::Granted(TokenGrant {
            access_token: "abc".to_owned(),
            refresh_token: None,
            expires_in_s: 3600,
        }),
        "缺 expires_in 按 1 小时算"
    );
    assert_eq!(
        classify_token_reply(200, r#"{"access_token":"a b"}"#),
        PollOutcome::Failed(ERR_BAD_REPLY),
        "令牌只认字母数字"
    );
    assert_eq!(
        classify_token_reply(200, "{}"),
        PollOutcome::Failed(ERR_BAD_REPLY)
    );
    for (status, body, want) in [
        (
            400,
            r#"{"status":400,"message":"authorization_pending"}"#,
            PollOutcome::Pending,
        ),
        (400, r#"{"message":"slow_down"}"#, PollOutcome::SlowDown),
        (429, "Too Many Requests", PollOutcome::SlowDown),
        (400, r#"{"message":"expired_token"}"#, PollOutcome::Expired),
        (
            400,
            r#"{"message":"invalid device code"}"#,
            PollOutcome::Expired,
        ),
        (400, r#"{"message":"access_denied"}"#, PollOutcome::Denied),
        (503, "upstream", PollOutcome::Transient),
        (
            400,
            r#"{"message":"invalid client"}"#,
            PollOutcome::Failed(ERR_HTTP),
        ),
    ] {
        assert_eq!(classify_token_reply(status, body), want, "{status} {body}");
    }
}

#[test]
fn refresh_replies_are_classified() {
    assert!(matches!(
        classify_refresh_reply(
            200,
            r#"{"access_token":"new1","refresh_token":"r2","expires_in":14000}"#
        ),
        RefreshOutcome::Granted(TokenGrant { ref access_token, .. }) if access_token == "new1"
    ));
    assert_eq!(classify_refresh_reply(200, "{}"), RefreshOutcome::Retry);
    assert_eq!(
        classify_refresh_reply(400, r#"{"status":400,"message":"Invalid refresh token"}"#),
        RefreshOutcome::Revoked
    );
    assert_eq!(classify_refresh_reply(500, "oops"), RefreshOutcome::Retry);
    assert_eq!(
        classify_refresh_reply(401, r#"{"message":"invalid client"}"#),
        RefreshOutcome::Retry
    );
}

#[test]
fn slow_down_adds_five_seconds_up_to_a_minute() {
    assert_eq!(slowed_interval(5), 10);
    assert_eq!(slowed_interval(58), 60);
    assert_eq!(slowed_interval(60), 60);
}

#[test]
fn needs_refresh_fires_fifteen_minutes_early() {
    let expires = 10_000_000;
    assert!(!needs_refresh(expires - REFRESH_LEAD_MS - 1, expires));
    assert!(needs_refresh(expires - REFRESH_LEAD_MS, expires));
    assert!(needs_refresh(expires, expires));
    assert!(needs_refresh(0, i64::MIN), "下溢饱和");
}

#[test]
fn verification_uri_whitelist() {
    for good in [
        "https://www.twitch.tv/activate",
        "https://twitch.tv/activate?device-code=X",
        "HTTPS://ID.TWITCH.TV/oauth2",
        "https://www.twitch.tv",
        "https://www.twitch.tv#frag",
    ] {
        assert!(verification_uri_is_trusted(good), "{good}");
    }
    for bad in [
        "http://www.twitch.tv/activate",
        "https://twitch.tv.evil.com/activate",
        "https://evil.twitch.tv/activate",
        "https://evil.com@twitch.tv/",
        "https://www.twitch.tv@evil.com/",
        "https://www.twitch.tv:8443/activate",
        "https://www.twitch.tv /activate",
        "https://",
        "",
        "javascript:alert(1)",
    ] {
        assert!(!verification_uri_is_trusted(bad), "{bad}");
    }
}

#[test]
fn access_fingerprint_is_fnv1a_of_the_bare_token() {
    assert_eq!(access_fp(""), "cbf29ce484222325");
    assert_eq!(access_fp("oauth:"), "cbf29ce484222325");
    assert_eq!(access_fp("oauth:abc"), access_fp("abc"));
    assert_eq!(access_fp("  OAuth:abc "), access_fp("abc"));
    assert_ne!(access_fp("abc"), access_fp("abd"));
}

#[test]
fn refresh_plan_cases() {
    let now = 1_000_000;
    let far = now + REFRESH_LEAD_MS + 1;
    let near = now + REFRESH_LEAD_MS;
    assert_eq!(refresh_plan(None, "oauth:tok1", now), RefreshPlan::Idle);
    assert_eq!(
        refresh_plan(Some("garbage"), "oauth:tok1", now),
        RefreshPlan::Drop
    );
    assert_eq!(
        refresh_plan(
            Some(record_json("", near, "oauth:tok1").as_str()),
            "oauth:tok1",
            now
        ),
        RefreshPlan::Drop,
        "空 refresh token"
    );
    assert_eq!(
        refresh_plan(
            Some(record_json("r1", near, "oauth:tok1").as_str()),
            "oauth:manual",
            now
        ),
        RefreshPlan::Drop,
        "用户手工换过令牌"
    );
    assert_eq!(
        refresh_plan(
            Some(record_json("r1", near, "oauth:tok1").as_str()),
            "",
            now
        ),
        RefreshPlan::Drop,
        "令牌已清空"
    );
    assert_eq!(
        refresh_plan(
            Some(record_json("r1", far, "oauth:tok1").as_str()),
            "oauth:tok1",
            now
        ),
        RefreshPlan::Idle,
        "还没到续期窗口"
    );
    let RefreshPlan::Refresh(record) = refresh_plan(
        Some(record_json("r1", near, "oauth:tok1").as_str()),
        "tok1",
        now,
    ) else {
        panic!("该续期");
    };
    assert_eq!(
        (record.refresh_token.as_str(), record.expires_at),
        ("r1", near)
    );
}

#[test]
fn grant_patch_cases() {
    let only_token = grant_patch("tok", "", "", None);
    assert_eq!(
        Value::Object(only_token),
        json!({ "twitchOauth": "oauth:tok" })
    );
    assert_eq!(
        Value::Object(grant_patch("tok", "", "", Some("streamer"))),
        json!({ "twitchOauth": "oauth:tok", "twitchChannel": "streamer" }),
        "频道为空用登录名填"
    );
    assert_eq!(
        Value::Object(grant_patch("tok", "Streamer", "", Some("streamer"))),
        json!({ "twitchOauth": "oauth:tok" }),
        "频道即登录身份（不分大小写）"
    );
    assert_eq!(
        Value::Object(grant_patch("tok", "streamer", "botname", Some("streamer"))),
        json!({ "twitchOauth": "oauth:tok", "twitchNick": "streamer" }),
        "昵称与实际登录身份不一致时改写"
    );
    assert_eq!(
        Value::Object(grant_patch("tok", "otherchannel", "", Some("me"))),
        json!({ "twitchOauth": "oauth:tok", "twitchNick": "me" }),
        "替别人的频道发言：频道不动，昵称写实际身份"
    );
}

#[test]
fn reply_carries_the_code_only_while_waiting() {
    let waiting = FlowView {
        phase: TwitchAuthPhase::Waiting,
        user_code: Some("ABCD".to_owned()),
        verification_uri: Some("https://www.twitch.tv/activate".to_owned()),
        expires_in_s: Some(120),
        error: None,
    };
    let wire = serde_json::to_value(reply_of(&waiting, true, None, false, true)).expect("序列化");
    assert_eq!(
        wire,
        json!({
            "ok": true,
            "phase": "waiting",
            "userCode": "ABCD",
            "verificationUri": "https://www.twitch.tv/activate",
            "expiresIn": 120,
            "autoRefresh": false,
            "clientIdConfigured": true
        })
    );
    let done = FlowView {
        phase: TwitchAuthPhase::Success,
        ..waiting
    };
    let wire = serde_json::to_value(reply_of(&done, true, None, true, true)).expect("序列化");
    assert_eq!(
        wire,
        json!({ "ok": true, "phase": "success", "autoRefresh": true, "clientIdConfigured": true })
    );
    let failed = FlowView {
        phase: TwitchAuthPhase::Error,
        error: Some(ERR_NETWORK),
        ..FlowView::default()
    };
    assert_eq!(
        reply_of(&failed, true, None, false, true).error.as_deref(),
        Some(ERR_NETWORK.as_str())
    );
    assert_eq!(
        reply_of(&failed, false, Some(ERR_OPEN), false, true)
            .error
            .as_deref(),
        Some(ERR_OPEN.as_str()),
        "本次动作的原因码优先"
    );
    assert_eq!(
        serde_json::to_value(refusal_reply(ERR_NO_CLIENT_ID, false, false)).expect("序列化"),
        json!({
            "ok": false, "phase": "error", "error": "noClientId", "autoRefresh": false,
            "clientIdConfigured": false
        })
    );
}

/// 没配应用 ID 时 `status` 回包标明未配置（`clientIdConfigured: false`），设置页据此不露「连接 Twitch」；
/// 配了标 `true`。生产的 `status` 取本构建的 [`client_id_configured`]。
#[test]
fn status_reply_flags_whether_the_client_id_is_configured() {
    let flow = AuthFlow::new();
    let store = MemStore::default();
    let missing = flow_reply(&flow, &store, true, None, false);
    assert_eq!(
        serde_json::to_value(&missing).expect("序列化"),
        json!({ "ok": true, "phase": "idle", "autoRefresh": false, "clientIdConfigured": false })
    );
    assert!(flow_reply(&flow, &store, true, None, true).client_id_configured);
    // 授权故障之类的原因码照旧带，与有没有应用 ID 无关
    assert!(flow.flag(ERR_REVOKED));
    let r = flow_reply(&flow, &store, true, None, false);
    assert_eq!(
        (r.phase, r.error.as_deref(), r.client_id_configured),
        (TwitchAuthPhase::Error, Some(ERR_REVOKED.as_str()), false)
    );
    // 生产接线：status 回包的这一位 = 本构建有没有应用 ID（未设 HM_TWITCH_CLIENT_ID 的构建为 false）
    assert_eq!(
        status_reply(&store, true, None).client_id_configured,
        !TWITCH_CLIENT_ID.trim().is_empty()
    );
    assert_eq!(client_id_configured(), client_id().is_some());
}

/* ── 脚本桩走完整流程 ── */

#[test]
fn device_flow_pending_slow_down_then_granted_persists_token_and_record() {
    let flow = AuthFlow::new();
    let http = ScriptHttp::new(vec![
        reply(200, device_body()),
        reply(400, json!({ "message": "authorization_pending" })),
        reply(400, json!({ "message": "slow_down" })),
        reply(
            200,
            json!({ "access_token": "tok1", "refresh_token": "r1", "expires_in": 14400 }),
        ),
    ]);
    *lock(&http.validate) = Some((200, json!({ "login": "Streamer" }).to_string()));
    let store = MemStore::default();
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    assert_eq!(job.deadline_ms, 1_800_000);
    let view = flow.view(store.now_ms());
    assert_eq!(view.phase, TwitchAuthPhase::Waiting);
    assert_eq!(view.user_code.as_deref(), Some("ABCD-EFGH"));
    assert_eq!(view.expires_in_s, Some(1800));

    let phase = poll_until_done(&flow, &job, "cid", &http, &store);
    assert_eq!(phase, TwitchAuthPhase::Success);
    assert_eq!(flow.view(store.now_ms()).phase, TwitchAuthPhase::Success);
    // 5 s（pending）+ 5 s（slow_down）+ 10 s（间隔加了 5 s）
    assert_eq!(store.now_ms(), 20_000);
    let writes = store.writes();
    assert_eq!(writes.len(), 1, "设置只写一次");
    assert_eq!(
        Value::Object(writes[0].clone()),
        json!({ "twitchOauth": "oauth:tok1", "twitchChannel": "streamer" })
    );
    let record = store.record().expect("续期记录落盘");
    assert_eq!(record.refresh_token, "r1");
    assert_eq!(record.expires_at, 20_000 + 14_400_000);
    assert_eq!(record.access_fp, access_fp("oauth:tok1"));
    assert!(auto_refresh_of(&store));
    let sent = http.sent();
    assert_eq!(sent.len(), 4, "设备码 1 次 + 换令牌 3 次");
    assert!(sent[0].starts_with(DEVICE_URL));
    assert!(sent[3].starts_with(TOKEN_URL));
    assert!(sent[3].contains("device_code=dev-123"));
    assert!(sent[3].contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"));
}

#[test]
fn denied_flow_writes_nothing() {
    let flow = AuthFlow::new();
    let http = ScriptHttp::new(vec![
        reply(200, device_body()),
        reply(400, json!({ "message": "authorization_pending" })),
        reply(400, json!({ "message": "access_denied" })),
    ]);
    let store = MemStore::default();
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    assert_eq!(
        poll_until_done(&flow, &job, "cid", &http, &store),
        TwitchAuthPhase::Denied
    );
    assert_eq!(flow.view(store.now_ms()).phase, TwitchAuthPhase::Denied);
    assert!(store.writes().is_empty());
    assert!(store.record().is_none());
}

#[test]
fn flow_expires_by_the_clock() {
    let flow = AuthFlow::new();
    let mut body = device_body();
    body["expires_in"] = json!(6);
    let http = ScriptHttp::new(vec![
        reply(200, body),
        reply(400, json!({ "message": "authorization_pending" })),
    ]);
    let store = MemStore::default();
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    assert_eq!(flow.view(5_999).phase, TwitchAuthPhase::Waiting);
    assert_eq!(
        flow.view(6_000).phase,
        TwitchAuthPhase::Expired,
        "过了期限按过期显示"
    );
    assert_eq!(
        poll_until_done(&flow, &job, "cid", &http, &store),
        TwitchAuthPhase::Expired
    );
    assert_eq!(http.sent().len(), 2, "过期后不再换令牌");
    assert!(store.writes().is_empty());
}

#[test]
fn cancel_before_the_grant_lands_writes_nothing() {
    let flow = Arc::new(AuthFlow::new());
    let mut http = ScriptHttp::new(vec![
        reply(200, device_body()),
        reply(400, json!({ "message": "authorization_pending" })),
        reply(
            200,
            json!({ "access_token": "tok1", "refresh_token": "r1" }),
        ),
    ]);
    http.cancel_at = Some((3, Arc::clone(&flow)));
    let store = MemStore::default();
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    assert_eq!(
        poll_until_done(&flow, &job, "cid", &http, &store),
        TwitchAuthPhase::Idle
    );
    assert_eq!(flow.view(store.now_ms()).phase, TwitchAuthPhase::Idle);
    assert!(store.writes().is_empty(), "取消后拿到的令牌不落");
    assert!(store.record().is_none());

    // 等待期间取消：轮询立刻收手，不再发请求
    let http = ScriptHttp::new(vec![reply(200, device_body())]);
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    flow.reset();
    assert_eq!(
        poll_until_done(&flow, &job, "cid", &http, &store),
        TwitchAuthPhase::Idle
    );
    assert_eq!(http.sent().len(), 1);
}

/// 令牌到手后取登录名（不持闸、至多 15 s）期间用户取消 / 重新开始——取闸后核代号已过期，旧一轮的令牌与
/// 续期记录都不落盘、结论为被取代，槽留给新的一轮；代号仍是当前的才照写。
#[test]
fn grant_superseded_while_fetching_login_writes_nothing() {
    let flow = Arc::new(AuthFlow::new());
    let mut http = ScriptHttp::new(vec![
        reply(200, device_body()),
        reply(
            200,
            json!({ "access_token": "tok1", "refresh_token": "r1", "expires_in": 14400 }),
        ),
    ]);
    *lock(&http.validate) = Some((200, json!({ "login": "Streamer" }).to_string()));
    http.reset_on_validate = Some(Arc::clone(&flow));
    let store = MemStore::default();
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    assert_eq!(
        poll_until_done(&flow, &job, "cid", &http, &store),
        TwitchAuthPhase::Idle
    );
    assert_eq!(
        flow.view(store.now_ms()).phase,
        TwitchAuthPhase::Idle,
        "不把新一轮的槽记成成功"
    );
    assert!(store.writes().is_empty(), "被取代的一轮不写令牌");
    assert!(store.record().is_none(), "也不写续期记录");

    // 直接调：取闸后代号已过期 → 不写、回被取代；仍是当前一轮 → 照写
    let grant = TokenGrant {
        access_token: "tok2".to_owned(),
        refresh_token: Some("r2".to_owned()),
        expires_in_s: 3600,
    };
    let http = ScriptHttp::new(Vec::new());
    let stale = flow.reset();
    let current = flow.reset();
    assert_eq!(
        store_grant(&flow, stale, &grant, &http, &store),
        Ok(GrantStep::Superseded)
    );
    assert!(store.writes().is_empty());
    assert!(store.record().is_none());
    assert_eq!(
        store_grant(&flow, current, &grant, &http, &store),
        Ok(GrantStep::Stored)
    );
    assert_eq!(store.identity().oauth, "oauth:tok2");
    assert!(store.record().is_some());
}

/// 申请设备码期间被新的 `start`（或取消 / 断开）顶掉——被顶掉的一轮回 `notWaiting`（申请本身失败了也一样，
/// 不再报网络 / HTTP 之类的不相干原因），不动新一轮的槽；回包带这个码，设置页据此显示「已被取消，或被新的连接请求取代」。
#[test]
fn superseded_begin_reports_not_waiting() {
    let flow = Arc::new(AuthFlow::new());
    let store = MemStore::default();
    let mut http = ScriptHttp::new(vec![reply(200, device_body())]);
    http.cancel_at = Some((1, Arc::clone(&flow)));
    assert_eq!(begin(&flow, "cid", &http, &store), Err(ERR_NOT_WAITING));
    let mut http = ScriptHttp::new(vec![reply(400, json!({ "message": "invalid client" }))]);
    http.cancel_at = Some((1, Arc::clone(&flow)));
    assert_eq!(
        begin(&flow, "cid", &http, &store),
        Err(ERR_NOT_WAITING),
        "申请失败也按被取代报"
    );
    let view = flow.view(0);
    assert_eq!(
        (view.phase, view.error),
        (TwitchAuthPhase::Idle, None),
        "新一轮的槽不被旧一轮的失败盖掉"
    );
    let r = reply_of(&view, false, Some(ERR_NOT_WAITING), false, true);
    assert_eq!(
        (r.ok, r.error.as_deref()),
        (false, Some(ERR_NOT_WAITING.as_str()))
    );
}

#[test]
fn begin_failures_and_repeated_transient_errors_end_in_error() {
    let flow = AuthFlow::new();
    let store = MemStore::default();
    let http = ScriptHttp::new(vec![reply(400, json!({ "message": "invalid client" }))]);
    assert_eq!(begin(&flow, "cid", &http, &store), Err(ERR_HTTP));
    let view = flow.view(0);
    assert_eq!(
        (view.phase, view.error),
        (TwitchAuthPhase::Error, Some(ERR_HTTP))
    );
    let http = ScriptHttp::new(Vec::new());
    assert_eq!(begin(&flow, "cid", &http, &store), Err(ERR_NETWORK));

    let mut replies = vec![reply(200, device_body())];
    replies.extend((0..5).map(|_| reply(503, json!({ "message": "unavailable" }))));
    let http = ScriptHttp::new(replies);
    let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
    assert_eq!(
        poll_until_done(&flow, &job, "cid", &http, &store),
        TwitchAuthPhase::Error
    );
    assert_eq!(flow.view(store.now_ms()).error, Some(ERR_NETWORK));
    assert_eq!(http.sent().len(), 6, "连续 5 次暂时失败后放弃");
}

#[test]
fn refresh_rotates_token_and_record() {
    let expires = 10_000_000;
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", expires, "oauth:tok1")),
        expires - REFRESH_LEAD_MS - 1,
    );
    let http = ScriptHttp::new(vec![reply(
        200,
        json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
    )]);
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Idle);
    assert!(http.sent().is_empty(), "还没到续期窗口不发请求");

    *lock(&store.now) = expires - REFRESH_LEAD_MS;
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Refreshed);
    let sent = http.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("grant_type=refresh_token"));
    assert!(sent[0].contains("refresh_token=r1"));
    assert_eq!(store.identity().oauth, "oauth:tok2");
    let record = store.record().expect("新记录");
    assert_eq!(record.refresh_token, "r2");
    assert_eq!(record.access_fp, access_fp("oauth:tok2"));
    assert_eq!(record.expires_at, expires - REFRESH_LEAD_MS + 14_400_000);
    assert!(auto_refresh_of(&store));
}

#[test]
fn refresh_keeps_the_new_refresh_token_when_the_settings_write_fails() {
    let now = 5_000_000;
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    *lock(&store.fail_settings) = true;
    let http = ScriptHttp::new(vec![
        reply(
            200,
            json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
        ),
        reply(
            200,
            json!({ "access_token": "tok3", "refresh_token": "r3", "expires_in": 14400 }),
        ),
    ]);
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Retry);
    assert_eq!(store.identity().oauth, "oauth:tok1", "设置没写成");
    let interim = store.record().expect("新 refresh token 先存下");
    assert_eq!(interim.refresh_token, "r2");
    assert_eq!(interim.access_fp, access_fp("oauth:tok1"), "仍挂在旧令牌上");
    assert_eq!(interim.expires_at, now, "下一拍立刻再续");

    *lock(&store.fail_settings) = false;
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Refreshed);
    assert!(
        http.sent()[1].contains("refresh_token=r2"),
        "用新 refresh token 续"
    );
    assert_eq!(store.identity().oauth, "oauth:tok3");
    assert_eq!(store.record().expect("记录").refresh_token, "r3");
}

/// refresh token 被撤销时令牌一并清掉（设置页不再显示已连接），结论带 `revoked` 故障；手工换过令牌只作废记录。
#[test]
fn revoked_refresh_clears_the_token_and_replaced_tokens_drop_the_record() {
    let now = 5_000_000;
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    let http = ScriptHttp::new(vec![reply(
        400,
        json!({ "status": 400, "message": "Invalid refresh token" }),
    )]);
    let step = refresh_once("cid", &http, &store);
    assert_eq!(step, RefreshStep::Revoked);
    assert_eq!(step.fault(), Some(ERR_REVOKED));
    assert!(store.record().is_none());
    assert_eq!(store.identity().oauth, "", "失效的令牌清掉");
    assert_eq!(
        store.writes().last().cloned().map(Value::Object),
        Some(json!({ "twitchOauth": "" }))
    );
    assert!(!auto_refresh_of(&store));

    // 令牌清不掉：记录留着，下一拍续期再被拒时再清
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    *lock(&store.fail_settings) = true;
    let http = ScriptHttp::new(vec![reply(
        400,
        json!({ "status": 400, "message": "Invalid refresh token" }),
    )]);
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Revoked);
    assert_eq!(store.record().expect("记录留着").refresh_token, "r1");

    // 用户手工换过令牌：不发请求直接作废
    let store = MemStore::with(
        "oauth:manual",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    let http = ScriptHttp::new(Vec::new());
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Dropped);
    assert!(http.sent().is_empty());
    assert!(store.record().is_none());
    assert!(!auto_refresh_of(&store));
}

/// 续期请求不持落盘闸发——在途时点「断开」立刻办成（持闸会在这里死锁）；请求回来后发现令牌已断开 / 已换，
/// 新令牌与撤销结论一概不落盘。
#[test]
fn refresh_request_runs_outside_the_store_gate_and_yields_to_disconnect() {
    let now = 5_000_000;
    let granted = reply(
        200,
        json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
    );
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    let http = DuringHttp::new(
        &store,
        |s| assert_eq!(disconnect_with(s), Ok(()), "续期在途时断开不被卡住"),
        granted.clone(),
    );
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Superseded);
    assert_eq!(store.identity().oauth, "", "断开后不把新令牌写回去");
    assert!(store.record().is_none(), "也不把新记录写回去");
    assert_eq!(store.writes().len(), 1, "只有断开那一次写");

    // 在途时用户手工换了令牌：不覆盖手工令牌；旧记录留给下一拍按对不上令牌作废
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    let http = DuringHttp::new(
        &store,
        |s| lock(&s.identity).oauth = "oauth:manual".to_owned(),
        granted,
    );
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Superseded);
    assert_eq!(store.identity().oauth, "oauth:manual");
    assert!(store.writes().is_empty());
    let http = ScriptHttp::new(Vec::new());
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Dropped);

    // 撤销结论同样让位：断开之后不再清一遍、也不报故障
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    let http = DuringHttp::new(
        &store,
        |s| assert_eq!(disconnect_with(s), Ok(())),
        reply(400, json!({ "message": "Invalid refresh token" })),
    );
    let step = refresh_once("cid", &http, &store);
    assert_eq!((step, step.fault()), (RefreshStep::Superseded, None));
}

/// 续期换上新令牌后记录没存下——结论带 `refreshLost` 故障（不再只记日志）；下一拍记录按对不上令牌作废。
#[test]
fn lost_record_after_refresh_is_reported() {
    let now = 5_000_000;
    let store = MemStore::with(
        "oauth:tok1",
        Some(record_json("r1", now, "oauth:tok1")),
        now,
    );
    *lock(&store.fail_record_writes) = true;
    let http = ScriptHttp::new(vec![reply(
        200,
        json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
    )]);
    let step = refresh_once("cid", &http, &store);
    assert_eq!(step, RefreshStep::RecordLost);
    assert_eq!(step.fault(), Some(ERR_REFRESH_LOST));
    assert_eq!(store.identity().oauth, "oauth:tok2", "新令牌照用");
    assert!(!auto_refresh_of(&store));
    *lock(&store.fail_record_writes) = false;
    assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Dropped);
    assert_eq!(RefreshStep::Refreshed.fault(), None);
    assert_eq!(RefreshStep::Dropped.fault(), None);
}

/// 授权故障记进流程槽：`status` 回包带 `phase = error` + 原因码；等待中不动；下一次复位清掉。
#[test]
fn flagged_faults_surface_in_status_until_the_next_reset() {
    let flow = AuthFlow::new();
    assert!(flow.flag(ERR_REFRESH_LOST));
    let r = reply_of(&flow.view(0), true, None, false, true);
    assert_eq!(
        (r.ok, r.phase, r.error.as_deref()),
        (
            true,
            TwitchAuthPhase::Error,
            Some(ERR_REFRESH_LOST.as_str())
        )
    );
    assert_eq!(flow.view(0).phase, TwitchAuthPhase::Error);

    let generation = flow.reset();
    assert_eq!(
        flow.view(0),
        FlowView::default(),
        "重新连接 / 取消 / 断开清掉"
    );
    let device = parse_device_start(200, &device_body().to_string()).expect("设备码");
    assert!(flow.begin_waiting(generation, &device, 60_000));
    assert!(!flow.flag(ERR_REFRESH_LOST), "正在重新连接：不打断");
    assert_eq!(flow.view(0).phase, TwitchAuthPhase::Waiting);
    assert!(flow.is_current(generation));
}

#[test]
fn disconnect_clears_the_token_and_the_record() {
    let store = MemStore::with("oauth:tok1", Some(record_json("r1", 1, "oauth:tok1")), 0);
    assert!(auto_refresh_of(&store));
    assert_eq!(disconnect_with(&store), Ok(()));
    assert!(store.record().is_none());
    assert_eq!(
        store.writes().last().cloned().map(Value::Object),
        Some(json!({ "twitchOauth": "" }))
    );
    assert!(!auto_refresh_of(&store));

    let store = MemStore::with("oauth:tok1", Some(record_json("r1", 1, "oauth:tok1")), 0);
    *lock(&store.fail_settings) = true;
    assert_eq!(disconnect_with(&store), Err(ERR_WRITE));
}
