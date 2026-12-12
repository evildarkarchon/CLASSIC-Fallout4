use tempfile::TempDir;

use super::*;

#[test]
fn single_instance_lock_blocks_duplicate_and_releases_on_drop() {
    let temp = TempDir::new().expect("temp dir should be created");
    let lock_path = temp.path().join(INSTANCE_LOCK_FILENAME);

    let first = acquire_at(&lock_path).expect("first acquisition should succeed");
    let guard = match first {
        AcquireOutcome::Primary(guard) => guard,
        AcquireOutcome::AlreadyRunning { .. } => panic!("first acquisition must be Primary"),
    };
    assert_eq!(guard.lock_path(), lock_path.as_path());
    assert!(
        guard
            .pipe_name()
            .starts_with(r"\\.\pipe\classic-iced-focus-")
    );

    // Second attempt while first guard is held must report AlreadyRunning with the same pipe name.
    let second = acquire_at(&lock_path).expect("second acquisition should not error");
    match second {
        AcquireOutcome::Primary(_) => panic!("second acquisition must not steal the lock"),
        AcquireOutcome::AlreadyRunning {
            lock_path: observed_path,
            pipe_name,
        } => {
            assert_eq!(observed_path, lock_path);
            assert_eq!(pipe_name, guard.pipe_name());
        }
    }

    // Dropping the guard must automatically release the OS lock.
    drop(guard);

    let third = acquire_at(&lock_path).expect("acquisition after drop should succeed");
    assert!(
        matches!(third, AcquireOutcome::Primary(_)),
        "lock must be acquirable again once the first guard drops"
    );
}

#[test]
fn pipe_name_is_deterministic_and_isolated_per_lock_path() {
    let a = pipe_name_for_lock_path(Path::new(
        r"C:\Users\Alice\AppData\Local\classic\classic-iced\data\classic-iced.instance.lock",
    ));
    let a_again = pipe_name_for_lock_path(Path::new(
        r"C:\Users\Alice\AppData\Local\classic\classic-iced\data\classic-iced.instance.lock",
    ));
    let b = pipe_name_for_lock_path(Path::new(
        r"C:\Users\Bob\AppData\Local\classic\classic-iced\data\classic-iced.instance.lock",
    ));

    assert_eq!(a, a_again);
    assert_ne!(a, b);
    assert!(a.starts_with(r"\\.\pipe\classic-iced-focus-"));
}

#[cfg(windows)]
#[test]
fn windows_named_pipe_client_signals_primary_listener() {
    use std::time::Duration;
    use tokio::io::AsyncReadExt as _;
    use tokio::net::windows::named_pipe::ServerOptions;

    let temp = TempDir::new().expect("temp dir should be created");
    let lock_path = temp.path().join(INSTANCE_LOCK_FILENAME);
    let pipe_name = pipe_name_for_lock_path(&lock_path);

    let rt = classic_shared_core::get_runtime();
    let server = rt.block_on(async {
        ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("named pipe server should bind")
    });

    let pipe_for_client = pipe_name.clone();
    let client_handle = std::thread::spawn(move || signal_primary_focus(&pipe_for_client));

    let received = rt.block_on(async move {
        tokio::time::timeout(Duration::from_secs(3), async move {
            let mut server = server;
            server.connect().await.expect("client should connect");
            let mut buf = [0u8; 32];
            let n = server
                .read(&mut buf)
                .await
                .expect("server should read payload");
            String::from_utf8_lossy(&buf[..n]).trim().to_string()
        })
        .await
        .expect("named-pipe handshake must not time out")
    });

    client_handle
        .join()
        .expect("client thread must not panic")
        .expect("signal_primary_focus must succeed");

    assert_eq!(received, "FOCUS");
}
