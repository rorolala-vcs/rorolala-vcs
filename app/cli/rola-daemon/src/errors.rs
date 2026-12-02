//! Failures the daemon's commands share.
//!
//! Every one of them is about the table of namespaces or about the arguments naming a row in it,
//! so the type and the line it is reported as are written once here rather than once per command.

use std::path::PathBuf;

use mingling::{
    Grouped,
    macros::{buffer, r_eprintln, renderer},
    res::ResExitCode,
};
use rorolala_daemon::{PreferenceKind, PreferenceProblem};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line};
use rust_i18n::t;

use crate::{
    exit_codes::{
        EC_ALREADY_EXIST, EC_ERR_ARGUMENT, EC_ERR_DAEMON_CONFIG, EC_ERR_NO_DATA_DIR,
        EC_ERR_PREFERENCE, EC_NOT_EXIST,
    },
    failure::failure,
    web_options::WebOptionsError,
};

/// Error: this machine names no place for the user's own files.
#[derive(Grouped)]
pub struct ErrorNoDataDir;

impl Failure for ErrorNoDataDir {
    fn name(&self) -> &'static str {
        "error_no_data_dir"
    }

    fn reason(&self) -> String {
        t!("error.no_data_dir").to_string()
    }
}

failure!(ErrorNoDataDir);

#[renderer(buffer)]
pub fn render_error_no_data_dir(_: ErrorNoDataDir, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("error.no_data_dir").trim()));
    r_eprintln!("{}", help_line!(t!("error.no_data_dir_help").trim()));
    ec.exit_code = EC_ERR_NO_DATA_DIR;
}

/// Error: the table of namespaces could not be read or written.
#[derive(Grouped)]
pub struct ErrorRegistry {
    /// The file that could not be reached.
    path: PathBuf,
    /// What the table's own reader or writer said about it.
    reason: String,
}

impl ErrorRegistry {
    /// A failure to reach the table at `path`, for `reason`.
    #[must_use]
    pub fn new(path: PathBuf, reason: impl Into<String>) -> Self {
        Self {
            path,
            reason: reason.into(),
        }
    }
}

impl Failure for ErrorRegistry {
    fn name(&self) -> &'static str {
        "error_registry"
    }

    fn reason(&self) -> String {
        t!(
            "error.registry",
            path = self.path.display().to_string(),
            reason = self.reason
        )
        .to_string()
    }
}

failure!(ErrorRegistry);

#[renderer(buffer)]
pub fn render_error_registry(error: ErrorRegistry, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("error.registry_help").trim()));
    ec.exit_code = EC_ERR_DAEMON_CONFIG;
}

/// Error: a command that needs an argument was given none of it.
#[derive(Grouped)]
pub struct ErrorArgument {
    /// The argument the command names in its usage line.
    argument: &'static str,
}

impl ErrorArgument {
    /// The failure for a command that named no `argument`.
    #[must_use]
    pub const fn missing(argument: &'static str) -> Self {
        Self { argument }
    }
}

impl Failure for ErrorArgument {
    fn name(&self) -> &'static str {
        "error_argument"
    }

    fn reason(&self) -> String {
        t!("error.argument", argument = self.argument).to_string()
    }
}

failure!(ErrorArgument);

#[renderer(buffer)]
pub fn render_error_argument(error: ErrorArgument, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("error.argument_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: a name is not one a namespace may be written as.
#[derive(Grouped)]
pub struct ErrorNamespaceInvalid {
    /// The name that would not read.
    namespace: String,
}

impl ErrorNamespaceInvalid {
    /// The failure for `namespace`.
    #[must_use]
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
        }
    }
}

impl Failure for ErrorNamespaceInvalid {
    fn name(&self) -> &'static str {
        "error_namespace_invalid"
    }

    fn reason(&self) -> String {
        t!("error.namespace_invalid", namespace = self.namespace).to_string()
    }
}

failure!(ErrorNamespaceInvalid);

#[renderer(buffer)]
pub fn render_error_namespace_invalid(error: ErrorNamespaceInvalid, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("error.namespace_invalid_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: a namespace is already registered.
#[derive(Grouped)]
pub struct ErrorAlreadyRegistered {
    /// The name that is taken.
    namespace: String,
}

impl ErrorAlreadyRegistered {
    /// The failure for `namespace`.
    #[must_use]
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
        }
    }
}

impl Failure for ErrorAlreadyRegistered {
    fn name(&self) -> &'static str {
        "error_already_registered"
    }

    fn reason(&self) -> String {
        t!("error.already_registered", namespace = self.namespace).to_string()
    }
}

failure!(ErrorAlreadyRegistered);

#[renderer(buffer)]
pub fn render_error_already_registered(error: ErrorAlreadyRegistered, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("error.already_registered_help").trim()));
    ec.exit_code = EC_ALREADY_EXIST;
}

/// Error: no namespace is registered under the name.
#[derive(Grouped)]
pub struct ErrorNotRegistered {
    /// The name that reaches nothing.
    namespace: String,
}

impl ErrorNotRegistered {
    /// The failure for `namespace`.
    #[must_use]
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
        }
    }
}

impl Failure for ErrorNotRegistered {
    fn name(&self) -> &'static str {
        "error_not_registered"
    }

    fn reason(&self) -> String {
        t!("error.not_registered", namespace = self.namespace).to_string()
    }
}

failure!(ErrorNotRegistered);

#[renderer(buffer)]
pub fn render_error_not_registered(error: ErrorNotRegistered, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("error.not_registered_help").trim()));
    ec.exit_code = EC_NOT_EXIST;
}

/// Error: no path was named and the run is not inside a Vault.
#[derive(Grouped)]
pub struct ErrorNotInVault;

impl Failure for ErrorNotInVault {
    fn name(&self) -> &'static str {
        "error_not_in_vault"
    }

    fn reason(&self) -> String {
        t!("error.not_in_vault").to_string()
    }
}

failure!(ErrorNotInVault);

#[renderer(buffer)]
pub fn render_error_not_in_vault(_: ErrorNotInVault, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("error.not_in_vault").trim()));
    r_eprintln!("{}", help_line!(t!("error.not_in_vault_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: the path a namespace was pointed at holds no Vault.
#[derive(Grouped)]
pub struct ErrorNotAVault {
    /// The path that holds no configuration.
    path: String,
}

impl ErrorNotAVault {
    /// The failure for `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

impl Failure for ErrorNotAVault {
    fn name(&self) -> &'static str {
        "error_not_a_vault"
    }

    fn reason(&self) -> String {
        t!("error.not_a_vault", path = self.path).to_string()
    }
}

failure!(ErrorNotAVault);

#[renderer(buffer)]
pub fn render_error_not_a_vault(error: ErrorNotAVault, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("error.not_a_vault_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: the table always names `localhost`, so its row is not one a run can take away.
#[derive(Grouped)]
pub struct ErrorDefaultNamespace;

impl Failure for ErrorDefaultNamespace {
    fn name(&self) -> &'static str {
        "error_default_namespace"
    }

    fn reason(&self) -> String {
        t!("error.default_namespace").to_string()
    }
}

failure!(ErrorDefaultNamespace);

#[renderer(buffer)]
pub fn render_error_default_namespace(_: ErrorDefaultNamespace, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("error.default_namespace").trim()));
    r_eprintln!("{}", help_line!(t!("error.default_namespace_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: this machine's preferences could not be read or written.
#[derive(Grouped)]
pub struct ErrorPreference {
    /// The file that could not be reached.
    path: PathBuf,
    /// What its own reader or writer said about it.
    reason: String,
}

impl ErrorPreference {
    /// The failure to reach the preferences at `path`, for `reason`.
    #[must_use]
    pub fn new(path: PathBuf, reason: impl Into<String>) -> Self {
        Self {
            path,
            reason: reason.into(),
        }
    }
}

impl Failure for ErrorPreference {
    fn name(&self) -> &'static str {
        "error_preference"
    }

    fn reason(&self) -> String {
        t!(
            "cfg.err_file",
            path = self.path.display().to_string(),
            reason = self.reason
        )
        .to_string()
    }
}

failure!(ErrorPreference);

#[renderer(buffer)]
pub fn render_error_preference(error: ErrorPreference, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("cfg.err_file_help").trim()));
    ec.exit_code = EC_ERR_PREFERENCE;
}

/// Error: the preference file does not match the schema every key is read by.
#[derive(Grouped)]
pub struct ErrorPreferenceInvalid {
    /// The file that does not match.
    path: PathBuf,
    /// Every key the schema refuses.
    problems: Vec<PreferenceProblem>,
}

impl ErrorPreferenceInvalid {
    /// The failure for the file at `path`, holding `problems`.
    #[must_use]
    pub const fn new(path: PathBuf, problems: Vec<PreferenceProblem>) -> Self {
        Self { path, problems }
    }

    /// Every key the schema refuses.
    #[must_use]
    pub fn problems(&self) -> &[PreferenceProblem] {
        &self.problems
    }
}

impl Failure for ErrorPreferenceInvalid {
    fn name(&self) -> &'static str {
        "error_preference_invalid"
    }

    fn reason(&self) -> String {
        t!("cfg.err_invalid", path = self.path.display().to_string()).to_string()
    }
}

failure!(ErrorPreferenceInvalid);

#[renderer(buffer)]
pub fn render_error_preference_invalid(error: ErrorPreferenceInvalid, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    for problem in error.problems() {
        r_eprintln!("{}", err_line!(problem.to_string()).trim());
    }
    r_eprintln!("{}", help_line!(t!("cfg.err_invalid_help").trim()));
    ec.exit_code = EC_ERR_PREFERENCE;
}

/// Error: the schema does not name the key.
#[derive(Grouped)]
pub struct ErrorPreferenceUnknownKey {
    /// The key that names no preference.
    key: String,
}

impl ErrorPreferenceUnknownKey {
    /// The failure for `key`.
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self { key: key.into() }
    }
}

impl Failure for ErrorPreferenceUnknownKey {
    fn name(&self) -> &'static str {
        "error_preference_unknown_key"
    }

    fn reason(&self) -> String {
        t!("cfg.err_unknown_key", key = self.key).to_string()
    }
}

failure!(ErrorPreferenceUnknownKey);

#[renderer(buffer)]
pub fn render_error_preference_unknown_key(error: ErrorPreferenceUnknownKey, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("cfg.err_unknown_key_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: the value is not one the key holds.
#[derive(Grouped)]
pub struct ErrorPreferenceValue {
    /// The key the value was meant for.
    key: String,
    /// The value as it was written.
    value: String,
    /// What the key holds.
    kind: PreferenceKind,
}

impl ErrorPreferenceValue {
    /// The failure for `value` at `key`, whose kind is `kind`.
    #[must_use]
    pub fn new(key: impl Into<String>, value: impl Into<String>, kind: PreferenceKind) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            kind,
        }
    }
}

impl Failure for ErrorPreferenceValue {
    fn name(&self) -> &'static str {
        "error_preference_value"
    }

    fn reason(&self) -> String {
        let kind = match self.kind {
            PreferenceKind::Bool => t!("cfg.kind_bool").to_string(),
            PreferenceKind::Integer => t!("cfg.kind_integer").to_string(),
            PreferenceKind::Decimal => t!("cfg.kind_decimal").to_string(),
            PreferenceKind::String => t!("cfg.kind_string").to_string(),
        };

        t!(
            "cfg.err_value",
            key = self.key,
            value = self.value,
            kind = kind
        )
        .to_string()
    }
}

failure!(ErrorPreferenceValue);

#[renderer(buffer)]
pub fn render_error_preference_value(error: ErrorPreferenceValue, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(t!("cfg.err_value_help").trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: the flags and the arguments of a `cfg` run do not describe one question.
#[derive(Grouped)]
pub struct ErrorPreferenceUsage {
    /// What is wrong with the run.
    reason: String,
    /// What a reader can do about it.
    help: String,
}

impl ErrorPreferenceUsage {
    /// The failure for `--check` named with a key or a value.
    #[must_use]
    pub fn check_with_a_key() -> Self {
        Self {
            reason: t!("cfg.err_check_with_key").to_string(),
            help: t!("cfg.err_check_with_key_help").to_string(),
        }
    }

    /// The failure for `--value` named without a key.
    #[must_use]
    pub fn value_without_a_key() -> Self {
        Self {
            reason: t!("cfg.err_value_without_key").to_string(),
            help: t!("cfg.err_value_without_key_help").to_string(),
        }
    }

    /// What a reader can do about it.
    fn help(&self) -> &str {
        &self.help
    }
}

impl Failure for ErrorPreferenceUsage {
    fn name(&self) -> &'static str {
        "error_preference_usage"
    }

    fn reason(&self) -> String {
        self.reason.clone()
    }
}

failure!(ErrorPreferenceUsage);

#[renderer(buffer)]
pub fn render_error_preference_usage(error: ErrorPreferenceUsage, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(error.help().trim()));
    ec.exit_code = EC_ERR_ARGUMENT;
}

/// Error: the web flags and the machine's web preferences do not describe one view.
#[derive(Grouped)]
pub struct ErrorWebOptions {
    /// What is wrong with them.
    error: WebOptionsError,
}

impl ErrorWebOptions {
    /// The failure for `error`.
    #[must_use]
    pub const fn new(error: WebOptionsError) -> Self {
        Self { error }
    }
}

impl Failure for ErrorWebOptions {
    fn name(&self) -> &'static str {
        "error_web_options"
    }

    fn reason(&self) -> String {
        match &self.error {
            WebOptionsError::BothFlags => t!("web.err.both_flags").to_string(),
            WebOptionsError::CssWithoutWeb => t!("web.err.css_needs_web").to_string(),
            WebOptionsError::Port(port) => t!("web.err.port", port = port).to_string(),
            WebOptionsError::Style(style) => t!("web.err.style", style = style).to_string(),
        }
    }
}

failure!(ErrorWebOptions);

#[renderer(buffer)]
pub fn render_error_web_options(error: ErrorWebOptions, ec: &mut ResExitCode) {
    let (help, exit_code) = match &error.error {
        WebOptionsError::BothFlags => (t!("web.err.both_flags_help"), EC_ERR_ARGUMENT),
        WebOptionsError::CssWithoutWeb => (t!("web.err.css_needs_web_help"), EC_ERR_ARGUMENT),
        WebOptionsError::Port(_) => (t!("web.err.port_help"), EC_ERR_DAEMON_CONFIG),
        WebOptionsError::Style(_) => (t!("web.err.style_help"), EC_ERR_DAEMON_CONFIG),
    };

    r_eprintln!("{}", err_line!(error.reason()).trim());
    r_eprintln!("{}", help_line!(help.trim()));
    ec.exit_code = exit_code;
}
