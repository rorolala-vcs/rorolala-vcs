use std::io::Write as _;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use env_logger::{Builder, Env};
use mingling::{
    ProgramCollect,
    macros::arg,
    picker::{PickerArg, PickerHelper, value::Flag},
    setup::ProgramSetup,
};
use rorolala_utils_cli_theme::{Colorize as _, ThemeChoice, is_enabled, theme_choice};

/// The global flag that turns runtime diagnostics off.
pub const GLOBAL_FLAG_NO_LOG: PickerArg<'static, Flag> = arg![no_log: Flag];

/// A place a formatted log line is handed to.
type SinkFn = dyn Fn(&str) + Send + Sync;
type Sink = Arc<SinkFn>;
type WeakSink = Weak<SinkFn>;

/// The route log lines take, when a run has one to offer.
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Hands every formatted log line to `sink` until the returned guard is dropped.
#[must_use]
pub fn route_logs(sink: impl Fn(&str) + Send + Sync + 'static) -> LogRoute {
    let sink: Sink = Arc::new(sink);
    *lock() = Some(Arc::clone(&sink));

    LogRoute {
        sink: Arc::downgrade(&sink),
    }
}

/// Undoes the route it installed when it goes, unless a later route replaced it.
pub struct LogRoute {
    /// The sink this route installed, held weakly so the guard can tell it from a later one.
    sink: WeakSink,
}

impl Drop for LogRoute {
    fn drop(&mut self) {
        let Some(route) = self.sink.upgrade() else {
            return;
        };
        let mut held = lock();

        if held
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &route))
        {
            *held = None;
        }
    }
}

/// The route, recovered if a panic while it was held left the mutex poisoned.
fn lock() -> std::sync::MutexGuard<'static, Option<Sink>> {
    SINK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes one formatted line where the run said its log lines go.
fn write_line(line: &str) {
    let sink = lock().as_ref().map(Arc::clone);

    if let Some(sink) = sink {
        sink(line);

        return;
    }

    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(line.as_bytes());
    let _ = stderr.flush();
}

/// Starts runtime diagnostics unless `--no-log` asked for none.
///
/// The default level is `info`: errors, warnings, and the daemon's own progress. `debug` and
/// `trace` are a developer's to ask for with `RUST_LOG`.
pub struct EnvLoggerSetup;

impl<ThisProgram> ProgramSetup<ThisProgram> for EnvLoggerSetup
where
    ThisProgram: ProgramCollect<Enum = ThisProgram>,
{
    fn setup(self, program: &mut mingling::Program<ThisProgram>) {
        let no_log = matches!(
            program.pick_argument(&GLOBAL_FLAG_NO_LOG),
            Some(Flag::Active)
        );

        if no_log {
            // The run asked for silence, so a logger a host set is silenced too.
            log::set_max_level(log::LevelFilter::Off);

            return;
        }

        // The colour decision is settled before this setup runs, so it is read once here
        // rather than for every line.
        let painted = is_enabled()
            && !matches!(
                theme_choice(),
                ThemeChoice::Text | ThemeChoice::DesktopFriendly
            );

        // A logger a host embedding the program already set is left in place.
        let _ = Builder::from_env(Env::default().default_filter_or("info"))
            .format(move |_buffer, record| {
                let line = format!(
                    "{} {}: {}\n",
                    level_word(record.level(), painted),
                    record.target(),
                    record.args()
                );
                write_line(&line);

                Ok(())
            })
            .try_init();
    }
}

/// The level as a log line writes it, in the colour of that level.
fn level_word(level: log::Level, painted: bool) -> String {
    let word = level.as_str();

    if !painted {
        return word.to_owned();
    }

    let drawn = match level {
        log::Level::Error => word.red(),
        log::Level::Warn => word.yellow(),
        log::Level::Info => word.white(),
        log::Level::Debug => word.bright_black(),
        log::Level::Trace => word.cyan(),
    };

    drawn.to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{lock, route_logs, write_line};

    #[test]
    fn a_route_that_ends_leaves_a_later_route_in_place() {
        let earlier = Arc::new(AtomicUsize::new(0));
        let later = Arc::new(AtomicUsize::new(0));

        let first = route_logs({
            let earlier = Arc::clone(&earlier);
            move |_| {
                earlier.fetch_add(1, Ordering::Relaxed);
            }
        });
        let second = route_logs({
            let later = Arc::clone(&later);
            move |_| {
                later.fetch_add(1, Ordering::Relaxed);
            }
        });

        drop(first);
        write_line("one line\n");

        assert_eq!(later.load(Ordering::Relaxed), 1);
        assert_eq!(earlier.load(Ordering::Relaxed), 0);

        drop(second);

        assert!(lock().is_none());
    }
}
