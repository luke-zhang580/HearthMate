use std::{sync::Arc, time::Duration};

use hm_contract::types::AppSettings;

use super::super::{test_host::StubHost, IntegrationError, IntegrationHost};
use super::{
    classify_auth_error, connect_obs, connect_or_shutdown, error_chain, is_loopback_obs_url,
    obs_awaiting_fresh_after_probe, obs_close_is_fatal_auth, obs_connect_config,
    obs_effective_in_game, obs_escalate_on_latch, obs_process_allows_recording,
    obs_record_transition, obs_should_clear_awaiting_fresh, obs_task, obs_tick_action,
    obws_close_code_matches_ts, parse_obs_endpoint, reconcile_after_reconnect,
    settle_awaiting_fresh, tls_failure, ConnectOutcome, ObsCmd, ObsConfig, ObsEndpoint,
    ObsIntegration, ObsRecordAction, ObsStatus, ObsTarget, ObsTaskState, ObsTimings,
    OBS_AUTH_FAILED_I18N, OBS_CLOSE_ALREADY_IDENTIFIED, OBS_CLOSE_AUTHENTICATION_FAILED,
    OBS_DEFAULT_PORT, OBS_EVENT_SUBSCRIPTIONS, OBS_HANDSHAKE_TIMEOUT_MS, OBS_RECONNECT_MAX_MS,
    OBS_RECONNECT_MIN_MS, OBS_REQUEST_TIMEOUT_MS, OBS_SETTLE_QUIT_MS, OBS_STOP_DELAY_MS,
};

/// 假 OBS 只做一件事：发带 `salt` / `challenge` 的 Hello，收下客户端的第一帧（Identify）后断开，
/// 交回其中的 `d.authentication`（没有就是 `Null`）。鉴权串由 `obws` 算，三组官方向量经它对拍：
/// `obws` 换实现或升级导致口径漂移时这里先红。
async fn identify_authentication<F>(
    salt: &str,
    challenge: &str,
    connect: impl FnOnce(ObsEndpoint) -> F,
) -> serde_json::Value
where
    F: std::future::Future<Output = Result<obws::Client, obws::error::Error>>,
{
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_websockets::Message;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("监听");
    let port = listener.local_addr().expect("端口").port();
    let hello = serde_json::json!({
        "op": 0,
        "d": {
            "obsWebSocketVersion": "5.5.0",
            "rpcVersion": 1,
            "authentication": { "challenge": challenge, "salt": salt }
        }
    })
    .to_string();
    let server = async move {
        let (sock, _) = listener.accept().await.expect("客户端连上");
        let (_, mut ws) = tokio_websockets::ServerBuilder::new()
            .accept(sock)
            .await
            .expect("WS 升级");
        ws.send(Message::text(hello)).await.expect("发 Hello");
        let identify = ws.next().await.expect("收到 Identify").expect("帧完好");
        serde_json::from_str::<serde_json::Value>(identify.as_text().expect("文本帧"))
            .expect("Identify 是 JSON")
    };
    let limit = Duration::from_secs(10);
    let (identify, client) = tokio::join!(
        tokio::time::timeout(limit, server),
        tokio::time::timeout(limit, connect(ep("127.0.0.1", port, false))),
    );
    assert!(
        client.expect("客户端要在断开后返回").is_err(),
        "没有 Identified 不该连上"
    );
    let identify = identify.expect("服务端没等到 Identify");
    assert_eq!(
        identify["op"], 1,
        "Hello 之后的第一帧是 Identify：{identify}"
    );
    identify["d"]["authentication"].clone()
}

/// 简单向量（期望值由独立实现预先算好），走生产的 [`connect_obs`]。
#[tokio::test]
async fn auth_vector_simple() {
    let auth = identify_authentication("salt", "challenge", |e| async move {
        connect_obs(&e, "test", Duration::from_secs(5)).await
    })
    .await;
    assert_eq!(auth, "e8+6Scly80/OsQGEYK6+RY6JrukPbvA3qve+QIjpdno=");
}

/// obs-websocket 协议文档示例盐 / 挑战，走生产的 [`connect_obs`]。
#[tokio::test]
async fn auth_vector_protocol_doc() {
    let auth = identify_authentication(
        "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
        "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=",
        |e| async move { connect_obs(&e, "supersecretpassword", Duration::from_secs(5)).await },
    )
    .await;
    assert_eq!(auth, "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=");
}

/// 空密码仍按规范哈希。生产不配密码时不交给 `obws`（Identify 不带鉴权串，
/// 要认证的 OBS 回 4009 → 「需要密码」），所以向量本身直接把 `Some("")` 交给 `obws` 对拍。
#[tokio::test]
async fn auth_vector_empty_password() {
    let auth = identify_authentication("s", "c", |e| async move {
        let mut config = obs_connect_config(&e, "", Duration::from_secs(5));
        assert_eq!(config.password, None, "生产不配密码时不交给 obws");
        config.password = Some("");
        obws::Client::connect_with_config(config).await
    })
    .await;
    assert_eq!(auth, "kmEaZ9AUg7cRF07bRxvHT8JbwCU8B7877A/FP6woVNY=");

    let unset = identify_authentication("s", "c", |e| async move {
        connect_obs(&e, "", Duration::from_secs(5)).await
    })
    .await;
    assert_eq!(unset, serde_json::Value::Null, "没配密码不带鉴权串");
}

#[test]
fn fatal_auth_close_codes() {
    assert!(obs_close_is_fatal_auth(Some(4007)));
    assert!(obs_close_is_fatal_auth(Some(OBS_CLOSE_ALREADY_IDENTIFIED)));
    assert!(obs_close_is_fatal_auth(Some(
        OBS_CLOSE_AUTHENTICATION_FAILED
    )));
    // 普通异常断开仍可重连
    assert!(!obs_close_is_fatal_auth(Some(1006)));
    assert!(!obs_close_is_fatal_auth(Some(1000)));
    assert!(!obs_close_is_fatal_auth(None));
    assert_eq!(OBS_AUTH_FAILED_I18N, "status.obsAuthFailed");
}

/// obws 的关闭码枚举必须与本模块写死的三个关闭码一致（口径守卫）。
#[test]
fn obws_close_codes_match_ts() {
    assert!(obws_close_code_matches_ts());
}

/// 缺省只认本机地址：ws/wss + 127.0.0.0/8、localhost、::1；其余协议与非法 URL 一律不算。
#[test]
fn loopback_only_by_default() {
    assert!(is_loopback_obs_url("ws://127.0.0.1:4455"));
    assert!(is_loopback_obs_url("ws://127.0.0.2:4455"));
    assert!(is_loopback_obs_url("ws://127.255.255.255:4455"));
    assert!(is_loopback_obs_url("ws://localhost:4455"));
    assert!(is_loopback_obs_url("ws://LOCALHOST:4455"));
    assert!(is_loopback_obs_url("ws://[::1]:4455"));
    assert!(is_loopback_obs_url("wss://127.0.0.1:4455"));
    // 非回环 / 非 ws 协议 / 非法 URL
    assert!(!is_loopback_obs_url("ws://192.168.1.4:4455"));
    assert!(!is_loopback_obs_url("ws://obs.example.com:4455"));
    assert!(!is_loopback_obs_url("http://127.0.0.1:4455"));
    assert!(!is_loopback_obs_url("127.0.0.1:4455"));
    assert!(!is_loopback_obs_url(""));
    // WHATWG 的 IPv4 解析会把缺位补齐（`127.0.0` → `127.0.0.0`、`127.1` → `127.0.0.1`），
    // 补齐后的形态同样判为本机。
    assert!(is_loopback_obs_url("ws://127.0.0:4455"));
    assert!(is_loopback_obs_url("ws://127.1:4455"));
    // 段越界时 URL 解析本身就失败
    assert!(!is_loopback_obs_url("ws://127.0.0.256:4455"));
}

fn ep(host: &str, port: u16, tls: bool) -> ObsEndpoint {
    ObsEndpoint {
        host: host.to_owned(),
        port,
        tls,
    }
}

/// 不带密码的连接目标（任务级用例的起点）。
fn target(endpoint: ObsEndpoint) -> ObsTarget {
    ObsTarget {
        endpoint,
        password: String::new(),
    }
}

#[test]
fn endpoint_parsing() {
    assert_eq!(
        parse_obs_endpoint("ws://127.0.0.1:4455"),
        Some(ep("127.0.0.1", 4455, false))
    );
    // 没写端口时用 obs-websocket 的默认 4455，而不是 ws 的 80
    assert_eq!(
        parse_obs_endpoint("ws://127.0.0.1"),
        Some(ep("127.0.0.1", OBS_DEFAULT_PORT, false))
    );
    assert_eq!(
        parse_obs_endpoint("ws://[::1]:4455"),
        Some(ep("[::1]", 4455, false))
    );
    // wss：scheme 大小写不敏感；显式端口原样；没写端口按 443（TLS 反向代理惯例）。
    // `url` 会把 `:443` 规范化掉，显式写了也必须是 443 而不是 4455
    assert_eq!(
        parse_obs_endpoint("wss://obs.example.com:4455"),
        Some(ep("obs.example.com", 4455, true))
    );
    assert_eq!(
        parse_obs_endpoint("WSS://127.0.0.1:4466"),
        Some(ep("127.0.0.1", 4466, true))
    );
    assert_eq!(
        parse_obs_endpoint("wss://obs.example.com:443"),
        Some(ep("obs.example.com", 443, true))
    );
    assert_eq!(
        parse_obs_endpoint("wss://obs.example.com"),
        Some(ep("obs.example.com", 443, true))
    );
    assert_eq!(
        parse_obs_endpoint("wss://[::1]:8443"),
        Some(ep("[::1]", 8443, true))
    );
    // 其余 scheme / 缺 host / 不是 URL 一律拒绝
    assert_eq!(parse_obs_endpoint("http://127.0.0.1:4455"), None);
    assert_eq!(parse_obs_endpoint("https://127.0.0.1:4455"), None);
    assert_eq!(parse_obs_endpoint("wss://"), None);
    assert_eq!(parse_obs_endpoint("nonsense"), None);
}

/// `wss://` 选 TLS、`ws://` 选明文，只由 scheme 决定，不再静默降级成明文。
/// `start()` 对 `wss` 照常起任务（本机与 opt-in 的远程一样），不再回 `ObsBadUrl`。
#[tokio::test]
async fn wss_selects_tls_and_ws_stays_plaintext() {
    // 生产由 run() 装进程默认加密实现；单测进程没走 run()，要连 wss 的用例自己装
    crate::tls::install_process_crypto_provider();
    let timeout = Duration::from_secs(7);
    let wss = parse_obs_endpoint("wss://obs.example.com:4455").expect("wss 可解析");
    let cfg = obs_connect_config(&wss, "pw", timeout);
    assert!(cfg.tls, "wss 必须走 TLS");
    assert_eq!((cfg.host, cfg.port), ("obs.example.com", 4455));
    assert_eq!(cfg.password, Some("pw"));
    assert_eq!(cfg.connect_timeout, timeout);
    assert!(cfg
        .dangerous
        .as_ref()
        .is_some_and(|d| d.skip_studio_version_check && d.skip_websocket_version_check));

    let ws = parse_obs_endpoint("ws://127.0.0.1:4455").expect("ws 可解析");
    let cfg = obs_connect_config(&ws, "", timeout);
    assert!(!cfg.tls, "ws 不得尝试 TLS");
    assert_eq!((cfg.host, cfg.port), ("127.0.0.1", 4455));
    assert_eq!(cfg.password, None);

    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let mut obs = ObsIntegration::default();
    // 端口 1 上没有服务：任务起得来、连接失败进退避；远程用文档专用地址段（RFC 5737 的
    // `TEST-NET-1`）的 IP，免得走 DNS
    for (url, allow_remote) in [("wss://127.0.0.1:1", false), ("wss://192.0.2.1:1", true)] {
        obs.start(
            &ObsConfig {
                enabled: true,
                url: url.to_owned(),
                password: "pw".to_owned(),
                allow_remote,
            },
            &host,
        )
        .unwrap_or_else(|e| panic!("{url}：wss 应照常起任务：{e:?}"));
        assert!(obs.is_running(), "{url}");
        assert!(!obs.status().remote_blocked, "{url}");
        obs.stop();
    }
}

/// 假服务器：每收下一条连接，读到至少 3 个字节后把开头发到 `seen`，再按 `reply` 回一段明文
/// 并把连接挂着；`reply` 为 `None` 时一个字节都不回（握手卡住）。
async fn fake_server(
    reply: Option<&'static [u8]>,
) -> (
    u16,
    tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("监听");
    let port = listener.local_addr().expect("端口").port();
    let (seen_tx, seen_rx) = tokio::sync::mpsc::unbounded_channel();
    let server = super::super::runtime_handle().spawn(async move {
        let mut held = Vec::new();
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut head = Vec::new();
            let mut buf = [0_u8; 1024];
            while head.len() < 3 {
                match sock.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let _ = seen_tx.send(head);
            if let Some(bytes) = reply {
                let _ = sock.write_all(bytes).await;
                let _ = sock.flush().await;
            }
            held.push(sock);
        }
    });
    (port, seen_rx, server)
}

/// `wss://` 的失败语义：连到只说明文的服务器（obs-websocket 本身就是）时在 TLS 层失败——
/// 服务器收到的首字节是 TLS 握手记录（0x16）而不是 `GET`，错误链里是 rustls 错误、不算认证熔断；
/// 任务随后进退避，**不会**马上改用明文 `ws://` 再连一次。对照：`ws://` 直接发明文升级请求，
/// 不尝试 TLS。（webpki 根证书不信任自签证书，真 TLS 端点连通列为真机复核项。）
#[tokio::test]
async fn wss_against_plaintext_server_fails_in_tls_without_plaintext_fallback() {
    use tokio::sync::{mpsc, watch};
    const REPLY: &[u8] = b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n";
    crate::tls::install_process_crypto_provider();
    let (port, mut seen, server) = fake_server(Some(REPLY)).await;
    let limit = Duration::from_secs(10);

    // 1. wss：TLS 握手失败，错误链点名 TLS
    let wss = ep("127.0.0.1", port, true);
    let res = tokio::time::timeout(limit, connect_obs(&wss, "", Duration::from_secs(5)))
        .await
        .expect("TLS 失败要立刻返回，而不是挂到超时");
    let Err(err) = res else {
        panic!("wss 连明文服务器不可能成功");
    };
    assert!(matches!(err, obws::error::Error::Connect(_)), "{err:?}");
    assert!(
        tls_failure(&err).is_some(),
        "错误链里要有 rustls 错误：{}",
        error_chain(&err)
    );
    assert!(
        error_chain(&err).len() > err.to_string().len(),
        "日志要带上链尾的真实原因：{}",
        error_chain(&err)
    );
    assert_eq!(
        classify_auth_error(&err, false),
        None,
        "TLS 失败不是认证熔断，按退避重试"
    );
    let head = tokio::time::timeout(limit, seen.recv())
        .await
        .expect("服务器收到连接")
        .expect("通道");
    assert_eq!(
        head.first(),
        Some(&0x16),
        "wss 首包必须是 TLS 握手记录：{head:?}"
    );
    assert!(!head.starts_with(b"GET"), "wss 不得发明文升级请求");

    // 2. ws：明文升级请求，不尝试 TLS；失败原因也与 TLS 无关
    let ws = ep("127.0.0.1", port, false);
    let res = tokio::time::timeout(limit, connect_obs(&ws, "", Duration::from_secs(5)))
        .await
        .expect("明文失败要立刻返回");
    let Err(err) = res else {
        panic!("假服务器回 400，升级不可能成功");
    };
    assert!(
        tls_failure(&err).is_none(),
        "ws 路径不该出现 TLS 错误：{}",
        error_chain(&err)
    );
    let head = tokio::time::timeout(limit, seen.recv())
        .await
        .expect("服务器收到连接")
        .expect("通道");
    assert!(
        head.starts_with(b"GET"),
        "ws 首包必须是明文 HTTP 升级请求：{head:?}"
    );

    // 3. 任务层：wss 失败后进退避（下限 8.5 s），不会马上换明文重连
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let (status_tx, status_rx) = watch::channel(ObsStatus::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let task = super::super::runtime_handle().spawn(obs_task(
        target(wss.clone()),
        host,
        status_tx,
        cmd_rx,
        ObsTimings {
            handshake: Duration::from_secs(5),
            ..ObsTimings::PRODUCTION
        },
    ));
    let head = tokio::time::timeout(limit, seen.recv())
        .await
        .expect("任务发起连接")
        .expect("通道");
    assert_eq!(head.first(), Some(&0x16), "任务同样只走 TLS：{head:?}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        seen.try_recv().is_err(),
        "TLS 失败后不得立刻以明文（或任何形式）重连"
    );
    {
        let st = status_rx.borrow();
        assert!(!st.connected);
        assert_eq!(st.auth_error, None, "TLS 失败不是认证失败");
    }
    cmd_tx.send(ObsCmd::Shutdown).expect("发送停机");
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .expect("退避期间收到停机要立即退出")
        .expect("任务不 panic");
    server.abort();
}

/// TLS 路径同样被整个握手超时罩住、同样可被停机打断。假服务器收下 TCP
/// 后一个字节都不回，TLS 卡在等 ServerHello。
#[tokio::test]
async fn tls_handshake_is_bounded_and_interruptible() {
    use tokio::sync::{mpsc, watch};
    crate::tls::install_process_crypto_provider();
    let (port, mut seen, server) = fake_server(None).await;
    let wss = ep("127.0.0.1", port, true);

    // 1. 外层握手超时照样生效（obws 自己的 connect_timeout 给 60 s，不靠它）
    let (_keep, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
    let started = std::time::Instant::now();
    let out = connect_or_shutdown(
        connect_obs(&wss, "", Duration::from_secs(60)),
        Duration::from_millis(300),
        &mut rx,
    )
    .await;
    match out {
        ConnectOutcome::TimedOut => {}
        ConnectOutcome::Failed(e) => panic!("应按超时返回而不是失败：{}", error_chain(&e)),
        ConnectOutcome::Connected(_) => panic!("假服务器不回包，不可能连上"),
        ConnectOutcome::Shutdown => panic!("没有发停机"),
        ConnectOutcome::Retarget(_) => panic!("没有改连接目标"),
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    let head = tokio::time::timeout(Duration::from_secs(5), seen.recv())
        .await
        .expect("服务器收到连接")
        .expect("通道");
    assert_eq!(head.first(), Some(&0x16), "确实卡在 TLS 握手：{head:?}");

    // 2. obs_task：TLS 握手卡住期间停机立即退出
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let (status_tx, status_rx) = watch::channel(ObsStatus::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let task = super::super::runtime_handle().spawn(obs_task(
        target(wss),
        host,
        status_tx,
        cmd_rx,
        ObsTimings {
            handshake: Duration::from_secs(60),
            ..ObsTimings::PRODUCTION
        },
    ));
    let head = tokio::time::timeout(Duration::from_secs(5), seen.recv())
        .await
        .expect("任务发起 TLS 握手")
        .expect("通道");
    assert_eq!(head.first(), Some(&0x16), "{head:?}");
    assert!(!task.is_finished(), "前提：任务卡在 TLS 握手阶段");
    assert!(!status_rx.borrow().connected);
    cmd_tx.send(ObsCmd::Shutdown).expect("发送停机");
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .expect("TLS 握手期间收到停机要立即退出，不能等满握手超时")
        .expect("任务不 panic");
    server.abort();
}

/// 整个握手（不只是 TCP + WS 升级）罩在超时里；连接期间收到停机立即返回；
/// 停机与握手同时就绪时停机优先（`biased`）。
#[tokio::test]
async fn whole_handshake_is_bounded_and_shutdown_interrupts_it() {
    use tokio::sync::mpsc;
    // 1. 握手永远不完成（OBS 回了 Hello 之后不再应答）：到点判超时，而不是永远挂着
    let (_keep, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
    let started = std::time::Instant::now();
    let out = connect_or_shutdown(
        std::future::pending::<Result<(), ()>>(),
        Duration::from_millis(100),
        &mut rx,
    )
    .await;
    assert!(matches!(out, ConnectOutcome::TimedOut), "{out:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    // 2. 连接期间收到停机：立即返回
    let (tx, mut rx) = mpsc::unbounded_channel();
    tx.send(ObsCmd::Shutdown).expect("发送");
    let out = connect_or_shutdown(
        std::future::pending::<Result<(), ()>>(),
        Duration::from_secs(3600),
        &mut rx,
    )
    .await;
    assert!(matches!(out, ConnectOutcome::Shutdown), "{out:?}");
    // 3. 停机与握手同时就绪：停机优先
    let (tx, mut rx) = mpsc::unbounded_channel();
    tx.send(ObsCmd::Shutdown).expect("发送");
    let out = connect_or_shutdown(
        std::future::ready(Ok::<u8, ()>(7)),
        Duration::from_secs(1),
        &mut rx,
    )
    .await;
    assert!(matches!(out, ConnectOutcome::Shutdown), "{out:?}");
    // 4. 命令通道已关闭（发送端随 `Running` 一起 drop）同样视为停机
    let (tx, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
    drop(tx);
    let out = connect_or_shutdown(
        std::future::pending::<Result<(), ()>>(),
        Duration::from_secs(3600),
        &mut rx,
    )
    .await;
    assert!(matches!(out, ConnectOutcome::Shutdown), "{out:?}");
    // 5. 正常完成 / 失败原样带回
    let (_keep, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
    let out = connect_or_shutdown(
        std::future::ready(Ok::<u8, ()>(7)),
        Duration::from_secs(1),
        &mut rx,
    )
    .await;
    assert!(matches!(out, ConnectOutcome::Connected(7)), "{out:?}");
    let out = connect_or_shutdown(
        std::future::ready(Err::<u8, &str>("refused")),
        Duration::from_secs(1),
        &mut rx,
    )
    .await;
    assert!(matches!(out, ConnectOutcome::Failed("refused")), "{out:?}");
}

/// 端到端：假 OBS 收下 TCP 连接后一个字节都不回（握手卡住）。连接期间发停机，
/// 任务要立即退出——旧实现 `connect_obs(..).await` 不与命令一起 select，要等满握手超时。
#[tokio::test]
async fn obs_task_exits_on_shutdown_while_handshake_is_stuck() {
    use tokio::sync::{mpsc, watch};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("监听");
    let port = listener.local_addr().expect("端口").port();
    let fake_obs = super::super::runtime_handle().spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let (status_tx, status_rx) = watch::channel(ObsStatus::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let task = super::super::runtime_handle().spawn(obs_task(
        target(ep("127.0.0.1", port, false)),
        host,
        status_tx,
        cmd_rx,
        ObsTimings {
            handshake: Duration::from_secs(60),
            ..ObsTimings::PRODUCTION
        },
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!task.is_finished(), "前提：任务卡在握手阶段");
    assert!(!status_rx.borrow().connected);
    cmd_tx.send(ObsCmd::Shutdown).expect("发送停机");
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .expect("连接期间收到停机要立即退出，不能等满握手超时")
        .expect("任务不 panic");
    fake_obs.abort();
}

/* ─────────── 假 obs-websocket v5 服务端 ─────────── */

/// 假服务端在每条连接握手完成时发的事件名（与 requestType 并列进 [`FakeObs::events`]）。
const FAKE_CONNECTED: &str = "<connected>";

/// 假 obs-websocket v5 服务端：完成 Hello / Identify / Identified，应答 `GetVersion` 与录像三条请求。
/// OBS 那头的录像状态跨连接保存在 `recording` 里——WebSocket 断线不影响录像本身，与真 OBS 一致。
struct FakeObs {
    port: u16,
    /// `(连接序号, requestType)`；握手完成时另发 `(序号, FAKE_CONNECTED)`。序号从 1 起
    events: tokio::sync::mpsc::UnboundedReceiver<(usize, String)>,
    /// 发一次就断开当前连接：`true` 先发关闭帧再丢掉连接（OBS 重启 WebSocket 服务同形），
    /// `false` 直接丢掉 TCP、不发关闭帧（OBS 崩溃 / 被杀同形）
    kick: tokio::sync::mpsc::UnboundedSender<bool>,
    /// `gated` 时第 2 条起每条连接要先拿到一张放行票才受理（测试借此卡住重连的时机）
    admit: tokio::sync::mpsc::UnboundedSender<()>,
    /// OBS 是否在录
    recording: Arc<std::sync::atomic::AtomicBool>,
    /// 接下来这么多条 `GetRecordStatus` 照收（照发事件）但不应答：OBS 过载同形
    swallow: Arc<std::sync::atomic::AtomicUsize>,
    server: tokio::task::JoinHandle<()>,
}

/// 假 OBS 对一条客户端消息的应答：`(requestType, 应答 JSON 文本)`；不是请求（op ≠ 6）时 `None`。
/// JSON 形状取自 obws 0.15 自带的 mock（`tests/integration/{common,recording}.rs`）。
fn fake_obs_reply(
    text: Option<&str>,
    recording: &std::sync::atomic::AtomicBool,
) -> Option<(String, String)> {
    use serde_json::{json, Value};
    use std::sync::atomic::Ordering;
    let v: Value = serde_json::from_str(text?).ok()?;
    if v["op"] != 6 {
        return None;
    }
    let request_type = v["d"]["requestType"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let data = match request_type.as_str() {
        "GetVersion" => json!({
            "obsStudioVersion": "31.0.0",
            "obsWebSocketVersion": "5.5.0",
            "rpcVersion": 1,
            "availableRequests": [],
            "supportedImageFormats": [],
            "platform": "fake",
            "platformDescription": ""
        }),
        "GetRecordStatus" => json!({
            "outputActive": recording.load(Ordering::SeqCst),
            "outputPaused": false,
            "outputTimecode": "00:00:00.000",
            "outputDuration": 0,
            "outputBytes": 0
        }),
        "StartRecord" => {
            recording.store(true, Ordering::SeqCst);
            Value::Null
        }
        "StopRecord" => {
            recording.store(false, Ordering::SeqCst);
            json!({ "outputPath": "/tmp/hearthmate-fake-obs.mkv" })
        }
        _ => Value::Null,
    };
    let reply = json!({
        "op": 7,
        "d": {
            "requestType": request_type,
            "requestId": v["d"]["requestId"],
            "requestStatus": { "result": true, "code": 100 },
            "responseData": data
        }
    });
    Some((request_type, reply.to_string()))
}

/// 起一个假 OBS（见 [`FakeObs`]）。不配认证：Hello 不带 `authentication`，本端的密码不参与握手。
async fn fake_obs(gated: bool) -> FakeObs {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_websockets::Message;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("监听");
    let port = listener.local_addr().expect("端口").port();
    let (events_tx, events) = tokio::sync::mpsc::unbounded_channel();
    let (kick, mut kick_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
    let (admit, mut admit_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let recording = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let rec = Arc::clone(&recording);
    let swallow = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mute = Arc::clone(&swallow);
    let server = super::super::runtime_handle().spawn(async move {
        let mut conn = 0_usize;
        loop {
            if gated && conn > 0 && admit_rx.recv().await.is_none() {
                return;
            }
            let Ok((sock, _)) = listener.accept().await else {
                return;
            };
            conn += 1;
            let Ok((_, mut ws)) = tokio_websockets::ServerBuilder::new().accept(sock).await else {
                continue;
            };
            let hello = r#"{"op":0,"d":{"obsWebSocketVersion":"5.5.0","rpcVersion":1}}"#;
            if ws.send(Message::text(hello)).await.is_err() {
                continue;
            }
            // Identify：内容不校验
            if !matches!(ws.next().await, Some(Ok(_))) {
                continue;
            }
            let identified = r#"{"op":2,"d":{"negotiatedRpcVersion":1}}"#;
            if ws.send(Message::text(identified)).await.is_err() {
                continue;
            }
            let _ = events_tx.send((conn, FAKE_CONNECTED.to_owned()));
            loop {
                tokio::select! {
                    Some(graceful) = kick_rx.recv() => {
                        if graceful {
                            let _ = ws.send(Message::close(None, "")).await;
                        }
                        break;
                    }
                    msg = ws.next() => {
                        let Some(Ok(msg)) = msg else {
                            break;
                        };
                        let Some((request_type, reply)) = fake_obs_reply(msg.as_text(), &rec)
                        else {
                            continue;
                        };
                        let unanswered = request_type == "GetRecordStatus"
                            && mute
                                .fetch_update(
                                    std::sync::atomic::Ordering::SeqCst,
                                    std::sync::atomic::Ordering::SeqCst,
                                    |n| n.checked_sub(1),
                                )
                                .is_ok();
                        let _ = events_tx.send((conn, request_type));
                        if unanswered {
                            continue;
                        }
                        if ws.send(Message::text(reply)).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
    FakeObs {
        port,
        events,
        kick,
        admit,
        recording,
        swallow,
        server,
    }
}

/// 在 `within` 内等第一条满足 `want(连接序号, 事件名)` 的事件，跳过其余；等不到返回 `None`。
async fn next_matching(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<(usize, String)>,
    within: Duration,
    want: impl Fn(usize, &str) -> bool,
) -> Option<(usize, String)> {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Some((conn, name))) if want(conn, name.as_str()) => return Some((conn, name)),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return None,
        }
    }
}

/// 对局中本端开了录像 → WebSocket 断线 → 断线期间对局结束 → 重连：本端开的这段录像
/// 要在重连后立即停掉。旧实现每次会话把 `last_in_game` 从 false 起算，`(false, false)` 没有下沿，
/// 4 s 对账看到「在录且是我们的」也不动作——录像一直录到下一局终局或退出应用。
#[tokio::test]
async fn obs_task_stops_owned_recording_when_game_ended_while_disconnected() {
    use std::sync::atomic::Ordering;
    use tokio::sync::{mpsc, watch};
    let mut obs = fake_obs(true).await;
    let stub = Arc::new(StubHost::default());
    stub.in_game.store(true, Ordering::SeqCst);
    let host: Arc<dyn IntegrationHost> = stub.clone();
    let (status_tx, status_rx) = watch::channel(ObsStatus::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let task = super::super::runtime_handle().spawn(obs_task(
        target(ep("127.0.0.1", obs.port, false)),
        host,
        status_tx,
        cmd_rx,
        ObsTimings {
            handshake: Duration::from_secs(5),
            reconnect_min_ms: 50,
            status_poll: Duration::from_millis(200),
            ..ObsTimings::PRODUCTION
        },
    ));
    let limit = Duration::from_secs(5);

    // 会话 1：对局中开录
    let started = next_matching(&mut obs.events, limit, |c, name| {
        c == 1 && name == "StartRecord"
    })
    .await;
    assert!(started.is_some(), "会话 1：对局中应开录");
    assert!(obs.recording.load(Ordering::SeqCst));

    // 断线：等本端察觉（放行票没给之前第二条连接受理不了，断开态是稳定的）
    obs.kick.send(true).expect("断线");
    let deadline = tokio::time::Instant::now() + limit;
    while status_rx.borrow().connected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "本端应在对账节拍内察觉断线"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // 断线期间对局结束，然后放行重连
    stub.in_game.store(false, Ordering::SeqCst);
    obs.admit.send(()).expect("放行重连");
    let reconnected = next_matching(&mut obs.events, limit, |c, name| {
        c == 2 && name == FAKE_CONNECTED
    })
    .await;
    assert!(reconnected.is_some(), "应重连上");
    let stop = next_matching(&mut obs.events, Duration::from_secs(3), |_, name| {
        name == "StopRecord"
    })
    .await;
    assert_eq!(
        stop.map(|(c, _)| c),
        Some(2),
        "重连后要补上终局下沿，停掉本端开的录像"
    );
    assert!(!obs.recording.load(Ordering::SeqCst));

    cmd_tx.send(ObsCmd::Shutdown).expect("停机");
    tokio::time::timeout(limit, task)
        .await
        .expect("停机后应退出")
        .expect("任务不 panic");
    obs.server.abort();
}

/// 计划外（请求应答超时）：OBS 崩溃时对端只关 TCP、不发关闭帧，obws 此后发出的第一条请求
/// 永远等不到应答。旧实现没有请求超时，会话卡死在对账请求上、状态恒为「已连接」、不再重连；
/// 现在按 [`ObsTimings::request`] 超时后按断线处理，退避后重连。
#[tokio::test]
async fn silent_tcp_drop_times_out_the_pending_request_and_reconnects() {
    use tokio::sync::{mpsc, watch};
    let mut obs = fake_obs(false).await;
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let (status_tx, status_rx) = watch::channel(ObsStatus::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let task = super::super::runtime_handle().spawn(obs_task(
        target(ep("127.0.0.1", obs.port, false)),
        host,
        status_tx,
        cmd_rx,
        ObsTimings {
            handshake: Duration::from_secs(5),
            reconnect_min_ms: 50,
            status_poll: Duration::from_millis(200),
            request: Duration::from_millis(500),
        },
    ));
    let limit = Duration::from_secs(5);
    let first = next_matching(&mut obs.events, limit, |c, name| {
        c == 1 && name == FAKE_CONNECTED
    })
    .await;
    assert!(first.is_some(), "应连上");
    let polled = next_matching(&mut obs.events, limit, |c, name| {
        c == 1 && name == "GetRecordStatus"
    })
    .await;
    assert!(polled.is_some(), "前提：会话在对账");
    // 测试时序：假服务端在 `events_tx.send` 记下这条请求之后才把应答写回 WebSocket
    // （见 `fake_obs` 循环），`serve_connection` 要等应答 `.await` 完才把 `status.connected`
    // 置真——`next_matching` 只证明请求已发出，不保证这一轮应答已经跑完。原写法紧接着单次
    // `borrow()` 在多线程运行时上偶发落在这个往返之间，与实现无关；改成按截止时间轮询到变化
    // 为止（不加长睡眠，只是把「等一次」换成「等到位或超时」）。
    let deadline = tokio::time::Instant::now() + limit;
    while !status_rx.borrow().connected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "前提：首次对账后应很快变为已连接"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    obs.kick.send(false).expect("不发关闭帧直接断 TCP");
    let again = next_matching(&mut obs.events, limit, |c, name| {
        c == 2 && name == FAKE_CONNECTED
    })
    .await;
    assert!(
        again.is_some(),
        "卡住的请求要按超时处理并重连，不能永远挂在等应答上"
    );

    cmd_tx.send(ObsCmd::Shutdown).expect("停机");
    tokio::time::timeout(limit, task)
        .await
        .expect("停机后应退出")
        .expect("任务不 panic");
    obs.server.abort();
}

/// 重连后第一条 `GetRecordStatus` 超时（OBS 过载）要按
/// 断线处理、保留本端录像的所有权，退避后重连再对账。旧实现把超时当成「OBS 没在录」：所有权清零、
/// 照常进会话（不再重连），之后的对账只把这段录像当「他人录像」提示，终局也不发 `StopRecord`。
#[tokio::test]
async fn first_reconcile_timeout_after_reconnect_keeps_ownership() {
    use std::sync::atomic::Ordering;
    use tokio::sync::{mpsc, watch};
    let mut obs = fake_obs(true).await;
    let stub = Arc::new(StubHost::default());
    stub.in_game.store(true, Ordering::SeqCst);
    let host: Arc<dyn IntegrationHost> = stub.clone();
    let (status_tx, status_rx) = watch::channel(ObsStatus::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let task = super::super::runtime_handle().spawn(obs_task(
        target(ep("127.0.0.1", obs.port, false)),
        host,
        status_tx,
        cmd_rx,
        ObsTimings {
            handshake: Duration::from_secs(5),
            reconnect_min_ms: 50,
            status_poll: Duration::from_millis(200),
            request: Duration::from_millis(500),
        },
    ));
    let limit = Duration::from_secs(5);

    // 会话 1：对局中开录（本端拥有）
    let started = next_matching(&mut obs.events, limit, |c, name| {
        c == 1 && name == "StartRecord"
    })
    .await;
    assert!(started.is_some(), "会话 1：对局中应开录");

    // 断线：等本端察觉（放行票没给之前第二条连接受理不了，断开态是稳定的）
    obs.kick.send(true).expect("断线");
    let deadline = tokio::time::Instant::now() + limit;
    while status_rx.borrow().connected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "本端应在对账节拍内察觉断线"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // OBS 过载：第 2 条连接的首条 GetRecordStatus 照收不应答；放行第 2、3 条连接
    obs.swallow.store(1, Ordering::SeqCst);
    obs.admit.send(()).expect("放行第 2 条连接");
    obs.admit.send(()).expect("放行第 3 条连接");
    let unanswered = next_matching(&mut obs.events, limit, |c, name| {
        c == 2 && name == "GetRecordStatus"
    })
    .await;
    assert!(unanswered.is_some(), "前提：第 2 条连接发了首条对账请求");
    let reconnected = next_matching(&mut obs.events, limit, |c, name| {
        c == 3 && name == FAKE_CONNECTED
    })
    .await;
    assert!(
        reconnected.is_some(),
        "首条对账超时要按断线处理、退避后重连，不能照常进会话"
    );
    let deadline = tokio::time::Instant::now() + limit;
    while !status_rx.borrow().connected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "第 3 条连接首次对账后应变为已连接"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !status_rx.borrow().foreign_recording,
        "本端开的录像不能被当成他人录像"
    );

    // 终局：停掉本端开的这段录像
    stub.in_game.store(false, Ordering::SeqCst);
    let stop = next_matching(&mut obs.events, limit, |_, name| name == "StopRecord").await;
    assert_eq!(stop.map(|(c, _)| c), Some(3), "所有权还在：终局照常停录");
    assert!(!obs.recording.load(Ordering::SeqCst));

    cmd_tx.send(ObsCmd::Shutdown).expect("停机");
    tokio::time::timeout(limit, task)
        .await
        .expect("停机后应退出")
        .expect("任务不 panic");
    obs.server.abort();
}

/// 对局中改 OBS 设置（这里只改密码）不得停掉本端正在录的这一局，也不得立刻换连接；
/// 终局在旧连接上照常停录之后再按新设置重连（本端在录时推迟重建）。旧实现 `start()`
/// 发现配置不同就停旧任务（旧任务收尾时 StopRecord）、起新任务：一局被截成两段或后半局没录像。
#[tokio::test]
async fn changing_obs_settings_mid_game_defers_until_owned_recording_stops() {
    use std::sync::atomic::Ordering;
    let mut obs = fake_obs(false).await;
    let stub = Arc::new(StubHost::default());
    stub.in_game.store(true, Ordering::SeqCst);
    let host: Arc<dyn IntegrationHost> = stub.clone();
    let mut integration = ObsIntegration::default();
    let cfg = ObsConfig {
        enabled: true,
        url: format!("ws://127.0.0.1:{}", obs.port),
        password: "old".to_owned(),
        allow_remote: false,
    };
    integration.start(&cfg, &host).expect("起任务");
    let limit = Duration::from_secs(5);
    let started = next_matching(&mut obs.events, limit, |c, name| {
        c == 1 && name == "StartRecord"
    })
    .await;
    assert!(started.is_some(), "对局中应开录");

    // 对局中改密码
    integration
        .start(
            &ObsConfig {
                password: "new".to_owned(),
                ..cfg.clone()
            },
            &host,
        )
        .expect("改设置不报错");
    let early = next_matching(&mut obs.events, Duration::from_millis(1500), |_, name| {
        name == "StopRecord" || name == FAKE_CONNECTED
    })
    .await;
    assert!(
        early.is_none(),
        "对局中改设置不得停录、不得立刻换连接：{early:?}"
    );
    assert!(obs.recording.load(Ordering::SeqCst), "这一局还在录");
    assert!(integration.status().connected, "旧连接照常工作");

    // 终局：先在旧连接上停录，再按新设置重连
    stub.in_game.store(false, Ordering::SeqCst);
    let stop = next_matching(&mut obs.events, limit, |_, name| name == "StopRecord").await;
    assert_eq!(stop.map(|(c, _)| c), Some(1), "终局照常停录（旧连接上）");
    let reconnected = next_matching(&mut obs.events, limit, |c, name| {
        c == 2 && name == FAKE_CONNECTED
    })
    .await;
    assert!(reconnected.is_some(), "停录之后按新设置重连");

    integration.stop();
    obs.server.abort();
}

/// 改设置的另一半（在录时推迟切换见 `changing_obs_settings_mid_game_defers_until_owned_recording_stops`）：
/// 本端没在录时改设置（这里只改密码）立即按新设置重连，不发任何录像请求。
#[tokio::test]
async fn changing_obs_settings_while_idle_reconnects_immediately() {
    let mut obs = fake_obs(false).await;
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let mut integration = ObsIntegration::default();
    let cfg = ObsConfig {
        enabled: true,
        url: format!("ws://127.0.0.1:{}", obs.port),
        password: String::new(),
        allow_remote: false,
    };
    integration.start(&cfg, &host).expect("起任务");
    let limit = Duration::from_secs(5);
    let first = next_matching(&mut obs.events, limit, |c, name| {
        c == 1 && name == FAKE_CONNECTED
    })
    .await;
    assert!(first.is_some(), "应连上");

    integration
        .start(
            &ObsConfig {
                password: "new".to_owned(),
                ..cfg.clone()
            },
            &host,
        )
        .expect("改设置不报错");
    let next = next_matching(&mut obs.events, Duration::from_secs(2), |c, name| {
        name == "StartRecord" || name == "StopRecord" || (c == 2 && name == FAKE_CONNECTED)
    })
    .await;
    assert_eq!(
        next,
        Some((2, FAKE_CONNECTED.to_owned())),
        "没在录：立即按新设置重连，且不碰录像"
    );
    assert!(!obs.recording.load(std::sync::atomic::Ordering::SeqCst));

    integration.stop();
    obs.server.abort();
}

/// 连不上而在退避中（生产退避下限 10 s）时改了地址，不等满这一轮，立即连新地址。
#[tokio::test]
async fn changing_obs_address_during_backoff_connects_immediately() {
    let mut obs = fake_obs(false).await;
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let mut integration = ObsIntegration::default();
    // 端口 1 上没有服务：连接立刻失败，任务进入 8.5–11.5 s 的退避
    let dead = ObsConfig {
        enabled: true,
        url: "ws://127.0.0.1:1".to_owned(),
        password: String::new(),
        allow_remote: false,
    };
    integration.start(&dead, &host).expect("起任务");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!integration.status().connected);

    integration
        .start(
            &ObsConfig {
                url: format!("ws://127.0.0.1:{}", obs.port),
                ..dead.clone()
            },
            &host,
        )
        .expect("改地址不报错");
    let connected = next_matching(&mut obs.events, Duration::from_secs(3), |c, name| {
        c == 1 && name == FAKE_CONNECTED
    })
    .await;
    assert!(connected.is_some(), "退避中改地址应立即连新地址");

    integration.stop();
    obs.server.abort();
}

#[test]
fn process_gate_is_windows_only() {
    use hm_domain::policy::Platform;
    assert!(!obs_process_allows_recording(Platform::Windows, false));
    assert!(obs_process_allows_recording(Platform::Windows, true));
    // 非 Windows 不拦
    assert!(obs_process_allows_recording(Platform::Other, false));
}

#[test]
fn effective_in_game_needs_all_three() {
    assert!(obs_effective_in_game(true, true, false));
    assert!(!obs_effective_in_game(false, true, false));
    assert!(!obs_effective_in_game(true, false, false));
    assert!(!obs_effective_in_game(true, true, true));
    assert!(obs_should_clear_awaiting_fresh(true, false));
    // 置闩 / 解闩 / 升级停录
    assert!(
        obs_awaiting_fresh_after_probe(false, true, false),
        "刚退出置闩"
    );
    assert!(!obs_awaiting_fresh_after_probe(false, false, false));
    assert!(!obs_awaiting_fresh_after_probe(false, true, true));
    assert!(
        obs_awaiting_fresh_after_probe(true, false, true),
        "重开不解闩"
    );
    let mut latch = true;
    assert!(settle_awaiting_fresh(&mut latch, true), "残留对局中：保持");
    assert!(
        !settle_awaiting_fresh(&mut latch, false),
        "不在对局中：解闩"
    );
    assert!(!latch);
    assert_eq!(
        obs_escalate_on_latch(ObsRecordAction::StopDelayed, true, false),
        ObsRecordAction::StopNow
    );
    assert_eq!(
        obs_escalate_on_latch(ObsRecordAction::None, true, true),
        ObsRecordAction::StopNow,
        "已排的延迟停录立刻执行"
    );
    assert_eq!(
        obs_escalate_on_latch(ObsRecordAction::None, true, false),
        ObsRecordAction::None
    );
    assert_eq!(
        obs_escalate_on_latch(ObsRecordAction::StopDelayed, false, true),
        ObsRecordAction::StopDelayed
    );
    assert!(!obs_should_clear_awaiting_fresh(true, true));
    assert!(!obs_should_clear_awaiting_fresh(false, false));
}

/// 录像的三条语义：开局开录、终局停录（有结果延后）、其余不动。
#[test]
fn record_transition_edges() {
    assert_eq!(
        obs_record_transition(false, true, false),
        ObsRecordAction::Start
    );
    assert_eq!(
        obs_record_transition(true, false, false),
        ObsRecordAction::StopNow
    );
    assert_eq!(
        obs_record_transition(true, false, true),
        ObsRecordAction::StopDelayed
    );
    assert_eq!(
        obs_record_transition(true, true, true),
        ObsRecordAction::None
    );
    assert_eq!(
        obs_record_transition(false, false, true),
        ObsRecordAction::None
    );
}

/// 上下沿以跨重连存活的 `last_in_game` 为基准；本次连接的第一拍另补
/// 「本端在录、此刻却不在对局中」的立即停（丢掉的延迟停录 / 发失败的 StopRecord）。
#[test]
fn tick_action_catches_up_edges_missed_while_disconnected() {
    let st = |owned, last_in_game| ObsTaskState {
        owned,
        last_in_game,
        pending_target: None,
    };
    // 断线前在对局中、重连时已终局：照样有下沿（有结果时延后 3 s）
    assert_eq!(
        obs_tick_action(&st(true, true), false, false, false, false, true),
        ObsRecordAction::StopNow
    );
    assert_eq!(
        obs_tick_action(&st(true, true), false, true, false, false, true),
        ObsRecordAction::StopDelayed
    );
    // 延迟停录随上一段连接丢了（下沿已落实）：第一拍补立即停
    assert_eq!(
        obs_tick_action(&st(true, false), false, false, false, false, true),
        ObsRecordAction::StopNow
    );
    // 不是第一拍不补：延迟停录还排着，交给 stop_at
    assert_eq!(
        obs_tick_action(&st(true, false), false, false, false, true, false),
        ObsRecordAction::None
    );
    // 不拥有录像：不停别人的
    assert_eq!(
        obs_tick_action(&st(false, false), false, false, false, false, true),
        ObsRecordAction::None
    );
    // 仍在对局中（WebSocket 只是抖了一下）：不动
    assert_eq!(
        obs_tick_action(&st(true, true), true, false, false, false, true),
        ObsRecordAction::None
    );
    // 断线期间开局：重连后补开录
    assert_eq!(
        obs_tick_action(&st(false, false), true, false, false, false, true),
        ObsRecordAction::Start
    );
    // 闩生效：延迟停录照旧升级为立即停
    assert_eq!(
        obs_tick_action(&st(true, true), false, true, true, false, false),
        ObsRecordAction::StopNow
    );
}

/// 断线重连要按实况收敛所有权，而不是一律清零——否则我们自己开的录像
/// 在重连后第一拍会被误判成「他人录像」，终局也不会再发 `StopRecord`。
#[test]
fn reconnect_keeps_ownership_when_still_recording() {
    // 断线前是我们开的、重连后 OBS 还在录：仍然是我们的，不提示「他人录像」
    assert_eq!(reconcile_after_reconnect(true, true), (true, false));
}

#[test]
fn reconnect_drops_ownership_when_recording_already_stopped() {
    // 断线前是我们开的，重连时录像已经停了（对端 / 用户手动停掉）：所有权作废
    assert_eq!(reconcile_after_reconnect(true, false), (false, false));
}

#[test]
fn reconnect_flags_foreign_recording_when_never_owned() {
    // 断线前不是我们的，重连后发现在录：维持原判，提示他人录像、不认领
    assert_eq!(reconcile_after_reconnect(false, true), (false, true));
}

#[test]
fn reconnect_stays_idle_when_nothing_recording() {
    assert_eq!(reconcile_after_reconnect(false, false), (false, false));
}

#[test]
fn config_from_settings_matches_ts() {
    let mut s = AppSettings::default();
    assert_eq!(
        ObsConfig::from_settings(&s),
        ObsConfig {
            enabled: false,
            url: "ws://127.0.0.1:4455".to_owned(),
            password: String::new(),
            allow_remote: false,
        }
    );
    s.obs_enabled = true;
    s.obs_url = "  ws://127.0.0.1:4466  ".to_owned();
    s.obs_password = "pw".to_owned();
    s.obs_allow_remote = true;
    let cfg = ObsConfig::from_settings(&s);
    assert_eq!(cfg.url, "ws://127.0.0.1:4466");
    assert!(cfg.enabled && cfg.allow_remote);
    assert_eq!(cfg.password, "pw");
    // 空 URL 回落出厂默认 `ws://127.0.0.1:4455`
    s.obs_url = "   ".to_owned();
    assert_eq!(ObsConfig::from_settings(&s).url, "ws://127.0.0.1:4455");
}

/// 非本机地址且未 opt-in → 拒连 + `remoteBlocked`。
#[tokio::test]
async fn remote_url_is_blocked_without_opt_in() {
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let mut obs = ObsIntegration::default();
    let cfg = ObsConfig {
        enabled: true,
        url: "ws://192.168.1.4:4455".to_owned(),
        password: "pw".to_owned(),
        allow_remote: false,
    };
    let err = obs.start(&cfg, &host).expect_err("非本机必须拒连");
    assert!(matches!(err, IntegrationError::ObsRemoteBlocked(u) if u == cfg.url));
    let st = obs.status();
    assert!(st.remote_blocked, "状态页要能提示为什么没连上");
    assert!(!st.connected);
    // 显式 opt-in 之后不再拒（连不连得上是另一回事，这里只看没被本地策略挡住）
    let opted = ObsConfig {
        allow_remote: true,
        ..cfg
    };
    obs.start(&opted, &host).expect("opt-in 后放行");
    assert!(!obs.status().remote_blocked);
    obs.stop();
}

/// 关掉开关 → 不连；地址不合法 → `ObsBadUrl`。
#[tokio::test]
async fn disabled_and_bad_url() {
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let mut obs = ObsIntegration::default();
    obs.start(
        &ObsConfig {
            enabled: false,
            url: "ws://127.0.0.1:4455".to_owned(),
            ..ObsConfig::default()
        },
        &host,
    )
    .expect("关掉开关不算错");
    assert_eq!(obs.status(), ObsStatus::default());

    let err = obs
        .start(
            &ObsConfig {
                enabled: true,
                url: "127.0.0.1:4455".to_owned(),
                allow_remote: true,
                ..ObsConfig::default()
            },
            &host,
        )
        .expect_err("缺协议头");
    assert!(matches!(err, IntegrationError::ObsBadUrl(_)));
}

/// 本机没有 OBS 时：任务起得来、状态保持未连接、`stop_and_settle` 能收尾不卡死。
#[tokio::test]
async fn survives_absent_obs_and_stops_cleanly() {
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
    let mut obs = ObsIntegration::default();
    // 端口 1 上不会有 obs-websocket，连接会立刻失败并进入退避
    obs.start(
        &ObsConfig {
            enabled: true,
            url: "ws://127.0.0.1:1".to_owned(),
            password: String::new(),
            allow_remote: false,
        },
        &host,
    )
    .expect("起任务");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let st = obs.status();
    assert!(!st.connected);
    assert!(!st.remote_blocked);
    assert_eq!(st.auth_error, None, "连不上不等于认证失败");
    // 重复 stop 不抛
    obs.stop_and_settle(Duration::from_millis(500)).await;
    obs.stop();
    assert_eq!(obs.status(), ObsStatus::default());
}

/// 常量口径守卫：退避、握手、停录延迟、退出收尾与事件订阅的取值。
#[test]
fn constants_match_ts() {
    assert_eq!(OBS_RECONNECT_MIN_MS, 10_000);
    assert_eq!(OBS_RECONNECT_MAX_MS, 60_000);
    assert_eq!(OBS_HANDSHAKE_TIMEOUT_MS, 15_000);
    assert_eq!(OBS_STOP_DELAY_MS, 3_000);
    assert_eq!(OBS_SETTLE_QUIT_MS, 5_500);
    assert_eq!(OBS_EVENT_SUBSCRIPTIONS, 0);
    // 请求应答超时：退出收尾的等待正是它 + 500 ms
    assert_eq!(OBS_REQUEST_TIMEOUT_MS, 5_000);
    assert_eq!(OBS_SETTLE_QUIT_MS, OBS_REQUEST_TIMEOUT_MS + 500);
}
