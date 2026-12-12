use std::sync::mpsc;
use std::time::Duration;

use iced::Executor;

use super::SharedTokioExecutor;

#[test]
fn shared_tokio_executor_runs_block_on_spawn_and_enter_on_shared_runtime() {
    let executor = SharedTokioExecutor::new().expect("SharedTokioExecutor::new must succeed");

    // `enter` must install the Tokio reactor context so Tokio timers/channels can be constructed.
    let timer_created = executor.enter(|| {
        let _interval = tokio::time::interval(Duration::from_millis(10));
        true
    });
    assert!(timer_created);

    // `block_on` must drive an async future to completion.
    let value = executor.block_on(async { 40usize + 2 });
    assert_eq!(value, 42);

    // `spawn` must execute background futures on the shared runtime.
    let (tx, rx) = mpsc::channel();
    executor.spawn(async move {
        let _ = tx.send("spawned-on-shared-runtime");
    });
    let received = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("spawned future should complete promptly");
    assert_eq!(received, "spawned-on-shared-runtime");
}
