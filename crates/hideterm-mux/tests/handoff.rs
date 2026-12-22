//! Hands commands to a listener on a socket of its own, as `hideterm -e`
//! does to the app.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use hideterm_mux::{OpenRequest, hand_over, listen};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerOptions, Name, Stream};

/// Removes a test's sockets when the test, and so its thread, ends: the
/// threads that listen on them never do.
#[cfg(unix)]
struct Sockets(Vec<std::path::PathBuf>);

#[cfg(unix)]
impl Drop for Sockets {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(unix)]
thread_local! {
    static SOCKETS: std::cell::RefCell<Sockets> = const { std::cell::RefCell::new(Sockets(Vec::new())) };
}

fn socket(tag: &str) -> Name<'static> {
    let unique = format!("hideterm-handoff-{tag}-{}", std::process::id());
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        let path = std::env::temp_dir().join(format!("{unique}.sock"));
        SOCKETS.with_borrow_mut(|sockets| sockets.0.push(path.clone()));
        path.into_os_string()
            .to_fs_name::<GenericFilePath>()
            .unwrap()
            .into_owned()
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        unique
            .to_ns_name::<GenericNamespaced>()
            .unwrap()
            .into_owned()
    }
}

fn request() -> OpenRequest {
    OpenRequest {
        command: ["docker", "exec", "-e", "A=\"1\n2\"", "", "ação"]
            .map(String::from)
            .to_vec(),
        directory: Some(std::env::temp_dir()),
    }
}

#[test]
fn a_command_arrives_as_it_was_sent_and_once() {
    let name = socket("arrives");
    let (tx, rx) = mpsc::channel();
    let take = move |request| tx.send(request).is_ok();
    listen(name.clone(), take).unwrap();
    // Someone who connects and says nothing holds nobody up.
    let _silent = Stream::connect(name.borrow()).unwrap();
    assert!(hand_over(name.clone(), &request()));
    let arrived = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(arrived, request());
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    // A second app leaves the commands to the first.
    listen(name.clone(), |_| panic!("not this one's turn")).unwrap();
    assert!(hand_over(name, &request()));
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), request());
}

#[test]
fn an_app_takes_over_from_the_one_that_quit() {
    let name = socket("turns");
    let old = ListenerOptions::new()
        .name(name.clone())
        .create_sync()
        .unwrap();
    listen(name.clone(), |_| true).unwrap();
    // Quits: the listener goes, and the connections with it.
    drop(old.accept().unwrap());
    drop(old);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !hand_over(name.clone(), &request()) {
        assert!(Instant::now() < deadline, "nobody took over");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_command_nobody_takes_is_the_senders_to_run() {
    assert!(!hand_over(socket("nobody"), &request()));
    let name = socket("refused");
    listen(name.clone(), |_| false).unwrap();
    assert!(!hand_over(name, &request()));
}
