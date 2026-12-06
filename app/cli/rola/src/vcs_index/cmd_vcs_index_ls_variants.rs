//! The `rola vcs-index ls-variants` command: list the variants an index holds.
//!
//! One line a variant: its hash, the base version's hash, and the joined variant's when it is a
//! merge. The base version's number is not worked out here, that costs a trace of the chain for
//! every variant, so it is left to [`vcs_index_read`](crate::vcs_index::cmd_vcs_index_read), which
//! works it out for one.

use librorolala::storage::Key;
use librorolala::vcs::{VCSIndexObject, VCSWrite as _, Variant, Version};
use mingling::{
    Grouped, LazyRes, StructuralData, Suggest,
    macros::{
        buffer, chain, command, completion, empty_result, help, metadata, r_eprintln, r_print,
        r_println, render_each, renderer, routeify, suggest,
    },
    metadata::Description,
    res::ResExitCode,
};
use rorolala_cli_setups::ResVCSIndex;
use rorolala_errors::Failure as _;
use rorolala_utils_cli_theme::{Column, Role, Table, err_line, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::exit_codes::{EC_ERR_FORMAT, EC_HELP};
use crate::format::ResFormat;
use crate::hash::hash_head;
use crate::table;
use crate::vcs_index::{ErrorVcsIndexNoIndex, ErrorVcsIndexRead, hex, runtime, variant_tail};

#[help(buffer)]
pub fn help_vcs_index_ls_variants(_: EntryVcsIndexLsVariants, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("vcs_index_ls_variants.help"),
            "rola vcs-index"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryVcsIndexLsVariants)]
pub fn desc_vcs_index_ls_variants() -> Description {
    t!("vcs_index_ls_variants.description").to_string().into()
}

/// Lists the variants the index holds
///
/// One per line: the variant's hash, the base version's hash, and the joined variant's hash when
/// it is a merge. The base version's number is not worked out, that costs a trace of the chain
/// for every variant, so it is not printed here; `rola vcs-index read` works it out for one.
///
/// # Errors
///
/// Renders [`ErrorVcsIndexNoIndex`] when the run is nowhere an index is, and
/// [`ErrorVcsIndexRead`] when the index could not be read.
#[command(node = "vcs-index.ls-variants")]
pub fn vcs_index_ls_variants() -> StateVcsIndexLsVariants {
    StateVcsIndexLsVariants
}

/// The state a listing of the variants starts in.
#[derive(Grouped)]
pub struct StateVcsIndexLsVariants;

#[chain(routeify)]
pub fn handle_vcs_index_ls_variants(
    _state: StateVcsIndexLsVariants,
    index: &mut LazyRes<ResVCSIndex>,
    format: &mut ResFormat,
) -> Next {
    let Some(index) = index.get_ref().as_ref() else {
        return ErrorVcsIndexNoIndex.into();
    };
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(error) => return error.into(),
    };

    let objects = match runtime.block_on(index.read_objects()) {
        Ok(objects) => objects,
        Err(error) => {
            return ErrorVcsIndexRead {
                cause: error.reason(),
            }
            .into();
        }
    };

    let mut variants = Vec::new();
    let mut published = Vec::new();
    for (key, object) in objects {
        let VCSIndexObject::Variant(variant) = object else {
            continue;
        };

        let version = runtime
            .block_on(index.read(Key::new(*variant.base_version())))
            .ok()
            .and_then(|object| object.expect_version().ok());
        if !format.is_structured() {
            published.push(serde_json::json!({
                "hash": key.hex(),
                "variant": &variant,
                "version": &version,
            }));
        }
        variants.push(ItemVariant { variant, version });
    }

    if format.is_structured() {
        render_each!(&variants);

        return empty_result!();
    }

    format.set("variants", published);

    ResultVcsIndexLsVariants { variants }.into()
}

/// One variant, with the version it is based on when it can be read.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct ItemVariant {
    /// The variant.
    variant: Variant,
    /// The version it is based on, when one is stored.
    version: Option<Version>,
}

/// What one variant is drawn as, in the plain listing and in the stream's fallback.
#[renderer(buffer)]
pub fn render_item_variant(item: ItemVariant) {
    let variant = item.variant.hash().hex();
    let base = hex(item.variant.base_version());

    r_println!(
        "{} -> {}{}",
        Role::Revision.paint(hash_head(&variant)),
        Role::Revision.paint(hash_head(&base)),
        variant_tail(item.variant.storage_hash(), item.variant.join())
    );
}

/// Result: the variants the index holds.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultVcsIndexLsVariants {
    /// The variants.
    variants: Vec<ItemVariant>,
}

#[renderer(buffer)]
pub fn render_result_vcs_index_ls_variants(
    result: ResultVcsIndexLsVariants,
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
    } else if result.variants.is_empty() {
        return mingling::RenderResult::default();
    } else {
        let mut drawn = Table::new([
            Column::auto(t!("common.table.variant")),
            Column::auto(t!("common.table.base")),
            Column::auto(t!("common.table.storage")),
            Column::auto(t!("common.table.join")),
        ]);

        for item in &result.variants {
            let variant = item.variant.hash().hex();
            let base = hex(item.variant.base_version());
            let storage = hex(item.variant.storage_hash());
            let join = item
                .variant
                .join()
                .map_or_else(table::dash, |join| table::revision(&hex(join)));

            drawn.row([
                table::revision(&variant),
                table::revision(&base),
                table::content(&storage),
                join,
            ]);
        }

        r_println!("{}", drawn.render());
    }
}

/// Completes what `rola vcs-index ls-variants` can be given next.
///
/// The listing names nothing, so there is nothing to offer.
#[completion(EntryVcsIndexLsVariants)]
pub fn complete_vcs_index_ls_variants() -> Suggest {
    suggest!()
}
