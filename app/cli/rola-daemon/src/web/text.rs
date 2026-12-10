//! The words every page is drawn with.
//!
//! They are read once, when the listener starts, so a page request does no translation of its own
//! and every page of one run is drawn in the language the run started in.

use rust_i18n::t;

/// The keys a page names, with the field each is kept in.
macro_rules! web_text {
    ($( $field:ident = $key:literal ),+ $(,)?) => {
        /// The words a page is drawn with, in the run's language.
        #[derive(Debug, Clone)]
        pub struct WebText {
            /// The language these words are in, for the page's `lang`.
            pub(crate) lang: String,
            $(
                pub(crate) $field: String,
            )+
        }

        impl WebText {
            /// Reads every word in the run's language.
            pub fn load() -> Self {
                Self {
                    lang: rust_i18n::locale().to_string(),
                    $(
                        $field: t!($key).to_string(),
                    )+
                }
            }
        }
    };
}

web_text! {
    brand = "web.brand",
    skip = "web.skip",
    read_only = "web.read_only",
    theme_light = "web.theme.light",
    theme_dark = "web.theme.dark",
    tab_layout = "web.tab.layout",
    tab_members = "web.tab.members",
    tab_index = "web.tab.index",
    entry_entry = "web.entry.entry",
    entry_versions = "web.entry.versions",
    entry_tree = "web.entry.tree",
    namespaces = "web.namespaces",
    vault_name = "web.vault.name",
    vault_admins = "web.vault.admins",
    vault_unreachable = "web.vault.unreachable",
    col_namespace = "web.col.namespace",
    col_vault = "web.col.vault",
    col_description = "web.col.description",
    col_admins = "web.col.admins",
    col_path = "web.col.path",
    col_kind = "web.col.kind",
    col_owner = "web.col.owner",
    col_version = "web.col.version",
    col_uuid = "web.col.uuid",
    col_preference = "web.col.preference",
    col_number = "web.col.number",
    col_variant = "web.col.variant",
    col_creator = "web.col.creator",
    col_message = "web.col.message",
    col_base = "web.col.base",
    col_join = "web.col.join",
    col_storage = "web.col.storage",
    col_node = "web.col.node",
    col_entry = "web.col.entry",
    col_points_to = "web.col.points_to",
    col_referenced_by = "web.col.referenced_by",
    col_entries = "web.col.entries",
    col_root_of = "web.col.root_of",
    col_text = "web.col.text",
    field_path = "web.field.path",
    field_uuid = "web.field.uuid",
    field_kind = "web.field.kind",
    field_owner = "web.field.owner",
    field_version = "web.field.version",
    field_description = "web.field.description",
    field_preference = "web.field.preference",
    field_content = "web.field.content",
    kind_file = "web.kind.file",
    kind_tree = "web.kind.tree",
    kind_directory = "web.kind.directory",
    kind_symlink = "web.kind.symlink",
    kind_entry = "web.kind.entry",
    owner_all = "web.owner.all",
    owner_free = "web.owner.free",
    orphans = "web.orphans",
    members_title = "web.members.title",
    members_member = "web.members.member",
    members_free = "web.members.free",
    members_no_holder = "web.members.no_holder",
    members_admin = "web.members.admin",
    members_empty = "web.members.empty",
    layout_empty = "web.layout.empty",
    index_title = "web.index.title",
    index_versions = "web.index.versions",
    index_variants = "web.index.variants",
    index_creators = "web.index.creators",
    index_messages = "web.index.messages",
    index_storage = "web.index.storage",
    index_manifests = "web.index.manifests",
    index_trees = "web.index.trees",
    index_empty = "web.index.empty",
    versions_unjoined = "web.versions.unjoined",
    versions_based_on = "web.versions.based_on",
    versions_empty = "web.versions.empty",
    tree_empty = "web.tree.empty",
    root = "web.root",
    none = "web.none",
    unknown = "web.unknown",
    err_namespaces = "web.err.namespaces",
    err_layout = "web.err.layout",
    err_index = "web.err.index",
    err_storage = "web.err.storage",
    err_tree = "web.err.tree",
    err_not_found = "web.err.not_found",
    err_title = "web.err.title",
    err_not_found_help = "web.err.not_found_help",
}
