//! `layout-remote`: fetching a Vault's Layout, and taking and letting go of an entry.
//!
//! A program rather than a set of tests cargo runs, for the same reason the rest of them are: it
//! makes a place to work in, keeps accounts, binds a Vault, puts an entry in the Vault's Layout,
//! serves the Vault, and then works the commands these exist for.
//!
//! What is checked is that a fetch brings the Vault's Layout here as a copy rather than moving it,
//! that the copy is what the reading commands answer from, including when there is no copy, and
//! that taking and letting go of an entry is written on the Vault and in the copy beside it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use librorolala::layout::{EntryKind, Layout, LayoutPath, MutableData};
use librorolala::storage::{Key, store_file};
use librorolala::vault::{INDEX_DIR, KEYS_DIR, LAYOUT_DIR, Vault};
use librorolala::vcs::{ComputeBlake3 as _, Creator, Message, VCSIndex, Version};
use librorolala::workspace::{Workspace, locate_workspace};
use rorolala_utils_sandbox::{Guard, Serving, command, run, serve};
use uuid::Uuid;

/// The port the Vault serves on.
const PORT: u16 = 7941;

/// The namespace the Vault is registered under.
const NAMESPACE: &str = "vault";

/// The account the work acts as first, and the one it is handed to after.
const ALICE: &str = "alice";
const BOB: &str = "bob";

/// The name the Workspace knows the Vault by.
const VAULT_NAME: &str = "origin";

/// The entry the Vault's Layout holds, and one it does not.
const ENTRY: Uuid = Uuid::from_u128(0x42);
const GONE: Uuid = Uuid::from_u128(0x99);

/// The entry the Vault holds with content behind it, and the path a bring lands it at.
const BROUGHT: Uuid = Uuid::from_u128(0x43);
const BROUGHT_PATH: &str = "bring.psd";

/// What the Vault keeps for [`BROUGHT`], which what a bring writes has to be.
const BROUGHT_CONTENT: &[u8] = b"the content the Vault kept for the bring";

/// How long the Vault is waited for before it is given up on.
const STARTUP: Duration = Duration::from_secs(10);

#[tokio::main]
async fn main() {
    let sandbox = Guard::new("layout-remote");
    let data = sandbox.join("data");
    let root = sandbox.join("root");
    let workspace = sandbox.join("ws");

    serveable(&root);

    Workspace::create(&workspace)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", workspace.display()));
    // A Workspace is made with its one Layout, and what this works in is that one: a Vault's Layout
    // is the read-only copy a fetch brings here, not a place to work.
    let auth = workspace.join(".rola").join("auth");
    for name in [ALICE, BOB] {
        pair(&auth, name);
        publish(&auth, &root, name);
    }

    // The Vault's Layout holds an entry, held by nobody. It is written before the Vault is served,
    // so what a fetch brings is what was put there and not a Layout that happened to be empty.
    let vault_layout = Layout::open(root.join(LAYOUT_DIR)).expect("the Vault's Layout");
    vault_layout
        .create_entry(ENTRY, MutableData::new(None, [7; 32], "a file".to_owned()))
        .expect("an entry");
    vault_layout
        .create_path(&LayoutPath::new("a.psd").unwrap(), ENTRY)
        .expect("a path");

    // A fetch moves a version and its index objects, and a bring writes a file only when the
    // content the version points at is in the Vault's store. This entry is made the way a
    // recording makes one: the content goes into the Vault's store, the creator, the message, the
    // variant and the version that name it go into the Vault's index, and only then does the
    // Layout name the version. It is written before the Vault is served, so what a fetch and a
    // bring read is what was put there.
    fs::write(root.join(BROUGHT_PATH), BROUGHT_CONTENT).expect("the content to bring");

    let vault = Vault::at(root.as_path());
    let store = vault.get_current_rola_storage().expect("the Vault's store");
    let stored = store_file(&store, root.join(BROUGHT_PATH))
        .await
        .expect("the content in the Vault's store");

    let creator = Creator::try_from(ALICE).expect("a creator");
    let message = Message::try_from("the entry a bring carries").expect("a message");
    let variant = Version::root().new_variant(
        *stored.digest(),
        creator.compute_blake3(),
        message.compute_blake3(),
    );
    let version = variant.new_version();

    let index = VCSIndex::create(root.join(INDEX_DIR));
    index.write(creator).await.expect("the creator");
    index.write(message).await.expect("the message");
    index.write(variant).await.expect("the variant");

    let version_hash = version.compute_blake3();
    index.write(version).await.expect("the version");

    vault_layout
        .create_entry(
            BROUGHT,
            MutableData::new(None, version_hash, "a file with content".to_owned()),
        )
        .expect("an entry with content");
    vault_layout
        .create_path(&LayoutPath::new(BROUGHT_PATH).unwrap(), BROUGHT)
        .expect("a path to bring");

    run(&mut client(&workspace, &data, &["account", ALICE])).expect_success();
    run(&mut client(
        &workspace,
        &data,
        &["vault", "bind", VAULT_NAME, &address(PORT)],
    ))
    .expect_success();

    // `--remote` reads the Vault the Layout being worked in tracks, so the read below has to name one
    // before it can be refused for having no copy of it. The Vault is not serving yet, which is what
    // makes "no copy" the answer rather than "nothing tracks".
    run(&mut client(
        &workspace,
        &data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    let entry = ENTRY.to_string();
    let gone = GONE.to_string();
    let mut checked = Checked::default();

    // Before anything is fetched there is no copy, and the reading commands say so rather than
    // reaching for a Vault, the Vault is not even serving yet.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "read-ownership", VAULT_NAME, &entry],
    ));
    checked.wants(
        "reading with no copy is refused",
        said.code == Some(192) && said.stderr.contains("has not been fetched"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "ls-ownership", VAULT_NAME],
    ));
    checked.wants(
        "listing with no copy is refused",
        said.code == Some(192),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A Vault's Layout is named `NAME@VAULT`, and reading one that was never fetched is refused the
    // same way whether it is a listing or an entry query.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "entries", "--remote"],
    ));
    checked.wants(
        "querying an unfetched Vault Layout is refused",
        said.code == Some(192),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // What is kept under a name is kept under a name: an address is not one.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", &address(PORT)],
    ));
    checked.wants(
        "fetching by address is refused",
        said.code == Some(71),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let serving = serve_vault(&data, &root, PORT);

    // A fetch brings the Vault's Layout here. What comes back says so, and what is on disk is a
    // Layout of the Workspace's own that holds the entry the Vault holds.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", VAULT_NAME],
    ));
    checked.wants(
        "the Vault's Layout is fetched",
        said.success() && said.stdout.contains("readonly-layouts"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let copied = Layout::open(fetched_copy(&workspace, VAULT_NAME)).expect("the fetched copy");
    checked.wants(
        "the fetched copy is a Layout holding what the Vault held",
        copied.entry(ENTRY).is_some()
            && copied.id_of(&LayoutPath::new("a.psd").unwrap()) == Some(ENTRY),
        "the copy did not hold the entry the Vault held",
    );

    // The copy is what a name written `NAME@VAULT` reads, so the query commands reach it too.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "entries", "--remote"],
    ));
    checked.wants(
        "a Vault Layout is queried through NAME@VAULT",
        said.success()
            && clean(&said.stdout).contains("a.psd")
            && said.stdout.contains(&short(&ENTRY)),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // Asking after one entry answers whether the Vault has deprecated it: it has not, yet.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "entries",
            "--remote",
            "--uuid",
            &entry,
            "--json",
        ],
    ));
    checked.wants(
        "an entry the Vault has not deprecated says so",
        said.success() && said.stdout.contains("\"deprecated\":false"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "entries",
            "--remote",
            "--uuid",
            &gone,
            "--json",
        ],
    ));
    checked.wants(
        "asking after an entry the Layout does not name lists nothing",
        said.success() && said.stdout.trim().is_empty(),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A name that looks like a copy is an unknown name now: `--layout` names a Layout of the
    // Workspace's own, and a place reads a Vault's own with `--remote`. Writing one as the other is
    // answered as a name no Layout goes by rather than as a Layout that cannot be written.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "create",
            "a.psd",
            &gone,
            "--layout",
            "truth@origin",
        ],
    ));
    checked.wants(
        "a compound name is an unknown name to a command that writes",
        said.code == Some(11) && clean(&said.stderr).contains("nothing by that name"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // An entry nobody holds reads as nobody's, from the copy.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "read-ownership", VAULT_NAME, &entry],
    ));
    checked.wants(
        "an unheld entry reads as held by nobody",
        said.success() && clean(&said.stdout).contains("held by nobody"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // Taking it names this account, on the Vault and in the copy beside it.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "req-ownership", VAULT_NAME, &entry],
    ));
    checked.wants(
        "an unheld entry is taken",
        said.success() && clean(&said.stdout).contains(ALICE),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    checked.wants(
        "the Vault names the account that took the entry",
        vault_owner(&root) == Some(ALICE.to_owned()),
        "the Vault's Layout did not name the taker",
    );
    checked.wants(
        "the copy names the account that took the entry",
        Layout::open(fetched_copy(&workspace, VAULT_NAME))
            .expect("the fetched copy")
            .entry(ENTRY)
            .and_then(|data| data.owner().map(str::to_owned))
            == Some(ALICE.to_owned()),
        "the copy did not follow the Vault",
    );

    // Another account cannot take what is held, and nothing changes when it tries.
    run(&mut client(&workspace, &data, &["account", BOB])).expect_success();
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "req-ownership", VAULT_NAME, &entry],
    ));
    checked.wants(
        "an entry another account holds cannot be taken",
        said.code == Some(193) && clean(&said.stderr).contains(ALICE),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "read-ownership", VAULT_NAME, &entry],
    ));
    checked.wants(
        "the holder is unchanged by a refusal",
        said.success() && clean(&said.stdout).contains(ALICE),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // What the copy lists is every entry the Vault's Layout names, with its holder.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "ls-ownership", VAULT_NAME, "--json"],
    ));
    checked.wants(
        "listing as a program names every entry and its holder",
        said.success() && said.stdout.contains(&entry) && said.stdout.contains(ALICE),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // Letting go is the holder's to do, and the Vault and the copy both end up naming nobody.
    run(&mut client(&workspace, &data, &["account", ALICE])).expect_success();
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "giveup-ownership", VAULT_NAME, &entry],
    ));
    checked.wants(
        "the holder lets the entry go",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    checked.wants(
        "the Vault names nobody after a give-up",
        vault_owner(&root).is_none(),
        "the Vault still named a holder",
    );
    checked.wants(
        "the copy names nobody after a give-up",
        Layout::open(fetched_copy(&workspace, VAULT_NAME))
            .expect("the fetched copy")
            .entry(ENTRY)
            .and_then(|data| data.owner().map(str::to_owned))
            .is_none(),
        "the copy still named a holder",
    );

    // An entry the Vault does not hold is told apart from one it holds and nobody owns, and from
    // one the copy does not name.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "req-ownership", VAULT_NAME, &gone],
    ));
    checked.wants(
        "taking an entry the Vault does not hold is refused",
        said.code == Some(192) && clean(&said.stderr).contains("holds no entry"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "read-ownership", VAULT_NAME, &gone],
    ));
    checked.wants(
        "reading an entry the copy does not name is refused",
        said.code == Some(192) && clean(&said.stderr).contains("names no entry"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // The section above takes `ENTRY` and lets it go, and every check below reads the entry state
    // it left; a bring fetches the Vault's Layout again and would put this section between a claim
    // and what that claim was checked against. It runs here, after those checks and before `ENTRY`
    // is taken again, and it moves the ownership of an entry of its own, so what it changes is
    // `bring.psd` alone. The whole-tree `status` below is clean because nothing else has been
    // recorded in the tree yet, which is true here and nowhere later, since the sections after this
    // one give the tree work.
    //
    // A bring reads the Vault its Layout tracks, and the section above only bound the Vault and
    // fetched it: tracking is what a sync and a bring read rather than what a fetch sets, so it is
    // named here. The later section names it again, which is the same state set twice.
    run(&mut client(
        &workspace,
        &data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    let brought = BROUGHT.to_string();

    // What an offline bring is checked on is that the content is here, not the entry: a bring writes
    // the copy, the index, the content and the record in one run, so what it recorded is taken out
    // again and the offline run has to write the file back from the store alone. The Vault is
    // stopped before it, so a run that reached for it would fail rather than quietly pass.
    run(&mut client(&workspace, &data, &["bring", BROUGHT_PATH])).expect_success();
    run(&mut client(
        &workspace,
        &data,
        &["layout", "entry", "remove", &brought],
    ))
    .expect_success();
    fs::remove_file(workspace.join(BROUGHT_PATH)).expect("the brought file is taken away");

    serving.stop();

    let said = run(&mut client(
        &workspace,
        &data,
        &["bring", "--offline", BROUGHT_PATH],
    ));
    checked.wants(
        "an offline bring writes the content the store already holds",
        said.success()
            && fs::read(workspace.join(BROUGHT_PATH))
                .is_ok_and(|content| content == BROUGHT_CONTENT)
            && clean(&said.stdout).contains("1 entries brought in")
            && clean(&said.stdout).contains("0 failed"),
        &format!(
            "it ended with {:?}, said {:?} on stdout and {:?} on stderr, and the tree holds {:?}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim(),
            fs::read(workspace.join(BROUGHT_PATH))
        ),
    );

    // What the rest of the suite asks of the Vault is asked of it serving again.
    let serving = serve_vault(&data, &root, PORT);

    checked.wants(
        "the Layout names what the bring put here",
        Layout::open(workspace.join(".rola/layout"))
            .expect("the Layout being worked in")
            .id_of(&LayoutPath::new(BROUGHT_PATH).unwrap())
            == Some(BROUGHT),
        "the Layout does not name what came in",
    );

    let said = run(&mut client(&workspace, &data, &["status"]));
    checked.wants(
        "a file just brought in is clean",
        said.success() && clean(&said.stdout).contains("nothing unrecorded"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            clean(&said.stdout)
        ),
    );

    // The Vault names nobody as the holder and the bring has put this side at the version the Vault
    // names, which is what `hold` reads before it writes.
    let said = run(&mut client(&workspace, &data, &["hold", BROUGHT_PATH]));
    checked.wants(
        "a brought file nobody holds is claimed",
        said.success() && vault_owner_of(&root, BROUGHT).as_deref() == Some(ALICE),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, BROUGHT)
        ),
    );
    checked.wants(
        "the claim is summarised",
        clean(&said.stdout).contains("entries now held by you"),
        &format!("it said {:?}", clean(&said.stdout)),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "read-ownership", VAULT_NAME, &brought],
    ));
    checked.wants(
        "reading the brought file names the account that holds it",
        said.success() && clean(&said.stdout).contains(ALICE),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    checked.wants(
        "the copy names the account that holds the brought file",
        Layout::open(fetched_copy(&workspace, VAULT_NAME))
            .expect("the fetched copy")
            .entry(BROUGHT)
            .and_then(|data| data.owner().map(str::to_owned))
            == Some(ALICE.to_owned()),
        "the copy did not follow the Vault",
    );

    let said = run(&mut client(&workspace, &data, &["giveup", BROUGHT_PATH]));
    checked.wants(
        "the account that holds a brought file lets it go",
        said.success() && vault_owner_of(&root, BROUGHT).is_none(),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, BROUGHT)
        ),
    );
    checked.wants(
        "the release is summarised",
        clean(&said.stdout).contains("entries no longer held"),
        &format!("it said {:?}", clean(&said.stdout)),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "read-ownership", VAULT_NAME, &brought],
    ));
    checked.wants(
        "the brought file is held by nobody after a give-up",
        said.success() && clean(&said.stdout).contains("held by nobody"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    checked.wants(
        "the copy names nobody after the brought file is let go",
        Layout::open(fetched_copy(&workspace, VAULT_NAME))
            .expect("the fetched copy")
            .entry(BROUGHT)
            .and_then(|data| data.owner().map(str::to_owned))
            .is_none(),
        "the copy still named a holder",
    );

    // Locating and deprecating are a move of the path in the Vault's Layout: take the entry again,
    // then move it under the deprecated marker.
    run(&mut client(
        &workspace,
        &data,
        &["layout", "req-ownership", VAULT_NAME, &entry],
    ))
    .expect_success();

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            "a.psd",
            "@/removed/a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "a holder moves a path in the Vault's Layout",
        said.success() && vault_path(&root).as_deref() == Some("@/removed/a.psd"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );
    checked.wants(
        "the copy follows the path the Vault moved",
        Layout::open(fetched_copy(&workspace, VAULT_NAME))
            .expect("the fetched copy")
            .id_of(&LayoutPath::new("@/removed/a.psd").unwrap())
            == Some(ENTRY),
        "the copy did not follow the move",
    );

    // And the same entry now reads as deprecated, which is what the marker is for.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "entries",
            "--remote",
            "--uuid",
            &entry,
            "--json",
        ],
    ));
    checked.wants(
        "an entry the Vault deprecated says so",
        said.success() && said.stdout.contains("\"deprecated\":true"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A move changes where an entry is rather than who holds it: an account that holds neither the
    // entry nor the Vault may make one.
    run(&mut client(&workspace, &data, &["account", BOB])).expect_success();
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            "@/removed/a.psd",
            "a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "a member who does not hold the entry may move it",
        said.success() && vault_path(&root).as_deref() == Some("a.psd"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A soft delete is the move above with the target worked out by the writer: the path lands under
    // `@/removed/<date>/`, dated in UTC, and an account that holds nothing may still make it.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "a.psd",
            "--soft",
            "--remote",
        ],
    ));
    let archived = vault_path(&root).unwrap_or_default();
    checked.wants(
        "a member who does not hold the entry may archive it",
        said.success() && archived.starts_with("@/removed/") && archived.ends_with("/a.psd"),
        &format!(
            "it ended with {:?} and the Vault names {:?}: {}",
            said.code,
            archived,
            said.stderr.trim()
        ),
    );
    checked.wants(
        "the copy follows the path the Vault archived",
        Layout::open(fetched_copy(&workspace, VAULT_NAME))
            .expect("the fetched copy")
            .id_of(&LayoutPath::new(&archived).unwrap())
            == Some(ENTRY),
        "the copy did not follow the archive",
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            &archived,
            "--soft",
            "--remote",
        ],
    ));
    checked.wants(
        "a path already under the archive is not archived again",
        said.code == Some(191),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // Back where it was, so what the checks after this one read is the entry they were written for.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            &archived,
            "a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "the archived path is moved back out of the archive",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // Put it back under the marker, since what the checks after this one read is the deprecated
    // entry they were written for; the account doing it still holds nothing.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            "a.psd",
            "@/removed/a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "a move under the deprecated marker is a move like any other",
        said.success() && vault_path(&root).as_deref() == Some("@/removed/a.psd"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A move that cannot be made says which way, and `@` is reserved for the two markers.
    run(&mut client(&workspace, &data, &["account", ALICE])).expect_success();

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            "nowhere.psd",
            "Models/nowhere.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "moving a path the Vault does not name is not found",
        said.code == Some(11),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            "@/removed/a.psd",
            "@/archive/a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "a marker the design does not name is refused",
        said.code == Some(191),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            "@/removed/a.psd",
            "@/removed/a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "moving a path onto itself is already taken",
        said.code == Some(10),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // An entry the Vault still names the old way is migrated by moving it under `@/`: `#` is not a
    // marker any more, so such a path reads as an ordinary located one, and this move is what
    // changes that. What it is at afterwards is what a `@/new/...` entry is at all along.
    let aged = Uuid::from_u128(0xa1);
    let old = "#/new/aged.psd@a1b2c3d";
    let vault = Layout::open(root.join(LAYOUT_DIR)).expect("the Vault's Layout");
    vault
        .create_entry(
            aged,
            MutableData::new(Some(ALICE.to_owned()), [1; 32], String::new()),
        )
        .expect("an entry");
    vault
        .create_path(&LayoutPath::new(old).unwrap(), aged)
        .expect("an old-style path");

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "move",
            old,
            "@/new/aged.psd@a1b2c3d",
            "--remote",
        ],
    ));
    checked.wants(
        "an entry the Vault names the old way is moved under @/",
        said.success() && vault_path_of(&root, aged).as_deref() == Some("@/new/aged.psd@a1b2c3d"),
        &format!(
            "it ended with {:?}, said {:?}, and it is at {:?}",
            said.code,
            said.stderr.trim(),
            vault_path_of(&root, aged)
        ),
    );

    // A sync is about the Layout being worked in and the Vault it tracks: name the Vault, then a
    // `--dry-run` makes the plan from what the Vault holds and changes nothing.
    run(&mut client(
        &workspace,
        &data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    let said = run(&mut client(
        &workspace,
        &data,
        &["sync", "--dry-run", "--json"],
    ));
    checked.wants(
        "a dry run plans one entry from the Vault alone",
        said.success()
            && said.stdout.contains("\"layout\":\"main\"")
            && said.stdout.contains("\"vault\":\"origin\"")
            && said.stdout.contains("\"remote_only\"")
            && said.stdout.contains("\"deprecated\":true"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A file tracked here and not in the Vault goes up at the path it is tracked under.
    let fresh: Uuid = Uuid::from_u128(0xaa);
    let version = "33".repeat(32);
    run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "entry",
            "create",
            &fresh.to_string(),
            &version,
            "--owner",
            ALICE,
        ],
    ))
    .expect_success();
    run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "create",
            "art/hero.psd",
            &fresh.to_string(),
        ],
    ))
    .expect_success();

    let said = run(&mut client(&workspace, &data, &["sync", "--up-only"]));
    checked.wants(
        "a file only this Layout holds goes up where the work tracks it",
        said.success() && vault_path_of(&root, fresh) == Some("art/hero.psd".to_owned()),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault names {:?}",
            said.code,
            said.stdout.trim(),
            vault_path_of(&root, fresh)
        ),
    );
    checked.wants(
        "the Vault holds what went up",
        vault_owner_of(&root, fresh).as_deref() == Some(ALICE),
        &format!("the Vault holds {:?}", vault_owner_of(&root, fresh)),
    );

    // What the Vault took was written into the fetched copy as it was taken, so a reading command
    // sees the Vault as the run left it rather than as it found it, no fetch of its own needed.
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "entries",
            "--remote",
            "--uuid",
            &fresh.to_string(),
            "--format",
            "{{ entries.path }}",
        ],
    ));
    checked.wants(
        "the fetched copy follows what went up",
        said.success() && said.stdout.contains("art/hero.psd"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A tracked file has a version, not just a name: sending it puts that version in the Vault,
    // and a version the Vault is ahead on comes back down into the tree.
    //
    // The Layout already names `art/hero.psd` from the layout-entry test above, and a name the
    // tree does not hold is what `track` refuses beside: give it something to be, since this run
    // is about the version below rather than that path.
    fs::create_dir_all(workspace.join("art")).expect("the art directory");
    fs::write(workspace.join("art/hero.psd"), b"a placeholder").expect("the placeholder");

    let model = workspace.join("models/hero.psd");
    fs::create_dir_all(model.parent().expect("somewhere to put it")).expect("the model directory");
    fs::write(&model, b"first").expect("the first model");

    run(&mut client(
        &workspace,
        &data,
        &["track", "models/hero.psd", "--message", "the first model"],
    ))
    .expect_success();

    let held = Layout::open(workspace.join(".rola/layout")).expect("the Layout being worked in");
    let (id, first) = held
        .entries()
        .into_iter()
        .find(|(id, _)| {
            held.path_of(*id)
                .is_some_and(|path| path.as_str() == "models/hero.psd")
        })
        .expect("the tracked entry");
    let first = first.version();

    run(&mut client(&workspace, &data, &["sync", "--up-only"])).expect_success();

    fs::write(&model, b"second").expect("the second model");
    run(&mut client(
        &workspace,
        &data,
        &["track", "models/hero.psd", "--message", "the second model"],
    ))
    .expect_success();

    let held = Layout::open(workspace.join(".rola/layout")).expect("the Layout being worked in");
    let second = held.entry(id).expect("the entry").version();

    // The two versions the retrack checks below go back to. They are kept under names of their own
    // because `first` and `second` are `Uuid`s by the time those checks are reached.
    let first_version = first;
    let second_version = second;

    run(&mut client(&workspace, &data, &["sync", "--up-only"])).expect_success();

    // Put this side back at the first version, with the tree matching it, so the Vault is ahead:
    // nothing here has been changed, and what the Vault holds is what a pull should bring.
    let held = Layout::open(workspace.join(".rola/layout")).expect("the Layout being worked in");
    held.update_entry(
        id,
        MutableData::new(Some(ALICE.to_owned()), first, String::new()),
    )
    .expect("the first version");
    fs::write(&model, b"first").expect("the first model again");

    // The reading still remembers the second version as what the Layout agreed with, so the tree
    // is put back to the first version's content and recorded as agreeing with it.
    run(&mut client(
        &workspace,
        &data,
        &["align", "models/hero.psd", "--restore-modify"],
    ))
    .expect_success();

    let said = run(&mut client(
        &workspace,
        &data,
        &["sync", "--down-only", "--json"],
    ));
    checked.wants(
        "a version the Vault is ahead on comes down into the tree",
        said.success()
            && said.stdout.contains("\"received\":1")
            && fs::read(&model).unwrap() == b"second",
        &format!(
            "it ended with {:?}, said {:?}, and the tree holds {:?}",
            said.code,
            said.stdout.trim(),
            fs::read(&model)
        ),
    );
    checked.wants(
        "the Layout follows the version that came down",
        Layout::open(workspace.join(".rola/layout"))
            .expect("the Layout being worked in")
            .entry(id)
            .expect("the entry")
            .version()
            == second,
        "the Layout did not follow the version down",
    );

    // A `Uuid` the Vault holds but this Layout does not is brought in by naming where it goes. In
    // the Layout that already holds it, that is refused; in a Workspace that never did, it is how
    // the file arrives at all, content and all.
    let remote_path = "models/hero.psd";

    // The name a destination that is a directory takes the entry by: the leaf of the Vault's path.
    let leaf = "hero.psd";

    let said = run(&mut client(&workspace, &data, &["bring", remote_path]));
    checked.wants(
        "bringing in what this Layout already holds is refused",
        said.code == Some(240),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["bring", remote_path, "a.psd", "only/one.psd"],
    ));
    checked.wants(
        "several references with a destination that is not a directory are refused",
        said.code == Some(241),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let other = sandbox.join("ws2");
    Workspace::create(&other).expect("a second workspace");

    // The same account, so the Vault admits the run: the keys belong to the Workspace, so they are
    // copied beside the new one rather than made again, a new pair would be a stranger.
    let auth = other.join(".rola/auth");
    fs::create_dir_all(&auth).expect("the second workspace's keys");
    for suffix in ["pem", "pub"] {
        fs::copy(
            workspace.join(format!(".rola/auth/{ALICE}.{suffix}")),
            auth.join(format!("{ALICE}.{suffix}")),
        )
        .expect("the account's key");
    }

    run(&mut client(&other, &data, &["account", ALICE])).expect_success();
    run(&mut client(
        &other,
        &data,
        &["vault", "bind", VAULT_NAME, &address(PORT)],
    ))
    .expect_success();
    run(&mut client(
        &other,
        &data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    // A glob over the Vault's Layout paths reaches the entry by what it is named there, and a
    // destination that is a directory takes it under this Workspace's root by its leaf name.
    let said = run(&mut client(
        &other,
        &data,
        &["bring", "models/*", "./", "--json"],
    ));
    checked.wants(
        "a bring carries what only the Vault holds into a fresh Workspace",
        said.success()
            && fs::read(other.join(leaf)).unwrap() == b"second"
            && said.stdout.contains(&id.to_string()),
        &format!(
            "it ended with {:?}, said {:?}, and the tree holds {:?}",
            said.code,
            said.stdout.trim(),
            fs::read(other.join(leaf))
        ),
    );
    checked.wants(
        "the Layout names what was brought in",
        Layout::open(other.join(".rola/layout"))
            .expect("the second Layout")
            .id_of(&LayoutPath::new(leaf).unwrap())
            == Some(id),
        "the second Layout does not name what came in",
    );

    // A Layout that tracks no Vault has nothing to sync with: the one Layout is the only one there
    // is, so what it tracks is let go of and put back.
    run(&mut client(&workspace, &data, &["layout", "un-track"])).expect_success();

    let said = run(&mut client(&workspace, &data, &["sync", "--dry-run"]));
    checked.wants(
        "a Layout that tracks no Vault has nothing to sync with",
        said.code == Some(230),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(&workspace, &data, &["entries", "--remote"]));
    checked.wants(
        "a Layout that tracks no Vault has no remote to list",
        said.code == Some(190),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    run(&mut client(
        &workspace,
        &data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    // `rola entries` is the listing of the Layout being worked in, in the same shape as
    // `rola layout entries`: the path, the `Uuid`, and the version.
    let said = run(&mut client(&workspace, &data, &["entries"]));
    let same = run(&mut client(&workspace, &data, &["layout", "entries"]));
    checked.wants(
        "`rola entries` is the Layout being worked in, in the same shape as `layout entries`",
        said.success() && said.stdout == same.stdout && !said.stdout.trim().is_empty(),
        &format!(
            "it ended with {:?}, said {:?}, and `layout entries` said {:?}",
            said.code,
            said.stdout.trim(),
            same.stdout.trim()
        ),
    );

    let said = run(&mut client(&workspace, &data, &["entries", "--remote"]));
    let same = run(&mut client(
        &workspace,
        &data,
        &["layout", "entries", "--remote"],
    ));
    checked.wants(
        "`rola entries --remote` is the Vault's own Layout, in the same shape",
        said.success() && said.stdout == same.stdout && said.stdout.contains("@/"),
        &format!(
            "it ended with {:?}, said {:?}, and `layout entries` said {:?}",
            said.code,
            said.stdout.trim(),
            same.stdout.trim()
        ),
    );

    // Nothing is left to send, so a plain run moves only content, and two directions at once is
    // nobody's.
    let said = run(&mut client(&workspace, &data, &["sync", "--json"]));
    checked.wants(
        "a run with nothing to send still moves content",
        said.success()
            && said.stdout.contains("\"applied\":0")
            && said.stdout.contains("\"failed\":[]"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A run says what it is doing while it does it: the fetch and the plan are one bar of two
    // steps, told as records since this run is read by a program rather than watched.
    checked.wants(
        "a run says what it is doing while it does it",
        said.stderr.contains("\"signal\":\"begin\"") && said.stderr.contains("\"total\":2"),
        &format!("it said {:?}", said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["sync", "--up-only", "--down-only", "--dry-run"],
    ));
    checked.wants(
        "two directions at once are refused",
        said.code == Some(231),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A file the fetched copy says another account holds is not this account's to change: what the
    // tree did to it is said first, and recording it is refused unless the run means it.
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .update_entry(
            id,
            MutableData::new(Some(BOB.to_owned()), second, String::new()),
        )
        .expect("another holder");
    run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", VAULT_NAME],
    ))
    .expect_success();

    fs::write(&model, b"third").expect("a change of my own");

    let said = run(&mut client(&workspace, &data, &["status"]));
    checked.wants(
        "a change to a file another account holds is said first",
        said.success()
            && clean(&said.stdout).contains("not yours to make")
            && clean(&said.stdout).contains("models/hero.psd"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            clean(&said.stdout)
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["track", "models/hero.psd", "--message", "mine now"],
    ));
    checked.wants(
        "recording a file another account holds is refused",
        said.code == Some(202),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "track",
            "models/hero.psd",
            "--message",
            "mine now",
            "--force",
        ],
    ));
    checked.wants(
        "a run that means it records the file anyway",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // `hold` and `giveup` are the same ownership the two `layout` commands move, with the gates
    // that make either safe: the Vault is fetched first, what is here has to be what the Vault
    // names and settled, and who holds it has to be who the command expects.
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .update_entry(ENTRY, MutableData::new(None, [7; 32], "a file".to_owned()))
        .expect("nobody holds it");
    run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", VAULT_NAME],
    ))
    .expect_success();

    let held_path = "held.psd";
    let held_version = format!("blake3:{}", "07".repeat(32));
    run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "entry",
            "create",
            &entry,
            &held_version,
            "--owner",
            ALICE,
        ],
    ))
    .expect_success();
    run(&mut client(
        &workspace,
        &data,
        &["layout", "path", "create", held_path, &entry],
    ))
    .expect_success();
    fs::write(workspace.join(held_path), b"held").expect("the held file");

    let said = run(&mut client(&workspace, &data, &["hold", held_path]));
    checked.wants(
        "a file nobody holds is claimed",
        said.success() && vault_owner_of(&root, ENTRY).as_deref() == Some(ALICE),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, ENTRY)
        ),
    );

    let said = run(&mut client(&workspace, &data, &["hold", held_path]));
    checked.wants(
        "claiming what is already held is refused",
        said.code == Some(193),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(&workspace, &data, &["giveup", held_path]));
    checked.wants(
        "a file this account holds is let go of",
        said.success() && vault_owner_of(&root, ENTRY).is_none(),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, ENTRY)
        ),
    );

    let said = run(&mut client(&workspace, &data, &["giveup", held_path]));
    checked.wants(
        "letting go of what nobody holds is refused",
        said.code == Some(193),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // What is here has to be the version the Vault names, and `--force` is what moves past it.
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .update_entry(ENTRY, MutableData::new(None, [8; 32], "a file".to_owned()))
        .expect("another version");
    run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", VAULT_NAME],
    ))
    .expect_success();

    let said = run(&mut client(&workspace, &data, &["hold", held_path]));
    checked.wants(
        "claiming a version the Vault has moved past is refused",
        said.code == Some(193),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["hold", held_path, "--force"],
    ));
    checked.wants(
        "a claim that means it moves past the version",
        said.success() && vault_owner_of(&root, ENTRY).as_deref() == Some(ALICE),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, ENTRY)
        ),
    );

    // Several at once is judged whole before any of it is done, and `.` is the directory the run
    // was made in, so running it inside one names that directory's files and not the whole work.
    let first = Uuid::from_u128(0xba);
    let second = Uuid::from_u128(0xbb);
    let batch = workspace.join("batch");
    fs::create_dir_all(&batch).expect("the batch directory");
    let version = format!("blake3:{}", "09".repeat(32));

    for (uuid, name, owner) in [(first, "a.psd", None), (second, "b.psd", Some(BOB))] {
        Layout::open(root.join(LAYOUT_DIR))
            .expect("the Vault's Layout")
            .create_entry(
                uuid,
                MutableData::new(owner.map(str::to_owned), [9; 32], String::new()),
            )
            .expect("a Vault entry");
        run(&mut client(
            &workspace,
            &data,
            &[
                "layout",
                "entry",
                "create",
                &uuid.to_string(),
                &version,
                "--owner",
                ALICE,
            ],
        ))
        .expect_success();
        run(&mut client(
            &workspace,
            &data,
            &[
                "layout",
                "path",
                "create",
                &format!("batch/{name}"),
                &uuid.to_string(),
            ],
        ))
        .expect_success();
        fs::write(batch.join(name), b"x").expect("the file");
    }

    let said = run(&mut client(&batch, &data, &["hold", "."]));
    checked.wants(
        "a batch with one refusal is refused whole",
        said.code == Some(193)
            && vault_owner_of(&root, first).is_none()
            && vault_owner_of(&root, second).as_deref() == Some(BOB),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}/{:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, first),
            vault_owner_of(&root, second)
        ),
    );

    let said = run(&mut client(
        &batch,
        &data,
        &["hold", ".", "--allow-partial"],
    ));
    checked.wants(
        "a partial claim takes what passes and says what does not",
        said.code == Some(193) && vault_owner_of(&root, first).as_deref() == Some(ALICE),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, first)
        ),
    );

    let said = run(&mut client(
        &batch,
        &data,
        &["giveup", ".", "--allow-partial"],
    ));
    checked.wants(
        "a partial release lets go of what passes and says what does not",
        said.code == Some(193) && vault_owner_of(&root, first).is_none(),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, first)
        ),
    );

    // The Vault's own doors take several `Uuid`s too, and stop at the first they cannot have.
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .update_entry(second, MutableData::new(None, [9; 32], String::new()))
        .expect("nobody holds it");

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "req-ownership",
            VAULT_NAME,
            &first.to_string(),
            &second.to_string(),
        ],
    ));
    checked.wants(
        "the Vault's own door takes several at once",
        said.success()
            && vault_owner_of(&root, first).as_deref() == Some(ALICE)
            && vault_owner_of(&root, second).as_deref() == Some(ALICE),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}/{:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, first),
            vault_owner_of(&root, second)
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "giveup-ownership",
            VAULT_NAME,
            &first.to_string(),
            &second.to_string(),
        ],
    ));
    checked.wants(
        "the Vault's own door lets go of several at once",
        said.success()
            && vault_owner_of(&root, first).is_none()
            && vault_owner_of(&root, second).is_none(),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}/{:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, first),
            vault_owner_of(&root, second)
        ),
    );

    // A lookback says what each version was, who made it and what it says, read from the variant
    // the version points at, and `rola status` draws the same for whatever it is given.
    let version = Layout::open(workspace.join(".rola/layout"))
        .expect("the Layout being worked in")
        .entry(id)
        .expect("the entry")
        .version();
    let version: String = version.iter().map(|byte| format!("{byte:02x}")).collect();

    let said = run(&mut client(
        &workspace,
        &data,
        &["vcs-index", "lookback", &version],
    ));
    checked.wants(
        "a lookback says who made each version and what it says",
        said.success() && said.stdout.contains("alice: mine now"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["vcs-index", "lookback", &version],
    ));
    checked.wants(
        "a lookback draws one line per variant",
        said.success()
            && said
                .stdout
                .lines()
                .filter(|line| !line.trim().is_empty())
                .all(|line| {
                    let line = line.trim_start();
                    line.len() >= 7 && line.chars().take(7).all(|ch| ch.is_ascii_hexdigit())
                }),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd"],
    ));
    checked.wants(
        "status with a path looks back from what the path names",
        said.success() && said.stdout.contains("mine now"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    fs::write(&model, b"fourth").expect("a change nobody recorded");
    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd"],
    ));
    checked.wants(
        "a file with unrecorded changes is drawn being edited",
        said.success() && said.stdout.contains("??"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(&workspace, &data, &["status", "not-a-thing"]));
    checked.wants(
        "a target that names nothing is refused",
        said.code == Some(191),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // `retrack` sets what the entry records: with no target it goes one version back and writes that
    // version's content back over the file with it, so the two agree again. `--only-index` moves the
    // record and leaves the file alone, which is what a run that wants the work on disk untouched
    // asks for.
    //
    // The file is first put back to what the Layout was last known to agree with, so that what the
    // checks below see is the pointer moving and not the file: a file whose bytes never changed is
    // still one the Layout has moved under, and the reading has to be told so rather than left
    // calling the two agreed.
    fs::write(&model, b"third").expect("what the Layout agreed with");
    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd"],
    ));
    checked.wants(
        "a file holding what the Layout names is not being edited",
        said.success() && !said.stdout.contains("??"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let ahead = local_version_of(&workspace, id);

    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", "--only-index"],
    ));
    checked.wants(
        "a retrack moves the pointer one version back",
        said.success() && local_version_of(&workspace, id) == second_version,
        &format!(
            "it ended with {:?}, said {:?}, and the Layout names {:?}",
            said.code,
            said.stdout.trim(),
            local_version_of(&workspace, id)
        ),
    );
    checked.wants(
        "a retrack with `--only-index` leaves the file alone",
        fs::read(&model).unwrap() == b"third",
        &format!("the tree holds {:?}", fs::read(&model)),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd"],
    ));
    checked.wants(
        "a pointer moved off the file is drawn as a change never recorded",
        said.success() && said.stdout.contains("??"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A file with changes the Layout does not name is not something a retrack may write over: what
    // it holds is the run's to record or to discard, and either way it is the run that says so.
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd"],
    ));
    checked.wants(
        "a retrack of a file with unrecorded changes is refused, and both ways on are offered",
        said.code == Some(253)
            && clean(&said.stderr).contains("--force")
            && clean(&said.stderr).contains("--only-index"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // `--force` is the run that means to discard them.
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", "--force"],
    ));
    checked.wants(
        "`--force` switches the content over the changes",
        said.success()
            && local_version_of(&workspace, id) == first_version
            && fs::read(&model).unwrap() == b"first",
        &format!(
            "it ended with {:?}, said {:?}, the Layout names {:?}, and the tree holds {:?}",
            said.code,
            said.stdout.trim(),
            local_version_of(&workspace, id),
            fs::read(&model)
        ),
    );

    // A step count and a version number past an end of the chain are refused rather than clamped.
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", "~5"],
    ));
    checked.wants(
        "a step count past the first version is refused",
        said.code == Some(250),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", "99"],
    ));
    checked.wants(
        "a version number past the newest is refused",
        said.code == Some(250),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A hash the entry cannot walk back to is a jump: a retrack makes one by default, and
    // `--deny-jump` is what refuses it.
    let ahead_hex: String = ahead.iter().map(|byte| format!("{byte:02x}")).collect();
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", &ahead_hex, "--deny-jump"],
    ));
    checked.wants(
        "a hash off the way back is refused when the jump is denied, and the flag is named",
        said.code == Some(250) && clean(&said.stderr).contains("--deny-jump"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", &ahead_hex],
    ));
    checked.wants(
        "a hash off the way back is jumped to by default",
        said.success() && local_version_of(&workspace, id) == ahead,
        &format!(
            "it ended with {:?}, said {:?}, and the Layout names {:?}",
            said.code,
            said.stdout.trim(),
            local_version_of(&workspace, id)
        ),
    );

    // A Vault's name is no longer a target: what a target names is a version, a `Uuid`, or a path of
    // the Vault's own Layout, and a word that is none of them is looked for as a path of that Layout.
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", VAULT_NAME],
    ));
    checked.wants(
        "a Vault's name is not a target, and is read as a path of its Layout",
        said.code == Some(251) && clean(&said.stderr).contains("names no path"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // The version the Vault's own Layout records for the file is a version target like any other:
    // its hash, which is a jump from where the entry stands and is made by default.
    let second_hex: String = second_version
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", &second_hex],
    ));
    checked.wants(
        "the version the Vault records is recorded by its hash, content and all",
        said.success()
            && local_version_of(&workspace, id) == second_version
            && fs::read(&model).unwrap() == b"second",
        &format!(
            "it ended with {:?}, said {:?}, the Layout names {:?}, and the tree holds {:?}",
            said.code,
            said.stdout.trim(),
            local_version_of(&workspace, id),
            fs::read(&model)
        ),
    );

    // The chain a file is drawn at says where the Vault stands in it: the version the Vault's own
    // Layout records is marked with the Vault's name, so a run reads what is left to send without
    // counting versions. The oldest version is drawn with its own words too, which is the one whose
    // variant is based on the root and so hangs from no level of the drawing.
    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd"],
    ));
    let chain = clean(&said.stdout);
    checked.wants(
        "the version the Vault records is marked in the chain",
        said.success() && chain.contains("(hero.psd)"),
        &format!("it ended with {:?} and said {chain:?}", said.code),
    );
    checked.wants(
        "the oldest version in the chain says what it was",
        said.success() && chain.contains("the first model"),
        &format!("it ended with {:?} and said {chain:?}", said.code),
    );

    // Above the chain, a file is given the two lines that say where it is mapped from and how it
    // stands; each may be left out on its own.
    checked.wants(
        "status says where the file is mapped from and how it stands",
        said.success()
            && chain.contains("The file is mapped from")
            && chain.contains("in origin")
            && (chain.contains("You hold the file") || chain.contains("The entry is held by")),
        &format!("it ended with {:?} and said {chain:?}", said.code),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd", "--no-source"],
    ));
    let hidden = clean(&said.stdout);
    checked.wants(
        "`--no-source` draws the chain without a source capsule",
        said.success() && !hidden.contains("(hero.psd)"),
        &format!("it ended with {:?} and said {hidden:?}", said.code),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/hero.psd", "--no-hint"],
    ));
    let graphed = clean(&said.stdout);
    checked.wants(
        "`--no-hint` draws the chain and says nothing about the file",
        said.success()
            && !graphed.contains("mapped from")
            && graphed.contains("alice: the second model"),
        &format!("it ended with {:?} and said {graphed:?}", said.code),
    );

    // Only a local path is taken: a `Uuid` names an entry to other commands, not to this one.
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", &id.to_string()],
    ));
    checked.wants(
        "a `Uuid` is not a file a retrack takes",
        said.code == Some(251) && clean(&said.stderr).contains("not a local path"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(&workspace, &data, &["retrack", "no/such.psd"]));
    checked.wants(
        "a path the Layout does not name has no version pointer to move",
        said.code == Some(251),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A variant waiting to be joined is a merge that was never recorded, and a retrack may not
    // write over the file or move the record under it: what the two sides hold is the run's to
    // join or to discard. The variant of the version after the one the entry is at is joined, so
    // its base is the version the entry names and the merge is one that could go on.
    let variants = clean(
        &run(&mut client(
            &workspace,
            &data,
            &[
                "vcs-index",
                "ls-variants",
                "--format",
                "{{ variants.hash }} -> {{ variants.variant.base_version }} (store:{{ variants.variant.storage_hash }})",
            ],
        ))
        .stdout,
    );
    let variant = variants
        .lines()
        .find_map(|line| {
            let (variant, rest) = line.split_once(" -> ")?;
            let (base, _) = rest.split_once(" (store:")?;

            (base.trim() == second_hex).then(|| variant.trim().to_owned())
        })
        .expect("a variant based on the version the entry is at");

    // The variant, its content and its index record are all here, so the merge is local work. The
    // Vault is stopped before it, so a run that reached for one would fail instead of quietly
    // passing: this is the offline join a cached variant takes.
    serving.stop();

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "bring",
            &variant,
            "--join",
            "models/hero.psd",
            "--offline",
        ],
    ));
    checked.wants(
        "an offline join writes a variant the store already holds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // What the rest of the suite asks of the Vault is asked of it serving again.
    let serving = serve_vault(&data, &root, PORT);

    let variant_file = workspace.join(format!("models/hero.{}.psd", &variant[..7]));
    checked.wants(
        "joining a variant puts its file beside the file it waits for",
        variant_file.is_file(),
        &format!("the variant file is at {}", variant_file.display()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd"],
    ));
    checked.wants(
        "a retrack of a file a variant is waiting for is refused, and `--force` is offered",
        said.code == Some(253) && clean(&said.stderr).contains("--force"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", "--only-index"],
    ));
    checked.wants(
        "`--only-index` cannot end a merge, and says as much",
        said.code == Some(253) && clean(&said.stderr).contains("--only-index"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // `--force` ends the merge: the record goes, the variant file with it, and the content is
    // switched to the version named.
    let said = run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", "--force"],
    ));
    checked.wants(
        "`--force` ends the merge, removes the variant file and switches the content",
        said.success()
            && local_version_of(&workspace, id) == first_version
            && fs::read(&model).unwrap() == b"first"
            && !variant_file.exists()
            && !workspace.join(".rola/MERGING").exists(),
        &format!(
            "it ended with {:?}, said {:?}, the Layout names {:?}, the tree holds {:?}, the \
             variant file is {}, and MERGING is {}",
            said.code,
            said.stdout.trim(),
            local_version_of(&workspace, id),
            fs::read(&model),
            if variant_file.exists() {
                "there"
            } else {
                "gone"
            },
            if workspace.join(".rola/MERGING").exists() {
                "there"
            } else {
                "gone"
            }
        ),
    );

    // Put the entry back where the Vault names it, so what the rest of the run reads is the tree it
    // started from.
    run(&mut client(
        &workspace,
        &data,
        &["retrack", "models/hero.psd", &second_hex],
    ))
    .expect_success();

    // `--replace` redoes a file's version rather than adding one after it, the way an amend does:
    // the new version is built on what the replaced one was built on, so the chain is no longer
    // than it was, and the words the replaced version had are kept when the run writes none.
    let amended = workspace.join("models/amended.psd");
    fs::write(&amended, b"one").expect("the first cut");
    run(&mut client(
        &workspace,
        &data,
        &["track", "models/amended.psd", "--message", "the first cut"],
    ))
    .expect_success();

    fs::write(&amended, b"two").expect("the second cut");
    run(&mut client(
        &workspace,
        &data,
        &["track", "models/amended.psd", "--message", "the second cut"],
    ))
    .expect_success();

    let amended_id = {
        let held =
            Layout::open(workspace.join(".rola/layout")).expect("the Layout being worked in");
        held.entries()
            .into_iter()
            .find(|(id, _)| {
                held.path_of(*id)
                    .is_some_and(|path| path.as_str() == "models/amended.psd")
            })
            .map(|(id, _)| id)
            .expect("the amended entry")
    };

    fs::write(&amended, b"three").expect("the third cut");
    let said = run(&mut client(
        &workspace,
        &data,
        &["track", "models/amended.psd", "--replace", "--no-editor"],
    ));
    let replaced: String = local_version_of(&workspace, amended_id)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let chain = run(&mut client(
        &workspace,
        &data,
        &["vcs-index", "lookback", &replaced, "--no-creator"],
    ));
    let drawn = clean(&chain.stdout);
    checked.wants(
        "`--replace` redoes the version with the words it had, on the version before it",
        said.success()
            && drawn.contains("the second cut")
            && drawn
                .lines()
                .filter(|line| {
                    let line = line.trim_start();
                    line.len() >= 7 && line.chars().take(7).all(|ch| ch.is_ascii_hexdigit())
                })
                .count()
                == 2,
        &format!(
            "it ended with {:?}, said {:?}, the Layout names {:?}, and the chain is {:?}",
            said.code,
            said.stdout.trim(),
            replaced,
            drawn.trim()
        ),
    );

    // A path the tree holds where the Layout names another is where a file moved to, and a move's
    // destination is how a run asks after the file that moved: `status` reads the chain of the entry
    // that moved, and a move that was not edited is not marked as a content change.
    let moved = workspace.join("models/moved.psd");
    let moved_to = workspace.join("models/moved-again.psd");
    let long: String = (0..40)
        .map(|line| format!("line {line} of a file long enough to stay alike\n"))
        .collect();
    fs::write(&moved, &long).expect("the file to move");
    run(&mut client(
        &workspace,
        &data,
        &["track", "models/moved.psd", "--message", "the file to move"],
    ))
    .expect_success();

    fs::rename(&moved, &moved_to).expect("the move");

    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/moved-again.psd"],
    ));
    checked.wants(
        "status with the destination of a move looks back from the entry that moved",
        said.success() && said.stdout.contains("the file to move"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = clean(&run(&mut client(&workspace, &data, &["status"])).stdout);
    checked.wants(
        "a move that was not edited is not drawn as a content change",
        said.contains("models/moved.psd -> models/moved-again.psd")
            && !said.contains("models/moved.psd -> models/moved-again.psd (*)"),
        &format!("it said {said:?}"),
    );

    let edited = long.replace("line 20 of", "line 20 EDITED of");
    fs::write(&moved_to, &edited).expect("the moved file, edited");

    let said = clean(&run(&mut client(&workspace, &data, &["status"])).stdout);
    checked.wants(
        "a move whose file was edited is marked as a content change",
        said.contains("* models/moved.psd -> models/moved-again.psd"),
        &format!("it said {said:?}"),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["status", "models/moved-again.psd"],
    ));
    checked.wants(
        "an edited move's destination is drawn being edited",
        said.success() && said.stdout.contains("??"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A claim is not stopped by work written over the version the Vault names: the version matching
    // is what says nobody else has moved it, so a run that writes before it locks still claims
    // safely. Letting go is another matter, and still asks for a tree that agrees.
    let gated = workspace.join("models/gated.psd");
    fs::write(&gated, b"one").expect("the file to claim");
    run(&mut client(
        &workspace,
        &data,
        &[
            "track",
            "models/gated.psd",
            "--message",
            "the file to claim",
        ],
    ))
    .expect_success();

    let gated_id = {
        let held = Layout::open(workspace.join(".rola/layout")).expect("the Layout");
        held.entries()
            .into_iter()
            .find(|(id, _)| {
                held.path_of(*id)
                    .is_some_and(|path| path.as_str() == "models/gated.psd")
            })
            .map(|(id, _)| id)
            .expect("the gated entry")
    };
    let gated_version = local_version_of(&workspace, gated_id);

    // The Vault records the same version and holds the entry as nobody's, which is what a claim is
    // for; the copy is fetched so the gates are read against it.
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .create_entry(
            gated_id,
            MutableData::new(None, gated_version, String::new()),
        )
        .expect("the entry, held by nobody");
    run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", VAULT_NAME],
    ))
    .expect_success();

    fs::write(&gated, b"two").expect("work written before the claim");

    let said = run(&mut client(
        &workspace,
        &data,
        &["hold", "models/gated.psd"],
    ));
    checked.wants(
        "a claim over work written past the version is allowed",
        said.success() && vault_owner_of(&root, gated_id).as_deref() == Some(ALICE),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault holds {:?}",
            said.code,
            said.stderr.trim(),
            vault_owner_of(&root, gated_id)
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["giveup", "models/gated.psd"],
    ));
    checked.wants(
        "letting go still asks for a tree that agrees",
        said.code == Some(193),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // `--no-layout` reads no Layout, so there is no plan to name the content by; what moves is what
    // the index holds, and only `--no-storage` leaves the content behind. A variant the Vault just
    // gained has the stored object it points at carried with it.
    run(&mut client(&workspace, &data, &["account", ALICE])).expect_success();

    let source = workspace.join("nolayout/source.bin");
    fs::create_dir_all(source.parent().expect("somewhere to put it")).expect("the directory");
    fs::write(&source, b"no layout content").expect("content to send");

    let said = run(&mut client(
        &workspace,
        &data,
        &["storage", "write-file", "nolayout/source.bin"],
    ));
    let stored = keys(&said.stdout);
    let stored = stored.first().copied().expect("the stored key");

    run(&mut client(
        &workspace,
        &data,
        &["track", "nolayout/source.bin", "--message", "no layout"],
    ))
    .expect_success();

    let before = run(&mut client(
        &workspace,
        &data,
        &["storage", "ls-remote-storaged", VAULT_NAME],
    ));
    let before = names_key(&before.stdout, &stored);

    // What the Vault's Layout holds, and the files it is kept in, is read before the run so that
    // what the run does to them can be seen afterwards. A run told to leave the Layout alone must
    // write nothing at all, not even an empty append, since the only copy of what the Vault holds
    // is the Vault's own, and another writer may be part of the way through one.
    let layout_before = vault_layout_state(&root);

    let said = run(&mut client(&workspace, &data, &["sync", "--no-layout"]));

    // What a run with no plan moved is not the plan's count, there is no plan, so the run says
    // what crossed: the index objects it asked the Vault for and the stored units it sent. A summary
    // of zeroes would be a run that reported doing nothing while it did the whole of its work.
    let drew = clean(&said.stdout);
    checked.wants(
        "`--no-layout` says what the index and the store moved",
        said.success() && drew.contains("index ") && !drew.contains("index 0 / storage 0"),
        &format!("it ended with {:?} and said {:?}", said.code, drew.trim()),
    );

    // What this side holds of the Vault's Layout is what a fetch last brought, and a run that read
    // no Layout leaves it exactly there: the reading commands answer from it afterwards, so a run
    // that did not refresh it says so rather than letting a version graph pass for the Vault's.
    checked.wants(
        "`--no-layout` says the Vault's Layout was not fetched",
        said.stderr.contains("was not fetched"),
        &format!("it said {:?}", said.stderr.trim()),
    );

    let layout_after = vault_layout_state(&root);

    checked.wants(
        "`--no-layout` leaves the Vault's Layout as it was",
        layout_before == layout_after,
        &format!("before: {layout_before:?}, after: {layout_after:?}"),
    );

    // A `Uuid` only this Layout holds is what a run that carries the Layout makes an entry for; one
    // that read no Layout names nothing, so that write would be the only thing that could add a
    // name. What the checks before this one put there stays: what this run must not do is add one.
    let named_before: Vec<Option<&str>> = layout_before
        .0
        .iter()
        .map(|(_, _, path)| path.as_deref())
        .collect();
    checked.wants(
        "`--no-layout` adds no path to the Vault's Layout",
        layout_after
            .0
            .iter()
            .all(|(_, _, path)| named_before.contains(&path.as_deref())),
        &format!("it holds {:?}", layout_after.0),
    );

    // A direction is not a part of a run that reads no Layout, so naming one is refused rather than
    // dropped: `--down-only --no-layout` would upload, which is the opposite of what it says. The
    // exit status is `EC_ERR_SYNC_ARGUMENT`, the one arguments that cannot be used end with.
    for direction in ["--up-only", "--down-only"] {
        let said = run(&mut client(
            &workspace,
            &data,
            &["sync", "--no-layout", direction],
        ));

        checked.wants(
            &format!("`{direction}` with `--no-layout` is refused"),
            said.code == Some(231) && said.stderr.contains("--no-layout"),
            &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
        );
    }

    // A dry run of the same thing is not "nothing to do": it prints no count of a plan it did not
    // make, and says what the run would move instead, the index and the store, which is what
    // `--no-layout` does. A `--json` caller is told the same in a field, since a plan with no entries
    // and no plan at all are the same counts and different answers.
    let said = run(&mut client(
        &workspace,
        &data,
        &["sync", "--no-layout", "--dry-run"],
    ));
    let drawn = clean(&said.stdout);
    checked.wants(
        "`sync --no-layout --dry-run` says what would move rather than counting nothing",
        said.success()
            && !drawn.contains("0 to move")
            && drawn.contains("index is exchanged both ways"),
        &format!("it ended with {:?} and said {:?}", said.code, drawn.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &["sync", "--no-layout", "--dry-run", "--json"],
    ));
    let answered = json_of(&said.stdout);
    checked.wants(
        "`--json` says the Vault's Layout was not read",
        answered.as_ref().is_some_and(|value| {
            value
                .get("layout_read")
                .and_then(serde_json::Value::as_bool)
                == Some(false)
                && value.get("entries").is_some_and(|entries| {
                    entries.as_array().is_some_and(|entries| entries.is_empty())
                })
        }),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let after = run(&mut client(
        &workspace,
        &data,
        &["storage", "ls-remote-storaged", VAULT_NAME],
    ));
    let after = names_key(&after.stdout, &stored);

    checked.wants(
        "`--no-layout` carries the content of what it sends",
        !before && after,
        &format!("the content was held before: {before}, and after: {after}"),
    );

    // The entry of a Vault's Layout is the holder's to take away, and the run is a write on the Vault
    // the way a move is: a fresh set of entries is put in the Vault's own Layout for it, one held by
    // each account and one held by nobody, and the copy is brought up to date before the removals.
    let mine: Uuid = Uuid::from_u128(0xde);
    let theirs: Uuid = Uuid::from_u128(0xdf);
    let unheld: Uuid = Uuid::from_u128(0xe0);

    let vault_entries = Layout::open(root.join(LAYOUT_DIR)).expect("the Vault's Layout");
    for (id, path, owner) in [
        (mine, "delete/mine.psd", Some(ALICE.to_owned())),
        (theirs, "delete/theirs.psd", Some(BOB.to_owned())),
        (unheld, "delete/unheld.psd", None),
    ] {
        vault_entries
            .create_entry(id, MutableData::new(owner, [8; 32], "a file".to_owned()))
            .expect("an entry to remove");
        vault_entries
            .create_path(&LayoutPath::new(path).unwrap(), id)
            .expect("a path to remove");
    }

    run(&mut client(&workspace, &data, &["account", ALICE])).expect_success();
    run(&mut client(
        &workspace,
        &data,
        &["layout", "fetch", VAULT_NAME],
    ))
    .expect_success();

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "delete/theirs.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "an entry another account holds is refused, naming the holder",
        said.code == Some(193) && said.stderr.contains(BOB),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "the refused removal left the Vault's entry where it was",
        vault_path_of(&root, theirs).as_deref() == Some("delete/theirs.psd"),
        &format!("the Vault names {:?}", vault_path_of(&root, theirs)),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "delete/unheld.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "an entry nobody holds is refused without an administrator",
        said.code == Some(193) && said.stderr.contains("nobody"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "delete/mine.psd",
            "--remote",
            "--offline",
        ],
    ));
    checked.wants(
        "a removal that may not reach the Vault is refused rather than made locally",
        said.code == Some(252),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "delete/mine.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "the holder removes the entry, path and all",
        said.success()
            && vault_path_of(&root, mine).is_none()
            && vault_owner_of(&root, mine).is_none(),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault names {:?}",
            said.code,
            said.stdout.trim(),
            vault_path_of(&root, mine)
        ),
    );

    // What the Vault agreed to is written into the fetched copy as well, so a reading command sees
    // the entry gone rather than the copy it was fetched with.
    let said = run(&mut client(
        &workspace,
        &data,
        &["layout", "entries", "--remote", "--json"],
    ));
    checked.wants(
        "the fetched copy follows the removal",
        said.success() && !said.stdout.contains(&mine.to_string()),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "delete/nothere.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "a path the Vault does not name is refused as missing",
        said.code == Some(11),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "@/archive/a.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "a path a remote Layout may not name is refused as an argument",
        said.code == Some(191),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // The entry another account holds is that account's to remove: what the first run was refused
    // for is what naming the holder makes possible.
    run(&mut client(&workspace, &data, &["account", BOB])).expect_success();
    let said = run(&mut client(
        &workspace,
        &data,
        &[
            "layout",
            "path",
            "remove",
            "delete/theirs.psd",
            "--remote",
        ],
    ));
    checked.wants(
        "the account that holds it removes it",
        said.success() && vault_path_of(&root, theirs).is_none(),
        &format!(
            "it ended with {:?}, said {:?}, and the Vault names {:?}",
            said.code,
            said.stdout.trim(),
            vault_path_of(&root, theirs)
        ),
    );
    run(&mut client(&workspace, &data, &["account", ALICE])).expect_success();

    // A Workspace root can be a tree. Its first sync creates it upstream under the name it waited
    // under, and once the Vault takes it the name becomes a local ref and the name file stays.
    let rootws = sandbox.join("rootws");
    Workspace::create(&rootws).expect("a Workspace whose root is a tree");
    let auth = rootws.join(".rola/auth");
    fs::create_dir_all(&auth).expect("the root workspace's keys");
    for suffix in ["pem", "pub"] {
        fs::copy(
            workspace.join(format!(".rola/auth/{ALICE}.{suffix}")),
            auth.join(format!("{ALICE}.{suffix}")),
        )
        .expect("the account's key");
    }
    run(&mut client(&rootws, &data, &["account", ALICE])).expect_success();
    run(&mut client(
        &rootws,
        &data,
        &["vault", "bind", VAULT_NAME, &address(PORT)],
    ))
    .expect_success();
    run(&mut client(
        &rootws,
        &data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    fs::write(rootws.join("a.psd"), b"gone").expect("work the root takeover deletes");
    run(&mut client(
        &rootws,
        &data,
        &["tree", "init", ".", "--force", "--set-name", "root"],
    ))
    .expect_success();
    fs::write(rootws.join("b.psd"), b"two").expect("work for the root tree");
    run(&mut client(&rootws, &data, &["tree", "add", "."])).expect_success();
    run(&mut client(
        &rootws,
        &data,
        &[
            "track",
            ".",
            "--message",
            "the root tree",
            "--no-editor",
        ],
    ))
    .expect_success();
    run(&mut client(&rootws, &data, &["sync"])).expect_success();

    let current = fs::read_to_string(rootws.join(".rola/info/tree/current"))
        .expect("the name the root waited under");
    checked.wants(
        "the sync keeps the name the root waited under",
        current.trim() == "root",
        &format!("the name reads {:?}", current.trim()),
    );

    let reference = fs::read_to_string(rootws.join(".rola/info/tree/refs/root"))
        .expect("the ref the sync wrote");
    checked.wants(
        "the sync writes a ref under that name",
        reference.split_whitespace().count() == 2,
        &format!("the ref reads {:?}", reference.trim()),
    );

    let remote_root = LayoutPath::new("root").unwrap();
    let vault_after = Layout::open(root.join(LAYOUT_DIR)).expect("the Vault's Layout after the sync");
    checked.wants(
        "the Vault names the root tree as a tree",
        vault_after
            .id_of(&remote_root)
            .is_some_and(|id| vault_after.entry(id).is_some_and(|data| data.kind() == EntryKind::Tree)),
        &format!(
            "the Vault names {:?}",
            vault_after.id_of(&remote_root).map(|id| vault_after.entry(id))
        ),
    );

    // Tracking the root again moves the object beside its name with the entry.
    fs::write(rootws.join("b.psd"), b"three").expect("work the root tree records again");
    run(&mut client(&rootws, &data, &["tree", "add", "."])).expect_success();
    run(&mut client(
        &rootws,
        &data,
        &[
            "track",
            ".",
            "--message",
            "the root tree again",
            "--no-editor",
        ],
    ))
    .expect_success();
    let layout = Layout::open(rootws.join(".rola/layout")).expect("the root Layout");
    let root_id = layout.id_of(&LayoutPath::root()).expect("the root entry");
    let version = Key::new(
        layout
            .entry(root_id)
            .expect("the root entry's data")
            .version(),
    )
    .hex();
    let reference = fs::read_to_string(rootws.join(".rola/info/tree/refs/root"))
        .expect("the ref the sync wrote");
    checked.wants(
        "tracking the root aligns its ref",
        reference
            .split_whitespace()
            .nth(1)
            .is_some_and(|cached| cached.ends_with(&version)),
        &format!("the ref reads {:?}", reference.trim()),
    );

    let said = run(&mut client(&rootws, &data, &["status", "."]));
    checked.wants(
        "the synced root's ref is drawn",
        said.success() && said.stdout.contains("(REF:root)"),
        &format!("it ended with {:?}: {}", said.code, said.stdout.trim()),
    );

    // A name may be given to a tree by the path the Vault's cached Layout names it by.
    let said = run(&mut client(
        &rootws,
        &data,
        &["tree", "set-refs", "main", "root"],
    ));
    checked.wants(
        "a ref is created from the Vault's path",
        said.success() && rootws.join(".rola/info/tree/refs/main").is_file(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(&rootws, &data, &["tree", "refs"]));
    checked.wants(
        "the refs name the tree the path names",
        said.success() && said.stdout.contains("main"),
        &format!("it ended with {:?}: {}", said.code, said.stdout.trim()),
    );

    let said = run(&mut client(
        &rootws,
        &data,
        &["tree", "rm-refs", "main"],
    ));
    checked.wants(
        "a ref is removed",
        said.success() && !rootws.join(".rola/info/tree/refs/main").exists(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A tree the Vault holds can take over a Workspace root, replacing everything under it. The
    // local ref names it, and a second takeover is refused rather than overwriting the first.
    let bringws = bound_workspace(sandbox.dir(), "bringws", &workspace, &data);
    fs::write(bringws.join("keep.psd"), b"gone").expect("work the takeover deletes");
    fs::create_dir_all(bringws.join(".git")).expect("a directory the takeover deletes");
    fs::write(bringws.join(".git/HEAD"), b"ref: refs/heads/main").expect("a git file");

    let said = run(&mut client(
        &bringws,
        &data,
        &["bring", "root", ".", "--force", "--set-name", "main"],
    ));
    checked.wants(
        "a tree takes the Workspace root over",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "the takeover deletes the work",
        !bringws.join("keep.psd").exists(),
        "the work under the root survived",
    );
    checked.wants(
        "the takeover deletes .git",
        !bringws.join(".git").exists(),
        "the git directory survived",
    );
    checked.wants(
        "the takeover keeps the Workspace's data",
        bringws.join(".rola/workspace.toml").is_file(),
        "the Workspace's own data was deleted",
    );
    checked.wants(
        "the takeover writes the ref under the name",
        fs::read_to_string(bringws.join(".rola/info/tree/refs/main"))
            .is_ok_and(|text| text.split_whitespace().count() == 2),
        "the ref was not written",
    );
    checked.wants(
        "the takeover writes no current name",
        !bringws.join(".rola/info/tree/current").exists(),
        "a current name was written",
    );
    checked.wants(
        "the root records the tree",
        Layout::open(bringws.join(".rola/layout"))
            .expect("the taken-over Layout")
            .id_of(&LayoutPath::root())
            .is_some(),
        "the root records no entry",
    );

    let said = run(&mut client(&bringws, &data, &["status"]));
    checked.wants(
        "the taken-over root reads clean",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &bringws,
        &data,
        &["bring", "root", ".", "--force"],
    ));
    checked.wants(
        "a root that records a tree takes no other",
        said.code == Some(240),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // The name the run gives is the one the ref takes when the Vault's path is not wanted.
    let devws = bound_workspace(sandbox.dir(), "devws", &workspace, &data);
    run(&mut client(
        &devws,
        &data,
        &["bring", "root", ".", "--force", "--set-name", "dev"],
    ))
    .expect_success();
    checked.wants(
        "a root takes the name the run gives",
        devws.join(".rola/info/tree/refs/dev").is_file(),
        "the ref under the given name was not written",
    );

    // Without `--force` and without a terminal, the confirmation is answered no and nothing is
    // deleted: the prompt is the gate, not the emptiness of the root.
    let keptws = bound_workspace(sandbox.dir(), "keptws", &workspace, &data);
    fs::write(keptws.join("keep.psd"), b"keep").expect("work the refusal keeps");

    let said = run(&mut client(
        &keptws,
        &data,
        &["bring", "root", ".", "--set-name", "main"],
    ));
    checked.wants(
        "a root takeover without confirmation is refused",
        said.code == Some(240),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "the refused takeover deletes nothing",
        keptws.join("keep.psd").exists(),
        "the work under the root was deleted",
    );

    // `--remote` and `--layout` answer which Layout is read twice over, so a run that wrote both is
    // refused where the flags are parsed rather than answered with either of them.
    for (command, words) in [
        (
            "layout entries",
            vec!["layout", "entries", "--remote", "--layout", "main"],
        ),
        (
            "layout path move",
            vec![
                "layout",
                "path",
                "move",
                "a.psd",
                "b.psd",
                "--remote",
                "--layout",
                "main",
            ],
        ),
        (
            "layout path remove",
            vec![
                "layout",
                "path",
                "remove",
                "a.psd",
                "--remote",
                "--layout",
                "main",
            ],
        ),
    ] {
        let said = run(&mut client(&workspace, &data, &words));
        checked.wants(
            &format!("`{command}` refuses `--remote` beside `--layout`"),
            said.code == Some(191),
            &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
        );
    }

    serving.stop();
    checked.report();
}

/// The JSON object a command answered with, when it answered with one.
fn json_of(said: &str) -> Option<serde_json::Value> {
    serde_json::from_str(said.trim()).ok()
}

/// The keys a listing of full keys names, one a line.
fn keys(said: &str) -> Vec<Key> {
    said.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| line.parse().ok())
        .collect()
}

/// Whether a store listing names `key`, whose drawn head is all a listing prints.
fn names_key(said: &str, key: &Key) -> bool {
    let hex = key.hex();

    said.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .any(|line| hex.starts_with(line))
}

/// The head `rola` draws of `uuid`.
fn short(uuid: &Uuid) -> String {
    uuid.to_string().chars().take(8).collect()
}

/// The text of `said` with any terminal escape sequences taken out.
///
/// Output that has been piped is not read by a terminal, so what it holds is the line itself, but a
/// check that compares against it should not depend on that. This takes the escapes out either way.
fn clean(said: &str) -> String {
    let mut clean = String::with_capacity(said.len());
    let mut rest = said;

    while let Some(start) = rest.find('\u{1b}') {
        clean.push_str(&rest[..start]);

        // An escape sequence ends at `m`; anything after it is what follows.
        match rest[start..].find('m') {
            Some(end) => rest = &rest[start + end + 1..],
            None => return clean,
        }
    }
    clean.push_str(rest);

    clean
}

/// A command that runs the client, working in `workspace` and keeping its own files under `data`.
/// A Workspace that acts as alice and tracks the served Vault, with `source`'s keys copied beside it.
fn bound_workspace(sandbox: &Path, name: &str, source: &Path, data: &Path) -> PathBuf {
    let workspace = sandbox.join(name);
    Workspace::create(&workspace).expect("a Workspace");
    let auth = workspace.join(".rola/auth");
    fs::create_dir_all(&auth).expect("the Workspace's keys");
    for suffix in ["pem", "pub"] {
        fs::copy(
            source.join(format!(".rola/auth/{ALICE}.{suffix}")),
            auth.join(format!("{ALICE}.{suffix}")),
        )
        .expect("the account's key");
    }

    run(&mut client(&workspace, data, &["account", ALICE])).expect_success();
    run(&mut client(
        &workspace,
        data,
        &["vault", "bind", VAULT_NAME, &address(PORT)],
    ))
    .expect_success();
    run(&mut client(
        &workspace,
        data,
        &["layout", "set-track", VAULT_NAME],
    ))
    .expect_success();

    workspace
}

fn client(workspace: &Path, data: &Path, args: &[&str]) -> Command {
    let mut command = command("rola");

    command
        .current_dir(workspace)
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        // What the run says is checked, so it is said in one language rather than whichever one
        // the machine happens to be set to.
        .env("ROLA_LANG", "en")
        .args(args);

    command
}

/// Who holds [`ENTRY`] in the Vault's own Layout, read afresh.
///
/// The Vault is another process, so its Layout is opened again rather than kept: what this process
/// read before is what was true then, and only a fresh read sees what the Vault's daemon wrote.
fn vault_owner(root: &Path) -> Option<String> {
    vault_owner_of(root, ENTRY)
}

/// Who holds `id` in the Vault's own Layout, read afresh.
fn vault_owner_of(root: &Path, id: Uuid) -> Option<String> {
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .entry(id)
        .and_then(|data| data.owner().map(str::to_owned))
}

/// The path [`ENTRY`] is at in the Vault's own Layout, read afresh.
fn vault_path(root: &Path) -> Option<String> {
    vault_path_of(root, ENTRY)
}

/// The path `id` is at in the Vault's own Layout, read afresh.
fn vault_path_of(root: &Path, id: Uuid) -> Option<String> {
    Layout::open(root.join(LAYOUT_DIR))
        .expect("the Vault's Layout")
        .path_of(id)
        .map(|path| path.as_str().to_owned())
}

/// What the Vault's own Layout holds, read afresh.
fn vault_layout_state(root: &Path) -> LayoutState {
    layout_state(&root.join(LAYOUT_DIR))
}

/// What a Layout holds, and the files it is kept in, as one value a run can be compared against.
///
/// The paths are taken through [`Layout::path_of`], since which path a `Uuid` is at is what a reader
/// of the Layout sees; the entries are put in `Uuid` order so that two readings of the same Layout
/// compare equal whatever order the shards handed them back in.
///
/// The files are named with their sizes. A Layout is written by appending to a log, so a size that
/// did not move is a log nothing was appended to, which is the part a comparison of what the Layout
/// *holds* would miss: an append that changed nothing still wrote.
fn layout_state(dir: &Path) -> LayoutState {
    let layout = Layout::open(dir).expect("a Layout");

    let mut entries: Vec<(Uuid, MutableData, Option<String>)> = layout
        .entries()
        .into_iter()
        .map(|(id, data)| {
            let path = layout.path_of(id).map(|path| path.as_str().to_owned());

            (id, data, path)
        })
        .collect();
    entries.sort_by_key(|(id, _, _)| *id);

    let mut files: Vec<(String, u64)> = fs::read_dir(dir)
        .expect("the Layout's directory")
        .map(|entry| entry.expect("a file of the Layout"))
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let size = entry.metadata().expect("the file's size").len();

            (name, size)
        })
        .collect();
    files.sort();

    (entries, files)
}

/// What a Layout holds, and the files it is kept in.
type LayoutState = (Vec<(Uuid, MutableData, Option<String>)>, Vec<(String, u64)>);

/// The version the Layout being worked in names for `id`, read afresh.
///
/// As for the Vault's Layout: a retrack writes the Layout, so what it did is read back rather than
/// taken from what this process read before.
fn local_version_of(workspace: &Path, id: Uuid) -> [u8; 32] {
    Layout::open(workspace.join(".rola/layout"))
        .expect("the Layout being worked in")
        .entry(id)
        .expect("the entry")
        .version()
}

/// The address a Vault serving on `port` is reached at.
fn address(port: u16) -> String {
    format!("127.0.0.1:{port}/{NAMESPACE}")
}

/// The generation of `vault`'s fetched copy that a reader is to open.
///
/// What a fetch writes is a generation of the copy rather than the copy itself, and which generation
/// that is is the Workspace's to answer, see `LayoutCopy`. Reading one here means asking the same
/// question a command does instead of naming a directory of the cache's own.
fn fetched_copy(workspace: &Path, vault: &str) -> PathBuf {
    let held = locate_workspace(workspace).expect("the Workspace the run was made in");
    let container = held.readonly_layouts_dir(vault, "truth");

    held.readonly_layout_copy(vault, "truth")
        .unwrap_or_else(|| {
            let entries: Vec<String> = fs::read_dir(&container)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();

            panic!(
                "no copy of `{vault}`'s Layout was fetched at {}: {entries:?}",
                container.display()
            )
        })
}

/// Makes `dir` a Vault that can be served: a Vault of its own.
fn serveable(dir: &Path) {
    Vault::create(dir).unwrap_or_else(|error| panic!("making {}: {error:?}", dir.display()));
}

/// Puts the public half of the pair `name` names, kept under `keys`, where `vault` admits it.
fn publish(keys: &Path, vault: &Path, name: &str) {
    let public = keys.join(format!("{name}.pub"));
    let admitted = vault.join(KEYS_DIR);

    fs::create_dir_all(&admitted).expect("the Vault's keys directory");
    fs::copy(&public, admitted.join(format!("{name}.pub")))
        .unwrap_or_else(|error| panic!("publishing {}: {error}", public.display()));
}

/// Writes the key pair `name` names under `dir`.
fn pair(dir: &Path, name: &str) {
    fs::create_dir_all(dir).expect("the keys directory");
    let private = dir.join(format!("{name}.pem"));
    let public = dir.join(format!("{name}.pub"));

    run(Command::new("openssl")
        .args(["genpkey", "-algorithm", "ed25519", "-out"])
        .arg(&private))
    .expect_success();

    run(Command::new("openssl")
        .args(["pkey", "-in"])
        .arg(&private)
        .args(["-pubout", "-out"])
        .arg(&public))
    .expect_success();
}

/// Serves the Vault rooted at `dir` under the namespace, and waits until it is listening.
///
/// The daemon belongs to the machine, so it is told where it sits through the user's own data
/// directory: the sandbox's `XDG_DATA_HOME` holds both the table and the account it proves
/// itself with.
fn serve_vault(data: &Path, dir: &Path, port: u16) -> Serving {
    register(data, dir);

    serve(
        command("rola-daemon")
            .arg("--port")
            .arg(port.to_string())
            .env("XDG_DATA_HOME", data)
            .env("ROLA_DATA_HOME", data),
        ("127.0.0.1", port),
        STARTUP,
    )
}

/// Writes the table naming `dir` as [`NAMESPACE`], and gives the daemon an account of its own.
fn register(data: &Path, dir: &Path) {
    let registry = librorolala::location::user_data_dir_in(&data)
        .join("daemon")
        .join("registry.toml");

    fs::create_dir_all(registry.parent().expect("the daemon's directory"))
        .expect("the daemon's directory");
    fs::write(&registry, format!("{NAMESPACE} = {dir:?}\n")).expect("the namespace table");

    let keys = librorolala::location::user_data_dir_in(&data).join("keys");
    if !keys.join("daemon.pem").is_file() {
        pair(&keys, "daemon");
    }
}

/// What was asked of the commands, and how many of the questions were answered as they should be.
#[derive(Default)]
struct Checked {
    /// How many questions were asked.
    asked: usize,
    /// Which of them were answered with something other than what was wanted.
    wrong: Vec<String>,
}

impl Checked {
    /// Counts a question, and records it as wrong when it was not answered as it should be.
    fn wants(&mut self, question: &str, answered: bool, said: &str) {
        self.asked += 1;

        if !answered {
            self.wrong.push(format!("{question}, {said}"));
        }
    }

    /// Says what was asked and what was wrong with the answers, and ends the program on them.
    fn report(self) {
        for said in &self.wrong {
            eprintln!("FAIL: {said}");
        }

        if self.wrong.is_empty() {
            println!(
                "{} questions, every one answered as it should be",
                self.asked
            );
            return;
        }

        eprintln!(
            "{} of {} answered as they should not",
            self.wrong.len(),
            self.asked
        );
        std::process::exit(1);
    }
}
