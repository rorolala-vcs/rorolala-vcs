//! The listener the read-only web view runs behind.

use std::{
    fmt, fs, io,
    net::TcpListener,
    path::PathBuf,
    sync::Arc,
    thread::{self, JoinHandle},
};

use rorolala_daemon::Preference;
use tokio::sync::oneshot;

use crate::{
    web::{routes, state::WebState, text::WebText},
    web_options::WebOptions,
};

/// A web view that is running, or `None` when the run did not ask for one.
pub struct WebServer {
    /// Sends the stop signal the listener waits for.
    shutdown: Option<oneshot::Sender<()>>,
    /// The thread the listener runs on.
    join: Option<JoinHandle<()>>,
}

impl WebServer {
    /// Starts the web view `options` asks for.
    ///
    /// The listener is bound before the thread starts, so a port another program holds is
    /// reported to the run rather than lost in a thread nobody reads.
    ///
    /// # Errors
    ///
    /// Returns [`WebStartError`] when the port cannot be bound, the listener cannot be made
    /// non-blocking, or the thread cannot be started.
    pub fn start(
        options: WebOptions,
        registry: PathBuf,
        preference: Preference,
    ) -> Result<Option<Self>, WebStartError> {
        if !options.enabled {
            return Ok(None);
        }

        let port = options.port;
        let override_css = match &options.override_css {
            Some(path) => Some(Arc::<str>::from(fs::read_to_string(path).map_err(
                |source| WebStartError::Css {
                    path: path.clone(),
                    source,
                },
            )?)),
            None => None,
        };

        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|source| WebStartError::Port { port, source })?;
        listener
            .set_nonblocking(true)
            .map_err(WebStartError::Listener)?;

        let (shutdown, stopped) = oneshot::channel();
        let state = WebState {
            registry,
            preference,
            options,
            override_css,
            text: WebText::load(),
        };

        eprintln!(
            "The web view serves {} at http://127.0.0.1:{port}/",
            state.options.style.name()
        );
        if let Some(path) = &state.options.override_css {
            eprintln!(
                "The web view serves {} as the style override.",
                path.display()
            );
        }

        let join = thread::Builder::new()
            .name("rola-daemon-web".to_owned())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        eprintln!("The web view could not build its runtime: {error}");
                        return;
                    }
                };

                runtime.block_on(async move {
                    let listener = match tokio::net::TcpListener::from_std(listener) {
                        Ok(listener) => listener,
                        Err(error) => {
                            eprintln!("The web view could not take its listener: {error}");
                            return;
                        }
                    };
                    let app = routes::router(state);

                    if let Err(error) = axum::serve(listener, app)
                        .with_graceful_shutdown(async {
                            let _ = stopped.await;
                        })
                        .await
                    {
                        eprintln!("The web view stopped: {error}");
                    }
                });
            })
            .map_err(WebStartError::Thread)?;

        Ok(Some(Self {
            shutdown: Some(shutdown),
            join: Some(join),
        }))
    }
}

impl Drop for WebServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Why the web view could not start.
#[derive(Debug)]
pub enum WebStartError {
    /// The port is already held.
    Port {
        /// The port the run asked for.
        port: u16,
        /// What the bind said.
        source: io::Error,
    },
    /// The listener could not be made non-blocking.
    Listener(io::Error),
    /// The extra CSS file could not be read.
    Css {
        /// The file the run named.
        path: PathBuf,
        /// What the read said.
        source: io::Error,
    },
    /// The listener thread could not be started.
    Thread(io::Error),
}

impl fmt::Display for WebStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Port { port, source } => {
                write!(
                    formatter,
                    "the web port {port} could not be bound: {source}"
                )
            }
            Self::Listener(error) => {
                write!(formatter, "the web listener could not be readied: {error}")
            }
            Self::Css { path, source } => {
                write!(
                    formatter,
                    "the CSS file {} could not be read: {source}",
                    path.display()
                )
            }
            Self::Thread(error) => {
                write!(formatter, "the web thread could not be started: {error}")
            }
        }
    }
}

impl std::error::Error for WebStartError {}
