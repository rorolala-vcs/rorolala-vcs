//! The daemon this program is: serve every namespace registered for the user, until stopped.
//!
//! It has no command node of its own. A run that names nothing has asked for the daemon, so the
//! fallback turns an empty run into this state; a run that names something else is a mistake and
//! says so.

// The framework injects a resource as a reference, which is the one shape every handler takes, so
// the run's answer is read through one even though it is a single byte. `#[chain]` copies a
// function's attributes onto the struct it generates, which is why the exception is this wide.
#![allow(clippy::trivially_copy_pass_by_ref)]

use std::path::PathBuf;

use mingling::{
    Grouped,
    macros::{buffer, chain, r_eprintln, r_println, renderer},
    res::ResExitCode,
};
use rorolala_cli_setups::ResConcurrency;
use rorolala_daemon::{Preference, daemon_begin_with, exit, registry_path};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line};
use rust_i18n::t;

use crate::{
    Next,
    auto_creation::ResAutoCreation,
    errors::{ErrorNoDataDir, ErrorWebOptions},
    exit_codes::{
        EC_ERR_ARGUMENT, EC_ERR_DAEMON_CONFIG, EC_ERR_IDENTITY, EC_ERR_PORT, EC_ERR_PREFERENCE,
    },
    failure::failure,
    port::{PortError, ResPort},
    web::server::{WebServer, WebStartError},
    web_options::ResWeb,
};

/// The state a run that asked for the daemon starts in.
#[derive(Grouped)]
pub struct StateStart;

#[chain]
pub fn handle_start(
    _state: StateStart,
    port: &ResPort,
    concurrency: &ResConcurrency,
    auto_creation: &ResAutoCreation,
    web: &ResWeb,
) -> Next {
    let port = match port.get() {
        Ok(port) => port,
        Err(error) => return ErrorPort { error }.into(),
    };

    let Ok(preference) = Preference::read_or_default() else {
        return ErrorPreferenceUnreadable.into();
    };

    let Some(registry) = registry_path() else {
        return ErrorNoDataDir.into();
    };

    let web = match web.resolve(&preference) {
        Ok(web) => web,
        Err(error) => return ErrorWebOptions::new(error).into(),
    };
    let css_from_flag = web.style_from_flag;
    let web_server = match WebServer::start(web, registry.clone(), preference) {
        Ok(server) => server,
        Err(WebStartError::Port { port, .. }) => return ErrorWebPort { port }.into(),
        Err(WebStartError::Css { path, .. }) => {
            return ErrorWebCss {
                path,
                from_flag: css_from_flag,
            }
            .into();
        }
        Err(error) => return ErrorWebStart { error }.into(),
    };

    // How much is carried at once is the run's to name; what it leaves out is the number a
    // machine-wide daemon serves with.
    let max_concurrency = concurrency
        .explicit()
        .then(|| u16::try_from(**concurrency).unwrap_or(u16::MAX));

    let stopped = daemon_begin_with(&registry, port, max_concurrency, auto_creation.enabled());

    drop(web_server);

    match stopped.code() {
        exit::NO_IDENTITY => ErrorNoIdentity.into(),
        exit::REGISTRY_UNREADABLE => ErrorRegistryUnreadable { path: registry }.into(),
        exit::PREFERENCE_UNREADABLE => ErrorPreferenceUnreadable.into(),
        exit::PORT_TAKEN => ErrorPortTaken { port }.into(),
        _ => ResultStopped.into(),
    }
}

/// Error: what was named after `--port`, or by the environment, is not a port.
#[derive(Grouped)]
pub struct ErrorPort {
    /// What was wrong with it.
    error: PortError,
}

impl Failure for ErrorPort {
    fn name(&self) -> &'static str {
        "error_port"
    }

    fn reason(&self) -> String {
        match self.error {
            PortError::NotANumber => t!("start.err_port_not_a_number").to_string(),
            PortError::Zero => t!("start.err_port_zero").to_string(),
        }
    }
}

failure!(ErrorPort);

#[renderer(buffer)]
pub fn render_error_port(error: ErrorPort, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("start.err_port_help").trim()));
    ec.exit_code = EC_ERR_PORT;
}

/// Error: the web view's port is already held.
#[derive(Grouped)]
pub struct ErrorWebPort {
    /// The port the run asked for.
    port: u16,
}

impl Failure for ErrorWebPort {
    fn name(&self) -> &'static str {
        "error_web_port"
    }

    fn reason(&self) -> String {
        t!("web.err.port_taken", port = self.port).to_string()
    }
}

failure!(ErrorWebPort);

#[renderer(buffer)]
pub fn render_error_web_port(error: ErrorWebPort, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("web.err.port_help").trim()));
    ec.exit_code = EC_ERR_PORT;
}

/// Error: the CSS file the web view was told to serve could not be read.
#[derive(Grouped)]
pub struct ErrorWebCss {
    /// The file that could not be read.
    path: PathBuf,
    /// Whether `--css` named it rather than the machine's preference.
    from_flag: bool,
}

impl Failure for ErrorWebCss {
    fn name(&self) -> &'static str {
        "error_web_css"
    }

    fn reason(&self) -> String {
        t!("web.err.css", path = self.path.display()).to_string()
    }
}

failure!(ErrorWebCss);

#[renderer(buffer)]
pub fn render_error_web_css(error: ErrorWebCss, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("web.err.css_help").trim()));
    ec.exit_code = if error.from_flag {
        EC_ERR_ARGUMENT
    } else {
        EC_ERR_DAEMON_CONFIG
    };
}

/// Error: the web view could not start for a reason other than its port.
#[derive(Grouped)]
pub struct ErrorWebStart {
    /// What stopped it.
    error: WebStartError,
}

impl Failure for ErrorWebStart {
    fn name(&self) -> &'static str {
        "error_web_start"
    }

    fn reason(&self) -> String {
        t!("web.err.start", reason = self.error.to_string()).to_string()
    }
}

failure!(ErrorWebStart);

#[renderer(buffer)]
pub fn render_error_web_start(error: ErrorWebStart, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("web.err.start_help").trim()));
    ec.exit_code = EC_ERR_DAEMON_CONFIG;
}

/// Error: the daemon could not find an account to prove itself with.
#[derive(Grouped)]
pub struct ErrorNoIdentity;

impl Failure for ErrorNoIdentity {
    fn name(&self) -> &'static str {
        "error_no_identity"
    }

    fn reason(&self) -> String {
        t!("start.err_no_identity").to_string()
    }
}

failure!(ErrorNoIdentity);

#[renderer(buffer)]
pub fn render_error_no_identity(_: ErrorNoIdentity, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("start.err_no_identity").trim()));
    r_eprintln!("{}", help_line!(t!("start.err_no_identity_help").trim()));
    ec.exit_code = EC_ERR_IDENTITY;
}

/// Error: the table of namespaces could not be read.
#[derive(Grouped)]
pub struct ErrorRegistryUnreadable {
    /// The file that could not be read.
    path: PathBuf,
}

impl Failure for ErrorRegistryUnreadable {
    fn name(&self) -> &'static str {
        "error_registry_unreadable"
    }

    fn reason(&self) -> String {
        t!("start.err_registry", path = self.path.display().to_string()).to_string()
    }
}

failure!(ErrorRegistryUnreadable);

#[renderer(buffer)]
pub fn render_error_registry_unreadable(error: ErrorRegistryUnreadable, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("start.err_registry_help").trim()));
    ec.exit_code = EC_ERR_DAEMON_CONFIG;
}

/// Error: this machine's preferences could not be read.
#[derive(Grouped)]
pub struct ErrorPreferenceUnreadable;

impl Failure for ErrorPreferenceUnreadable {
    fn name(&self) -> &'static str {
        "error_preference_unreadable"
    }

    fn reason(&self) -> String {
        t!("start.err_preference").to_string()
    }
}

failure!(ErrorPreferenceUnreadable);

#[renderer(buffer)]
pub fn render_error_preference_unreadable(_: ErrorPreferenceUnreadable, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("start.err_preference").trim()));
    r_eprintln!("{}", help_line!(t!("start.err_preference_help").trim()));
    ec.exit_code = EC_ERR_PREFERENCE;
}

/// Error: the port is already taken.
#[derive(Grouped)]
pub struct ErrorPortTaken {
    /// The port that could not be bound.
    port: u16,
}

impl Failure for ErrorPortTaken {
    fn name(&self) -> &'static str {
        "error_port_taken"
    }

    fn reason(&self) -> String {
        t!("start.err_port_taken", port = self.port).to_string()
    }
}

failure!(ErrorPortTaken);

#[renderer(buffer)]
pub fn render_error_port_taken(error: ErrorPortTaken, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("start.err_port_taken_help").trim()));
    ec.exit_code = EC_ERR_PORT;
}

/// Result: the daemon stopped listening.
#[derive(Grouped)]
pub struct ResultStopped;

#[renderer(buffer)]
pub fn render_result_stopped(_: ResultStopped) {
    r_println!("{}", t!("start.result_stopped").trim());
}
