//! 退出故障回归：后续清理、只运行一次、日志顺序与异步退出请求。

use std::io::Write;
use std::sync::{Arc, Mutex};

use super::{settle_then_exit, shutdown_steps, ShutdownEffects};
use crate::context::RuntimeFlags;
use crate::shutdown_stage::ShutdownStage as Stage;

const STEPS: [Stage; 6] = [
    Stage::Checkpoint,
    Stage::Integrations,
    Stage::Panels,
    Stage::Hotkeys,
    Stage::Tray,
    Stage::CloseLogger,
];

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Capture {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[derive(Default)]
struct Faults {
    runtime: RuntimeFlags,
    panic_on: Vec<Stage>,
    calls: Mutex<Vec<Stage>>,
    log: Capture,
    log_before_close: Mutex<String>,
}

impl Faults {
    fn hit(&self, stage: Stage) {
        assert_eq!(self.runtime.shutdown_stage(), stage);
        self.calls.lock().unwrap().push(stage);
        assert!(!self.panic_on.contains(&stage), "injected {stage:?} panic");
    }

    fn run(&self) {
        let writer = self.log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(move || writer.clone())
            .finish();
        // 全进程只登记一个分发器时，tracing-core 按「首次命中调用点的那个线程」的默认分发器算兴趣并全局
        // 缓存；并行的用例在没装订阅器的线程上先走到退出路径，就会把这些调用点缓存成「永不」，本线程丢行。
        // 多登记一个空分发器，兴趣改按全部已登记分发器合算，每条事件再按本线程自己的订阅器判定。
        let _second_dispatch = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::subscriber::with_default(subscriber, || shutdown_steps(self));
    }
}

impl ShutdownEffects for Faults {
    fn claim_shutdown(&self) -> bool {
        self.runtime.claim_shutdown()
    }
    fn checkpoint_state(&self) {
        self.hit(Stage::Checkpoint);
    }
    fn stop_integrations(&self) {
        self.hit(Stage::Integrations);
    }
    fn destroy_extra_windows(&self) {
        self.hit(Stage::Panels);
    }
    fn unregister_hotkeys(&self) {
        self.hit(Stage::Hotkeys);
    }
    fn destroy_tray(&self) {
        self.hit(Stage::Tray);
    }
    fn close_logger(&self) {
        *self.log_before_close.lock().unwrap() = self.log.text();
        self.hit(Stage::CloseLogger);
    }
    fn note_stage(&self, stage: Stage) {
        self.runtime.note_shutdown_stage(stage);
    }
}

#[test]
fn each_shutdown_panic_still_attempts_later_steps_and_closes_the_once_gate() {
    for stage in STEPS {
        let fx = Faults {
            panic_on: vec![stage],
            ..Faults::default()
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fx.run()));
        assert!(result.is_ok(), "{stage:?} must not escape cleanup");
        assert_eq!(*fx.calls.lock().unwrap(), STEPS);
        assert_eq!(fx.runtime.shutdown_stage(), Stage::Done);
        let log = fx.log.text();
        assert!(log.contains(stage.name()) && log.contains("panic"), "{log}");
        if stage != Stage::CloseLogger {
            assert!(fx
                .log_before_close
                .lock()
                .unwrap()
                .contains("panic_steps=1"));
        }
        fx.run();
        assert_eq!(
            *fx.calls.lock().unwrap(),
            STEPS,
            "never repeat partial teardown"
        );
    }
}

#[test]
fn multiple_shutdown_failures_are_reported_before_the_logger_closes() {
    let fx = Faults {
        panic_on: vec![Stage::Checkpoint, Stage::Panels, Stage::Hotkeys],
        ..Faults::default()
    };
    fx.run();
    assert_eq!(*fx.calls.lock().unwrap(), STEPS);
    let log = fx.log_before_close.lock().unwrap();
    for stage in &fx.panic_on {
        assert!(log.contains(&format!("injected {stage:?} panic")), "{log}");
    }
    assert!(log.contains("panic_steps=3"), "{log}");
    assert!(
        !log.contains("清理完成"),
        "failed cleanup must not claim success: {log}"
    );
}

#[tokio::test]
async fn obs_settle_panic_still_cleans_up_and_preserves_the_exit_code() {
    for code in [None, Some(23)] {
        let calls = Mutex::new(Vec::new());
        let result = crate::supervise::CatchUnwind::new(settle_then_exit(
            code,
            async {
                calls.lock().unwrap().push("settle".to_owned());
                tokio::task::yield_now().await;
                panic!("injected OBS settle panic");
            },
            || calls.lock().unwrap().push("cleanup".to_owned()),
            |value| calls.lock().unwrap().push(format!("exit:{value}")),
        ))
        .await;
        assert!(
            result.is_ok(),
            "settle failure must not strand the prevented exit"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "settle".to_owned(),
                "cleanup".to_owned(),
                format!("exit:{}", code.unwrap_or(0))
            ]
        );
    }
}

#[tokio::test]
async fn unexpected_cleanup_panic_after_obs_still_requests_exit() {
    let calls = Mutex::new(Vec::new());
    let result = crate::supervise::CatchUnwind::new(settle_then_exit(
        Some(17),
        async {
            calls.lock().unwrap().push("settle");
        },
        || {
            calls.lock().unwrap().push("cleanup");
            panic!("injected cleanup panic");
        },
        |code| {
            assert_eq!(code, 17);
            calls.lock().unwrap().push("exit");
        },
    ))
    .await;
    assert!(result.is_ok());
    assert_eq!(*calls.lock().unwrap(), ["settle", "cleanup", "exit"]);
}

#[tokio::test]
async fn ordinary_obs_completion_keeps_cleanup_and_exit_order() {
    for code in [None, Some(-2)] {
        let calls = Mutex::new(Vec::new());
        settle_then_exit(
            code,
            async {
                calls.lock().unwrap().push("settle");
            },
            || calls.lock().unwrap().push("cleanup"),
            |actual| {
                assert_eq!(actual, code.unwrap_or(0));
                calls.lock().unwrap().push("exit");
            },
        )
        .await;
        assert_eq!(*calls.lock().unwrap(), ["settle", "cleanup", "exit"]);
    }
}

#[tokio::test]
async fn pending_obs_settle_is_awaited_before_cleanup_and_exit() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let task_calls = Arc::clone(&calls);
    let (started, entered) = tokio::sync::oneshot::channel();
    let (release, gate) = tokio::sync::oneshot::channel();
    let shutdown = async move {
        settle_then_exit(
            None,
            async {
                task_calls.lock().unwrap().push("settle");
                started.send(()).unwrap();
                gate.await.unwrap();
            },
            || task_calls.lock().unwrap().push("cleanup"),
            |_| task_calls.lock().unwrap().push("exit"),
        )
        .await;
    };
    let control = async {
        entered.await.unwrap();
        assert_eq!(*calls.lock().unwrap(), ["settle"]);
        release.send(()).unwrap();
    };
    tokio::join!(shutdown, control);
    assert_eq!(*calls.lock().unwrap(), ["settle", "cleanup", "exit"]);
}
