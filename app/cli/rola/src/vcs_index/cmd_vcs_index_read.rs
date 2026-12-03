//! The `rola vcs-index read` command: read one index object.
//!
//! A Creator or a Message is printed as its text; a Variant the way `ls-variants` prints it, and a
//! Version the way `ls-versions` prints it. What the hash names decides which. What is held is told
//! as fields rather than as the line a reader is shown, so a `--json` run is answered with the
//! object itself and not with the text it would have been printed as.

use librorolala::storage::Key;
use librorolala::vcs::VCSIndexObject;
use librorolala::vcs::view::{ReadObject, view_of};
use mingling::{
    Grouped, LazyRes, Routable, ShellContext, StructuralData, Suggest,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_print, r_println,
        renderer, routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::ResVCSIndex;
use rorolala_errors::Failure as _;
use rorolala_utils_cli_theme::{err_line, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::complete::{IndexObject, index_hashes, index_keys, offer, positional, typing_flag};
use crate::exit_codes::{EC_ERR_FORMAT, EC_HELP};
use crate::format::ResFormat;
use crate::vcs_index::{
    ErrorVcsIndexArgument, ErrorVcsIndexNoIndex, ErrorVcsIndexRead, hash_of, runtime, variant_tail,
};

/// How one object is drawn when no template is named.
///
/// The one line the command has always printed, whichever kind the object turned out to be,
/// except that the colour is not in it: a template says nothing about a terminal. A hash is written
/// as `blake3:<hex>` in the data, so the name in front is trimmed off where a line has no room for
/// it, which is how the line was always written.
pub const DEFAULT_FORMAT: &str = r#"{% if object.kind == "creator" %}{{ object.text }}{% elif object.kind == "message" %}{{ object.text }}{% elif object.kind == "variant" %}{{ object.hash | replace("blake3:", "") }} -> {{ object.base_version | replace("blake3:", "") }} (store:{{ object.storage | replace("blake3:", "") }}){% if object.join %} (join:{{ object.join | replace("blake3:", "") }}){% endif %}{% else %}{% if object.number is none %}?{% else %}{{ object.number }}{% endif %}:{{ object.hash | replace("blake3:", "") }} -> {{ object.variant | replace("blake3:", "") }}{% endif %}"#;

#[help(buffer)]
pub fn help_vcs_index_read(_: EntryVcsIndexRead, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("vcs_index_read.help"),
            "rola vcs-index"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryVcsIndexRead)]
pub fn desc_vcs_index_read() -> Description {
    t!("vcs_index_read.description").to_string().into()
}

/// Completes what `rola vcs-index read` can be given next.
///
/// Any object the index holds can be read, so every hash it keeps is offered.
#[completion(EntryVcsIndexRead)]
pub fn complete_vcs_index_read(ctx: ShellContext, index: &mut LazyRes<ResVCSIndex>) -> Suggest {
    if typing_flag(&ctx) || positional(&ctx, "read") != 0 {
        return suggest!();
    }

    offer(
        &ctx,
        index_hashes(index.get_ref().as_ref(), IndexObject::Any),
    )
}

/// Reads one index object
///
/// A Creator or a Message is printed as its text. A Variant is printed the way `ls-variants`
/// prints it, and a Version the way `ls-versions` prints it.
///
/// # Errors
///
/// Renders [`ErrorVcsIndexNoIndex`] when the run is nowhere an index is,
/// [`ErrorVcsIndexHash`](crate::vcs_index::ErrorVcsIndexHash) when the hash does not read, and [`ErrorVcsIndexRead`] when the object
/// could not be read.
#[command(node = "vcs-index.read", entry = EntryVcsIndexRead)]
pub fn vcs_index_read(args: EntryVcsIndexRead, format: &mut ResFormat) -> Next {
    let hash = match args
        .pick_or_route(arg![String], || {
            ErrorVcsIndexArgument {
                argument: "HASH".to_owned(),
            }
            .to_chain()
        })
        .to_result()
    {
        Ok(hash) => hash,
        Err(next) => return next,
    };

    format.default_template(DEFAULT_FORMAT);
    StateVcsIndexRead { hash }.into()
}

/// The state a read starts in: the hash it names.
#[derive(Grouped)]
pub struct StateVcsIndexRead {
    /// The hash of the object to read.
    hash: String,
}

#[chain(routeify)]
pub fn handle_vcs_index_read(
    state: StateVcsIndexRead,
    index: &mut LazyRes<ResVCSIndex>,
    format: &mut ResFormat,
) -> Next {
    let StateVcsIndexRead { hash } = state;
    let Some(index) = index.get_ref().as_ref() else {
        return ErrorVcsIndexNoIndex.into();
    };
    let key = match hash_of(&hash, || index_keys(Some(index), IndexObject::Any)) {
        Ok(key) => key,
        Err(error) => return error.into(),
    };
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(error) => return error.into(),
    };

    let object = match runtime.block_on(index.read(key)) {
        Ok(object) => object,
        Err(error) => {
            return ErrorVcsIndexRead {
                cause: error.reason(),
            }
            .into();
        }
    };

    // The number is the index's to work out, and only a Version has one: it costs a trace of the
    // chain, so it is asked for the one object rather than for every one a listing names.
    let number = match &object {
        VCSIndexObject::Version(version) => runtime.block_on(index.version_num(version)).ok(),
        _ => None,
    };

    let view = view_of(object, number);
    format.set(
        "object",
        vec![serde_json::to_value(&view).unwrap_or_default()],
    );

    ResultVcsIndexRead { object: view }.into()
}

/// Result: what the object was.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultVcsIndexRead {
    /// The object, by the kind it turned out to be.
    pub object: ReadObject,
}

#[renderer(buffer)]
pub fn render_result_vcs_index_read(
    result: ResultVcsIndexRead,
    format: &ResFormat,
    ec: &mut ResExitCode,
) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    if let Some(drawn) = format.drawn() {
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
        r_println!("{}", line_of(&result.object));
    }
}

/// The object as the one line a listing prints it on.
pub fn line_of(object: &ReadObject) -> String {
    match object {
        ReadObject::Creator { text } | ReadObject::Message { text } => text.clone(),
        ReadObject::Variant {
            hash,
            base_version,
            storage,
            join,
        } => format!(
            "{} -> {}{}",
            hash.hex(),
            base_version.hex(),
            variant_tail(storage.digest(), join.as_ref().map(Key::digest)),
        ),
        ReadObject::Version {
            number,
            hash,
            variant,
        } => format!(
            "{}:{} -> {}",
            number.map_or_else(|| "?".to_owned(), |number| number.to_string()),
            hash.hex(),
            variant.hex(),
        ),
    }
}
