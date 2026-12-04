//! `rola-daemon cfg`: this machine's preferences, one key at a time.
//!
//! The keys, their kinds and the sentences about them are the schema `modules/daemon` generates
//! from its own fields, so a key this command can show is one the daemon reads, and a key it can
//! write is one the daemon will not refuse on the next start. A run that names no key lists every
//! key with the value in force; a run that names one shows it, or writes it when it names a value
//! too.

use mingling::{
    Grouped, ShellContext, StructuralData, Suggest,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_print, r_println,
        renderer, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::ResFormat;
use rorolala_daemon::{
    PREFERENCE_SCHEMA, Preference, PreferenceEditError, PreferenceValueError, preference_path,
};
use rorolala_utils_cli_theme::{err_line, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::{
    Next,
    errors::{
        ErrorNoDataDir, ErrorPreference, ErrorPreferenceInvalid, ErrorPreferenceUnknownKey,
        ErrorPreferenceUsage, ErrorPreferenceValue,
    },
    exit_codes::{EC_ERR_FORMAT, EC_HELP},
};

/// How a listing is drawn when no template is named.
///
/// One key a line, written as the file writes it, so the output can be pasted into a preference
/// file or read by a script without a template of its own.
const DEFAULT_CFG_FORMAT: &str = "{{ preferences.key }} = {{ preferences.value }}";

/// The key a run asks about, when it names one.
pub const ARG_KEY: PickerArg<'static, Option<String>> = arg![Option<String>];

/// The value a run writes, when it names one.
pub const ARG_VALUE: PickerArg<'static, Option<String>> = arg![Option<String>];

/// Show only the value of the key the run named.
pub const ARG_ONLY_VALUE: PickerArg<'static, Flag> = arg![value: Flag];

/// Check the preference file against the schema instead of listing it.
pub const ARG_CHECK: PickerArg<'static, Flag> = arg![check: Flag];

#[help(buffer)]
pub fn help_cfg(_: EntryCfg, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("cfg.help"), "rola-daemon")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryCfg)]
pub fn desc_cfg() -> Description {
    t!("cfg.description").to_string().into()
}

/// Completes what `rola-daemon cfg` can be given next.
///
/// The keys are the schema's, so the word offered is one the command will accept. A run that has
/// already named a key is at its value, which is the user's to write.
#[completion(EntryCfg)]
pub fn complete_cfg(ctx: ShellContext) -> Suggest {
    if ctx.current_word.starts_with('-') {
        return suggest!();
    }

    let Some(command) = ctx.all_words.iter().position(|word| word == "cfg") else {
        return suggest!();
    };
    // The current word is the last one on the line, so what stands before it is what has been
    // written so far: a positional there is a key, and the value is then the user's to type.
    let end = ctx.all_words.len().saturating_sub(1);
    let start = (command + 1).min(end);
    let written = &ctx.all_words[start..end];
    if written.iter().any(|word| !word.starts_with('-')) {
        return suggest!();
    }

    PREFERENCE_SCHEMA
        .iter()
        .map(|entry| entry.key)
        .filter(|key| key.starts_with(&ctx.current_word))
        .collect::<Vec<_>>()
        .into()
}

#[command(node = "cfg")]
pub fn cfg(args: EntryCfg, format: &mut ResFormat) -> Next {
    format.default_template(DEFAULT_CFG_FORMAT);

    let picked = args
        .pick(ARG_ONLY_VALUE)
        .pick(ARG_CHECK)
        .pick(ARG_KEY)
        .pick(ARG_VALUE)
        .to_result();
    let (only_value, check, key, value): (Flag, Flag, Option<String>, Option<String>) = match picked
    {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    StateCfg {
        key,
        value,
        only_value: matches!(only_value, Flag::Active),
        check: matches!(check, Flag::Active),
    }
    .into()
}

/// The state of reading or writing one preference.
#[derive(Grouped)]
pub struct StateCfg {
    /// The key the run named, if it named one.
    key: Option<String>,
    /// The value it named, if it named one.
    value: Option<String>,
    /// Whether only the value is to be shown.
    only_value: bool,
    /// Whether the file is to be checked instead.
    check: bool,
}

#[chain]
pub fn handle_cfg(state: StateCfg, format: &mut ResFormat) -> Next {
    let StateCfg {
        key,
        value,
        only_value,
        check,
    } = state;

    if check {
        if key.is_some() || value.is_some() {
            return ErrorPreferenceUsage::check_with_a_key().into();
        }

        return check_preferences();
    }

    match (key, value) {
        (None, None) => {
            if only_value {
                return ErrorPreferenceUsage::value_without_a_key().into();
            }
            list_preferences(format)
        }
        (Some(key), None) => read_preference(&key, only_value, format),
        (Some(key), Some(value)) => set_preference(&key, &value),
        (None, Some(_)) => ErrorPreferenceUsage::value_without_a_key().into(),
    }
}

/// Lists every key of the schema with the value in force.
fn list_preferences(format: &mut ResFormat) -> Next {
    let Some(path) = preference_path() else {
        return ErrorNoDataDir.into();
    };

    let preference = match Preference::read_or_default() {
        Ok(preference) => preference,
        Err(error) => return ErrorPreference::new(path, error.to_string()).into(),
    };

    let preferences = PREFERENCE_SCHEMA
        .iter()
        .map(|entry| PreferenceItem {
            key: entry.key.to_owned(),
            section: entry.section.to_owned(),
            name: entry.name.to_owned(),
            value: preference.value(entry.key).unwrap_or_default(),
            description: entry.description.to_owned(),
        })
        .collect::<Vec<_>>();

    format.set(
        "preferences",
        preferences
            .iter()
            .map(|item| serde_json::json!(item))
            .collect(),
    );

    ResultCfg {
        preferences,
        only_value: false,
    }
    .into()
}

/// Shows the value of `key`.
fn read_preference(key: &str, only_value: bool, format: &mut ResFormat) -> Next {
    let Some(path) = preference_path() else {
        return ErrorNoDataDir.into();
    };

    let preference = match Preference::read_or_default() {
        Ok(preference) => preference,
        Err(error) => return ErrorPreference::new(path, error.to_string()).into(),
    };

    let Some(entry) = PREFERENCE_SCHEMA.iter().find(|entry| entry.key == key) else {
        return ErrorPreferenceUnknownKey::new(key).into();
    };
    let Some(value) = preference.value(key) else {
        return ErrorPreferenceUnknownKey::new(key).into();
    };
    let item = PreferenceItem {
        key: key.to_owned(),
        section: entry.section.to_owned(),
        name: entry.name.to_owned(),
        value,
        description: entry.description.to_owned(),
    };

    format.set("preferences", vec![serde_json::json!(&item)]);

    ResultCfg {
        preferences: vec![item],
        only_value,
    }
    .into()
}

/// Writes `value` into `key`.
fn set_preference(key: &str, value: &str) -> Next {
    let Some(path) = preference_path() else {
        return ErrorNoDataDir.into();
    };

    match Preference::set_at(&path, key, value) {
        Ok(preference) => ResultCfgSet {
            key: key.to_owned(),
            value: preference.value(key).unwrap_or_else(|| value.to_owned()),
        }
        .into(),
        Err(PreferenceEditError::Value(PreferenceValueError::UnknownKey(key))) => {
            ErrorPreferenceUnknownKey::new(key).into()
        }
        Err(PreferenceEditError::Value(PreferenceValueError::InvalidValue {
            key,
            value,
            kind,
        })) => ErrorPreferenceValue::new(key, value, kind).into(),
        Err(PreferenceEditError::Problems(problems)) => {
            ErrorPreferenceInvalid::new(path, problems).into()
        }
        Err(PreferenceEditError::Preference(error)) => {
            ErrorPreference::new(path, error.to_string()).into()
        }
    }
}

/// Checks the preference file against the schema.
fn check_preferences() -> Next {
    let Some(path) = preference_path() else {
        return ErrorNoDataDir.into();
    };

    match Preference::check_file(&path) {
        Ok(problems) if problems.is_empty() => ResultCfgCheck.into(),
        Ok(problems) => ErrorPreferenceInvalid::new(path, problems).into(),
        Err(error) => ErrorPreference::new(path, error.to_string()).into(),
    }
}

/// One key, as `cfg` shows it.
#[derive(Serialize)]
pub struct PreferenceItem {
    /// The key as it is written, `section.name`.
    key: String,
    /// The table it sits under.
    section: String,
    /// The name it is written under inside that table.
    name: String,
    /// The value in force.
    value: String,
    /// What the schema says about it.
    description: String,
}

/// Result: the keys and their values were listed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultCfg {
    /// The keys, in the order the schema lists them.
    preferences: Vec<PreferenceItem>,
    /// Whether only the values are to be drawn.
    #[serde(skip)]
    only_value: bool,
}

#[renderer(buffer)]
pub fn render_result_cfg(result: ResultCfg, format: &ResFormat, ec: &mut ResExitCode) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    // `--value` is an explicit request for the value alone, so a template the run also named is
    // not what it asked for.
    if result.only_value {
        for preference in &result.preferences {
            r_println!("{}", preference.value);
        }
    } else if let Some(drawn) = format.drawn() {
        match drawn {
            Ok(text) => r_print!("{text}"),
            Err(error) => {
                r_eprintln!(
                    "{}",
                    err_line!(t!("format.err_format", reason = error).trim())
                );
                ec.exit_code = EC_ERR_FORMAT;
            }
        }
    } else {
        for preference in &result.preferences {
            r_println!("{} = {}", preference.key, preference.value);
        }
    }
}

/// Result: one key was written.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultCfgSet {
    /// The key that was written.
    key: String,
    /// The value it now holds.
    value: String,
}

#[renderer(buffer)]
pub fn render_result_cfg_set(result: ResultCfgSet) {
    r_println!("{} = {}", result.key, result.value);
}

/// Result: the preference file matches its schema.
#[derive(Grouped)]
pub struct ResultCfgCheck;

#[renderer(buffer)]
pub fn render_result_cfg_check(_: ResultCfgCheck) {
    r_println!("{}", t!("cfg.check_ok").trim());
}
