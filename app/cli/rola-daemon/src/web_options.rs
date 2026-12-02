//! The run's say about the daemon's web view.
//!
//! The flags are taken out of the whole argument list before any command sees them, the way
//! `--port` and `--disable-auto-creation` are. What the run writes is taken before the machine's
//! `[web]` preferences, and those before the defaults.

use std::{fmt, path::PathBuf};

use mingling::{
    ProgramCollect,
    macros::arg,
    picker::{PickerArg, PickerHelper, value::Flag},
    setup::ProgramSetup,
};
use rorolala_daemon::Preference;

/// Global argument that starts the web view for this run.
///
/// Usage: `--web`
pub const GLOBAL_ARG_WEB: PickerArg<'static, Flag> = arg![web: Flag];

/// Global argument that keeps the web view off for this run.
///
/// Usage: `--no-web`
pub const GLOBAL_ARG_NO_WEB: PickerArg<'static, Flag> = arg![no_web: Flag];

/// Global argument naming a CSS file served after the embedded style.
///
/// Usage: `--css family.css`
pub const GLOBAL_ARG_CSS: PickerArg<'static, String> = arg![css: String];

/// The embedded style a web view serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebStyle {
    /// The neutral style.
    Default,
    /// The serif, engineering drawing style.
    Drafting,
    /// The retro style.
    Retro,
}

impl WebStyle {
    /// The style `name` writes, or `None` when no style answers to it.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "default" => Some(Self::Default),
            "drafting" => Some(Self::Drafting),
            "retro" => Some(Self::Retro),
            _ => None,
        }
    }

    /// The name this style is written by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Drafting => "drafting",
            Self::Retro => "retro",
        }
    }
}

/// What the run asks the web view for.
#[derive(Debug, Default, Clone)]
pub struct ResWeb {
    /// Whether the run named `--web` or `--no-web`, and which.
    requested: Option<bool>,
    /// Whether both flags were named.
    both: bool,
    /// The CSS file the run named after `--css`.
    css: Option<String>,
}

impl ResWeb {
    /// Resolves the run's flags against the machine's `[web]` preferences.
    ///
    /// # Errors
    ///
    /// Returns a kind of [`WebOptionsError`] when the flags contradict each other, name a style
    /// nothing answers to, or name a style when the web view is off.
    pub fn resolve(&self, preference: &Preference) -> Result<WebOptions, WebOptionsError> {
        if self.both {
            return Err(WebOptionsError::BothFlags);
        }

        let enabled = self.requested.unwrap_or_else(|| preference.web().enabled());

        if self.css.is_some() && !enabled {
            return Err(WebOptionsError::CssWithoutWeb);
        }

        let port = preference.web().http_port();
        let style = if enabled {
            if port == 0 {
                return Err(WebOptionsError::Port(port));
            }

            WebStyle::from_name(preference.web().style())
                .ok_or_else(|| WebOptionsError::Style(preference.web().style().to_owned()))?
        } else {
            WebStyle::Default
        };

        let override_css = self
            .css
            .as_deref()
            .or_else(|| {
                let path = preference.web().style_override();
                (!path.is_empty()).then_some(path)
            })
            .map(PathBuf::from);

        Ok(WebOptions {
            enabled,
            port,
            style,
            override_css,
            style_from_flag: self.css.is_some(),
        })
    }
}

/// What the web view is asked for after the run and the machine have been read.
#[derive(Debug, Clone)]
pub struct WebOptions {
    /// Whether the view starts.
    pub(crate) enabled: bool,
    /// The port it listens on.
    pub(crate) port: u16,
    /// The embedded style it serves.
    pub(crate) style: WebStyle,
    /// The extra CSS file it serves after the embedded style.
    pub(crate) override_css: Option<PathBuf>,
    /// Whether the extra CSS file came from `--css`.
    pub(crate) style_from_flag: bool,
}

/// Why the run and the machine do not describe one web view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebOptionsError {
    /// `--web` and `--no-web` were both named.
    BothFlags,
    /// `--css` was named while the web view is off.
    CssWithoutWeb,
    /// The port is not one a listener can take.
    Port(u16),
    /// The style is not one this build serves.
    Style(String),
}

impl fmt::Display for WebOptionsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BothFlags => write!(formatter, "`--web` and `--no-web` cannot be used together"),
            Self::CssWithoutWeb => write!(formatter, "`--css` needs `--web`"),
            Self::Port(port) => write!(
                formatter,
                "the web port {port} is not one a listener can take"
            ),
            Self::Style(style) => write!(formatter, "`{style}` is not a web style"),
        }
    }
}

impl std::error::Error for WebOptionsError {}

/// A [`ProgramSetup`] that takes the web flags out of the arguments before any command sees them.
pub struct WebSetup;

impl<ThisProgram> ProgramSetup<ThisProgram> for WebSetup
where
    ThisProgram: ProgramCollect<Enum = ThisProgram>,
{
    fn setup(self, program: &mut mingling::Program<ThisProgram>) {
        let web = matches!(program.pick_argument(&GLOBAL_ARG_WEB), Some(Flag::Active));
        let no_web = matches!(
            program.pick_argument(&GLOBAL_ARG_NO_WEB),
            Some(Flag::Active)
        );
        let css = program.pick_argument(&GLOBAL_ARG_CSS);

        let (requested, both) = match (web, no_web) {
            (true, true) => (None, true),
            (true, false) => (Some(true), false),
            (false, true) => (Some(false), false),
            (false, false) => (None, false),
        };

        program.with_resource(ResWeb {
            requested,
            both,
            css,
        });
    }
}

#[cfg(test)]
mod tests {
    use rorolala_daemon::Preference;

    use super::{ResWeb, WebOptionsError, WebStyle};

    fn run(web: Option<bool>, css: Option<&str>) -> ResWeb {
        ResWeb {
            requested: web,
            both: false,
            css: css.map(str::to_owned),
        }
    }

    fn preference(enabled: bool, port: u16, style: &str, override_css: &str) -> Preference {
        let mut preference = Preference::default();
        preference.web_mut().set_enabled(enabled);
        preference.web_mut().set_http_port(port);
        preference.web_mut().set_style(style);
        preference.web_mut().set_style_override(override_css);

        preference
    }

    #[test]
    fn the_run_comes_before_the_machine() {
        let machine = preference(false, 7718, "default", "");

        let options = run(Some(true), None).resolve(&machine).unwrap();
        assert!(options.enabled);
        assert_eq!(options.port, 7718);
        assert_eq!(options.style, WebStyle::Default);

        let options = run(Some(false), None)
            .resolve(&preference(true, 7718, "default", ""))
            .unwrap();
        assert!(!options.enabled);
    }

    #[test]
    fn the_machine_defaults_are_off_and_loopback() {
        let options = run(None, None).resolve(&Preference::default()).unwrap();

        assert!(!options.enabled);
        assert_eq!(options.port, 7718);
        assert_eq!(options.style, WebStyle::Default);
        assert!(options.override_css.is_none());
    }

    #[test]
    fn both_flags_are_refused() {
        let mut flags = run(None, None);
        flags.both = true;

        assert_eq!(
            flags.resolve(&Preference::default()).unwrap_err(),
            WebOptionsError::BothFlags
        );
    }

    #[test]
    fn css_without_web_is_refused() {
        assert_eq!(
            run(None, Some("family.css"))
                .resolve(&Preference::default())
                .unwrap_err(),
            WebOptionsError::CssWithoutWeb
        );
        assert_eq!(
            run(Some(false), Some("family.css"))
                .resolve(&preference(true, 7718, "default", ""))
                .unwrap_err(),
            WebOptionsError::CssWithoutWeb
        );
    }

    #[test]
    fn the_run_css_comes_before_the_machine_override() {
        let options = run(None, Some("run.css"))
            .resolve(&preference(true, 7718, "default", "machine.css"))
            .unwrap();
        assert_eq!(
            options.override_css.as_deref(),
            Some(std::path::Path::new("run.css"))
        );
        assert!(options.style_from_flag);

        let options = run(None, None)
            .resolve(&preference(true, 7718, "default", "machine.css"))
            .unwrap();
        assert_eq!(
            options.override_css.as_deref(),
            Some(std::path::Path::new("machine.css"))
        );
        assert!(!options.style_from_flag);
    }

    #[test]
    fn an_unknown_style_and_a_zero_port_are_refused() {
        assert_eq!(
            run(None, None)
                .resolve(&preference(true, 7718, "nope", ""))
                .unwrap_err(),
            WebOptionsError::Style("nope".to_owned())
        );
        assert_eq!(
            run(None, None)
                .resolve(&preference(true, 0, "default", ""))
                .unwrap_err(),
            WebOptionsError::Port(0)
        );

        // A view that does not start does not read the style or the port it would have used.
        assert!(
            run(None, None)
                .resolve(&preference(false, 0, "nope", ""))
                .is_ok()
        );
    }

    #[test]
    fn every_style_round_trips_through_its_name() {
        for style in [WebStyle::Default, WebStyle::Drafting, WebStyle::Retro] {
            assert_eq!(WebStyle::from_name(style.name()), Some(style));
        }
        assert_eq!(WebStyle::from_name("other"), None);
    }
}
