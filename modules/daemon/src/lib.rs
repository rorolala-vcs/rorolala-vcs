#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
// The `pub(crate)` items are the plumbing between this crate's own modules. `action` and
// `namespaces` are re-exported with `pub use` below, so a `pub` item there would leave the crate.
// The lint reads the private modules as making `pub` and `pub(crate)` one visibility; those
// re-exports are what makes them differ.
#![allow(clippy::redundant_pub_crate)]

use std::{path::Path, pin::Pin};

use rorolala_utils_cli_theme::err_line;
use rorolala_utils_lazyffi::lazyffi;
use tokio::sync::watch;

use crate::begin::DaemonInput;

mod action;
mod begin;
pub mod exit;
mod namespaces;
mod preference;
mod transport;
mod wire;

pub use action::*;
pub use exit::*;
pub use namespaces::*;
pub use preference::*;

/// Entry logic for the Rorolala Daemon, driven by a Tokio multi-threaded
/// runtime.
///
/// The daemon serves the Vaults registered under `registry`, on `port`. It belongs to the
/// machine rather than to a directory, so neither the working directory nor any one Vault is
/// part of what starts it. The machine's preferences are read as it starts, and the default
/// Vault is made when they allow it.
///
/// This function builds a new multi-threaded Tokio runtime with all features
/// enabled ([`tokio::runtime::Builder::enable_all`]) and then blocks the
/// calling thread on [`daemon_begin_async`] using
/// [`tokio::runtime::Runtime::block_on`].
///
/// # Panics
///
/// Panics if the multi-threaded Tokio runtime fails to build.
///
/// # FFI
///
/// `daemon_begin_async` is not supported for use on the FFI side; only the
/// blocking (block-on) mode is supported. `registry` is a UTF-8 path the
/// caller keeps; `port` is the port to listen on, and the daemon binds every
/// address on it.
#[lazyffi(export = rola_daemon_begin)]
#[must_use]
pub fn daemon_begin(registry: &Path, port: u16) -> DaemonExit {
    // UNWRAP: `daemon_begin` is the FFI-facing entry, and it answers with `DaemonExit` rather
    // than a `Result`: there is no exit code for a runtime that will not build, so the failure is
    // one it has no shape to report. What `build()` reads is this process itself, its threads and
    // its I/O driver, and a daemon without a runtime has nothing to serve.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to build the runtime")
        .block_on(daemon_begin_async(registry, port))
}

/// Asynchronous entry point for the Rorolala Daemon, driven by the Tokio
/// runtime.
///
/// Unlike [`daemon_begin`], which builds a multi-threaded Tokio runtime and
/// blocks the calling thread, this function is an `async` entry point meant to
/// be awaited from within an existing Tokio runtime. This makes it suitable for
/// embedding the daemon's logic into an application that already manages its
/// own async executor.
///
/// The daemon's own identity is resolved as it starts, before anything is
/// served: a daemon that cannot prove itself cannot serve at all. The machine's
/// preferences are read as well, and the default Vault is made when they allow
/// it, since an entry that names no switch allows what a machine that has said
/// nothing allows.
///
/// # Standard Out
///
/// On error, error logs are written to `stderr`.
///
/// # Note
///
/// This function is intended for asynchronous use and is not exposed over the
/// FFI boundary on its own; use [`daemon_begin`] for blocking/FFI callers.
pub async fn daemon_begin_async(registry: &Path, port: u16) -> DaemonExit {
    daemon_begin_with_async(registry, port, None, true).await
}

/// As [`daemon_begin_async`], with the run's own bound on how much the daemon carries at once and
/// its own say about creating the default Vault.
///
/// `max_concurrency` is what `--concurrency` named, or `None` to keep the number a machine-wide
/// daemon serves with. `auto_creation` is whether the default Vault may be made when it is not
/// there, which `--disable-auto-creation` turns off.
///
/// # Standard Out
///
/// On error, error logs are written to `stderr`.
pub async fn daemon_begin_with_async(
    registry: &Path,
    port: u16,
    max_concurrency: Option<u16>,
    auto_creation: bool,
) -> DaemonExit {
    let cancel = init_close_channel();

    let mut daemon = Box::pin(crate::begin::daemon(DaemonInput {
        registry,
        port,
        max_concurrency,
        auto_creation,
        signal: cancel.get_rx(),
    }));
    let mut cancel = Box::pin(cancel.future);

    // Whichever comes first ends the wait. A daemon that could not start stops the run rather than
    // sitting on a signal nobody will send it, and a cancellation is waited for so what is in flight
    // is ended rather than dropped in the middle of a write.
    tokio::select! {
        exit = &mut daemon => exit,
        () = &mut cancel => daemon.await,
    }
}

/// As [`daemon_begin`], with the run's own bound on how much the daemon carries at once and its own
/// say about creating the default Vault.
///
/// `max_concurrency` is what `--concurrency` named, or `None` to keep the number a machine-wide
/// daemon serves with. `auto_creation` is whether the default Vault may be made when it is not
/// there, which `--disable-auto-creation` turns off.
///
/// # Panics
///
/// Panics if the multi-threaded Tokio runtime fails to build.
#[must_use]
pub fn daemon_begin_with(
    registry: &Path,
    port: u16,
    max_concurrency: Option<u16>,
    auto_creation: bool,
) -> DaemonExit {
    // UNWRAP: `daemon_begin_with` is the entry `--concurrency` reaches, and it answers with
    // `DaemonExit` rather than a `Result`: there is no exit code for a runtime that will not
    // build, so the failure is one it has no shape to report. What `build()` reads is this process
    // itself, its threads and its I/O driver, and a daemon without a runtime has nothing to serve.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to build the runtime")
        .block_on(daemon_begin_with_async(
            registry,
            port,
            max_concurrency,
            auto_creation,
        ))
}

/// Serves one connection over this process's standard streams, and stops when it ends.
///
/// It is what a daemon behind an SSH session is: the far side runs `rola-daemon serve <path>`,
/// and the two standard streams of that process are the connection, no port is bound and
/// nothing is listened on. The process serves one connection and ends, so what a caller pays for
/// is one session per action.
///
/// `path` is the root of the Vault to serve, on the far side's filesystem. `max_concurrency` is
/// what a run named with `--concurrency`, which bounds what this one transfer carries: there is no
/// second connection here for it to be shared across.
///
/// This function builds a new multi-threaded Tokio runtime and blocks the calling thread on
/// [`daemon_serve_vault_async`].
///
/// # Panics
///
/// Panics if the multi-threaded Tokio runtime fails to build.
///
/// # Standard Error
///
/// Everything the session has to say goes there, never to the standard output: that stream is the
/// protocol, and a word written to it is a word the caller reads as part of an answer.
#[must_use]
pub fn daemon_serve_vault(path: &Path, max_concurrency: Option<u16>) -> DaemonExit {
    // UNWRAP: this is the entry a program's `serve` command reaches, and it answers with
    // `DaemonExit` rather than a `Result`: there is no exit code for a runtime that will not build,
    // so the failure is one it has no shape to report. What `build()` reads is this process itself
    //, its threads and its I/O driver, and a session without a runtime has nothing to serve.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to build the runtime")
        .block_on(daemon_serve_vault_async(path, max_concurrency))
}

/// As [`daemon_serve_vault`], awaited from a runtime that is already running.
///
/// # Standard Error
///
/// Everything the session has to say goes there; the standard output is the protocol.
pub async fn daemon_serve_vault_async(path: &Path, max_concurrency: Option<u16>) -> DaemonExit {
    crate::begin::serve_vault(path, max_concurrency).await
}

/// A cancellation context that bundles the signalling channel together with
/// the future responsible for listening to the ctrl-c signal.
///
/// The channel is a *watch*, not a queue: cancellation is one event that every
/// observer should see, so a receiver clones rather than takes, and the last
/// value sent is the one that stands.
struct Cancellation {
    /// Receiver half of the cancellation channel, used to observe cancellation
    /// requests.
    rx: watch::Receiver<bool>,
    /// Boxed future that listens for the ctrl-c signal and sends a
    /// cancellation notification through the channel.
    future: Pin<Box<dyn Future<Output = ()> + 'static + Send + Sync>>,
}

/// A cancellation signal that only exposes the receiving half of the
/// cancellation channel.
///
/// This type is used by tasks that need to observe cancellation requests
/// without being able to signal cancellation themselves. It is cheap to clone,
/// so every task the daemon spawns can watch the same signal.
#[derive(Clone)]
struct CancelSignal {
    /// Receiver half of the cancellation channel, used to observe cancellation
    /// requests.
    rx: watch::Receiver<bool>,
}

impl Cancellation {
    /// Returns the receiving half of the cancellation channel, wrapping it in a
    /// [`CancelSignal`].
    ///
    /// Clones the receiver and wraps it in a [`CancelSignal`], allowing additional
    /// observers of the cancellation channel without taking it away from `self`.
    fn get_rx(&self) -> CancelSignal {
        CancelSignal {
            rx: self.rx.clone(),
        }
    }
}

/// Initializes the cancellation channel and the ctrl-c listener future.
///
/// Creates a Tokio *watch* channel used to signal cancellation, keeps the receiving
/// half, and boxes a future that waits for the `ctrl-c` signal and then sends `true`
/// through the channel.
///
/// # Standard Error
///
/// Writes an error log to `stderr` if listening for the ctrl-c signal fails.
fn init_close_channel() -> Cancellation {
    let (tx, rx) = watch::channel(false);

    let future = Box::pin(async move {
        if tokio::signal::ctrl_c().await.is_err() {
            eprintln!("{}", err_line!("Failed to listen for ctrl-c signal."));
            return;
        }
        // A send fails only when nothing is listening any more, in which case
        // there is nobody left to cancel.
        let _ = tx.send(true);
    });

    Cancellation { rx, future }
}

/// Setup the crate's tests share: a directory of its own, a runtime, a handshaked pair of
/// channels, and a member named by a key file.
///
/// The exchange tests of the actions all need the same four things, and a session is worth
/// building the same way every time: two identities, one duplex, one handshake each side.
#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ed25519_dalek::SigningKey as Ed25519SigningKey;
    use ed25519_dalek::pkcs8::EncodePublicKey as _;
    use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
    use rorolala_auth::{
        KeyAlgorithm, KeyLocateRule, Member, SecureStream, SigningKey, find_member,
    };
    use rorolala_protocol::{Channel, Socket};

    /// A directory of its own, emptied first so a rerun starts clean.
    pub(crate) fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rola-cov-daemon-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// A current-thread runtime, which is what the exchanges here need and nothing more.
    pub(crate) fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// Two ends of one handshaked session: the Workspace side first, the Vault side second.
    pub(crate) fn session() -> (Channel, Channel) {
        run(async {
            let server = SigningKey::from_bytes(KeyAlgorithm::Ed25519, [1; 32]).expect("a key");
            let expected = server.public_key();
            let client = SigningKey::from_bytes(KeyAlgorithm::Ed25519, [2; 32]).expect("a key");
            let (client_io, server_io) = tokio::io::duplex(64 * 1024);
            let client_io: Box<dyn Socket> = Box::new(client_io);
            let server_io: Box<dyn Socket> = Box::new(server_io);

            let (client, server) = tokio::join!(
                SecureStream::connect(client_io, &client, &expected),
                SecureStream::accept(server_io, &server),
            );

            (
                client.expect("the client handshakes"),
                server.expect("the server handshakes"),
            )
        })
    }

    /// The member `name`, whose public key is written at `dir` under that name.
    ///
    /// A member is its key file, so a test that needs a named one writes the key where a search
    /// finds it rather than naming a member directly.
    pub(crate) fn member(dir: &Path, name: &str) -> Member {
        let signing = Ed25519SigningKey::from_bytes(&[9; 32]);
        let pem = signing
            .verifying_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(format!("{name}.pub")), pem).unwrap();

        find_member(
            name,
            &[dir.to_path_buf()],
            &KeyLocateRule {
                find_global: false,
                find_local: true,
                find_user: false,
                find_env: false,
            },
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{
        daemon_begin_with_async, daemon_serve_vault, daemon_serve_vault_async, init_close_channel,
    };

    fn missing(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "rola-daemon-{}-{label}-{}",
            std::process::id(),
            label
        ))
    }

    #[test]
    fn a_session_without_a_vault_stops_before_serving() {
        let path = missing("no-vault");

        let exit = daemon_serve_vault(&path, None);

        assert!(exit.code() > 0);
    }

    #[tokio::test]
    async fn a_session_without_a_vault_awaited_stops_before_serving() {
        let path = missing("no-vault-async");

        let exit = daemon_serve_vault_async(&path, None).await;

        assert!(exit.code() > 0);
    }

    #[test]
    fn a_cancellation_hands_out_a_signal_that_is_not_set() {
        let cancellation = init_close_channel();
        let signal = cancellation.get_rx();

        assert!(!*signal.rx.borrow());
    }

    /// Starting a daemon reaches the point where it serves and waits for a cancellation, so what
    /// is checked is that it starts rather than fails: the wait is cut short here because the
    /// console signal is not something a test can send. A machine that cannot prove itself has no
    /// daemon to wait for, and the entry stops rather than sitting on a signal nobody will send.
    #[tokio::test]
    async fn a_started_daemon_waits_for_a_cancellation() {
        let registry = missing("registry");

        let started = tokio::time::timeout(Duration::from_millis(800), async {
            daemon_begin_with_async(&registry, 0, None, false).await
        })
        .await;

        match started {
            Err(_) => {}
            Ok(exit) => assert_eq!(
                exit.code(),
                super::exit::NO_IDENTITY,
                "a daemon with no identity stops rather than waits"
            ),
        }
    }
}
