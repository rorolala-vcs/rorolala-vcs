# CHANGELOG

This document records all Changelog entries for Rorolala VCS starting from 0.1.0, managed by the `cargo changelog` command built into this project.

# 0.5.0 (Unreleased)

## Bugfix

### 1. **\[BREAKING!\]** [`utils`] [`location`] [`marker`] Read a directory holding a Workspace as the Workspace wherever a place is found

A directory holding both `vault.toml` and `.rola` is now read as the Workspace everywhere a place
is discovered, not only where its index is: the version control index, the stores a run works on,
the Vault a search returns, the Vault keys a member search covers, and the place
garbage collection and `rola-migrate tree-bumper` choose. The Workspace's marker outranks the
Vault's at one root, and `utils/location` holds that one rule so every search reads it the same
way.

The rule used to take the Vault, which put index-derived files, the inverse index among them, in
the work tree itself, and made a Workspace's own store and index lose to a Vault beside them. A
Workspace nested in a Vault is unchanged: the nearer marker still wins. A Vault named by its
exact path is still that Vault.

Breaking: a caller that reached a Vault by searching from a directory that is also a Workspace no
longer finds it there. Name the Vault's path exactly, or reach it from outside the Workspace.

### 2. [`app`] [`rola`] Preserve leading `..` in path arguments

A relative path starting with `..` lost its leading parents when picked from the command line, so
`rola fs-ops mv ../sharp.svg ./sharp.svg` resolved both operands to the file inside the current
directory and `rola fs-ops rm ../sharp.svg` removed the same-named file there instead of the parent
entry. `rola fs-ops mv`, `cp`, `rm`, `rola create`, `rola storage create` and
`rola storage write-file` now take the path spelling the caller typed and normalise it in rola,
which keeps a leading `..` meaningful.

### 3. [`app`] [`rola`] [`bring`] Let a pattern at the top of a Vault's Layout name the directories it holds, so `rola bring '*' .` brings everything

A glob was matched against the entry paths alone, so a directory no entry stands at was never a name
a pattern could select: `rola bring '*' .` named nothing when the whole of the Vault's Layout sat
under a folder, while `rola bring 'Assets/*' .` worked. What a pattern selects is now every name the
Layout has at that level, the directories included, and a directory that is named brings what is
under it, which is the rule the reading already stated.

A `./` in front of a reference is read off before it is matched, since a shell that hands a pattern
over unexpanded hands the `./` over with it: `rola bring './*' .` and `rola bring '*' .` are one
run.

`git-rola bring` reads a reference by the same rule, so both programs change together.

### 4. [`app`] [`rola`] [`cut`] Name the new Uuid in cut results

The default `rola cut` result names the new `Uuid` as well as the version it records.

### 5. [`app`] [`rola`] [`layout`] Show an unbound Layout entry at no path as empty

`rola layout entries` now reports an entry the Layout holds with no path as an empty `path` and
draws it as `-` in the table and streamed listing, so it no longer reads like the root tree path
`.`. `rola entries` leaves such an entry out of its path listing, while `rola layout entries --uuid`
still reads it alone.

### 6. [`app`] [`rola`] [`retrack`] Say which way a retrack moved a version

`rola retrack` said "rolled back to" in its Chinese result whenever it moved a path's record, including a move forward to a version above the one the path recorded. The result now says "retracked to", names the version as `#N`, and says how many versions the pointer moved, forward or back. A target on another chain keeps just the version.

The answer also carries the number of the version the path recorded before the move and whether the target shares its chain, as `previous_number` and `on_chain` in `--json`, `RolaWriteRetrack`, and the C# `RetrackResult`.

### 7. [`app`] [`rola`] [`status`] Call a tree an entry in status

The holder clause in `rola status` names an entry rather than a file, so a tree entry no longer reads as a file.

### 8. [`app`] [`rola`] [`track`] Refuse to open the editor in a run that is not at a terminal

`rola track` no longer opens an editor when its input or output is a pipe or a file, which is how
an agent or a script drives it. The editor waits for keys nobody will press, so the run was a hang
rather than an answer. A run that has to ask for a message now fails with the editor's exit code and
names `--message` and `--file-message` as the way to say it. `--message`, `--file-message` and
`--no-editor` are unchanged, and a person at a terminal still gets the editor.

### 9. [`app`] [`rola`] [`track`] Remove the editing sheet after a record

`rola track` and `rola tree desc` remove `.rola/EDITING.md` when the run is done with it, so a finished or aborted run leaves no message behind in the Workspace.

### 10. [`app`] [`rola`] [`tree`] Read a tree target path in tree ls-tree and tree cat-desc

`rola tree ls-tree <PATH>` and `rola tree cat-desc <PATH>` now resolve a path that lands on a tree
target position to the structure and pinned description that position names, instead of reading the
nearest tree above it. An ordinary path of a tree keeps reading that tree's recorded structure.

### 11. [`app`] [`rola`] [`tweak`] Refuse a Workspace root that is not a tree in tweak

`rola tweak .` on a Workspace whose root is not a tree fell through to the Layout's no-entry answer and ended with 249. The root is where a tree covering the whole Workspace is recorded, so with no such tree it now names no path this command takes, and the run ends with 14 as a path outside the Workspace does. A root that is a tree still names that tree's record.

### 12. [`app`] [`rola`] [`vcs-index`] Name each version hash in ls-versions JSON

`rola vcs-index ls-versions --json` names each version's hash, the same value the human table and the template path show.

### 13. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Keep a branch merged more than once on one lane in the Compat view

The Compat view drew every merge target as the head of a new lane, so a branch that feeds more
than one merge widened the graph by a column at each merge. A merge target now stays on the chain
it grows from, and a recorded merge joins that lane instead of opening another, so one branch is
one column however many times it is merged in.

Rows are read newest version first. A variant merged in beside a version stands just above the
version it is read with, and a variant nothing merges in stands below the line and just above the
version it is based on. A repeat of a change an entry already names, which no entry names itself,
is the same variant written down again and is left out. Lane turns are drawn as a straight run and
a rounded corner rather than one stretched curve, and a merge that meets a lane already drawn
through the row runs straight into it.

### 14. [`librorolala`] [`write`] Treat tree positions like Layout entries in hold, giveup, track and retrack

A `Uuid` that only tree positions hold and that neither Layout names now reads its owner from its first position record, ordered by tree path and then position path, and `rola hold` and `rola giveup` write the new owner into every occurrence's staging without a Vault exchange. A missing path inside a tree is refused like a missing Layout path instead of folding to the whole tree, a tree target position checks its work with the tree's own ignore rules, and writing a tree target inside a pinned tree keeps its pinned description.

`rola track` now checks the ownership of tree positions and of positions staged on top of a tree version, `rola retrack` restores a missing tree file the way it restores a missing Layout path, resolves a tree-only position as a `Uuid` target, refuses a target of another kind for a Layout path, and observes a pending merge on a tree position.

### 15. [`modules`] [`layout`] Refuse a backslash in a path component read from disk

`LayoutPath::from_relative` now refuses a component holding a backslash rather than splitting it as
a separator, so a file whose name holds one on Unix is refused by the commands that read a disk path
instead of becoming a phantom subdirectory. `rola track` names the fault in `track.err_bad_name` and
explains that a backslash is a path separator in a tree path.

### 16. [`modules`] [`plinth-host`] [`plugins`] Skip a plugin the file names that discovery does not find

`plugins.json` no longer stops the program when it names a plugin that is not installed. The entry
is removed and the file is rewritten, and the plugin manager reports which name was dropped. Removing
a plugin's assembly is enough; the file no longer has to be edited by hand.

### 17. [`modules`] [`rola-plus-plus`] [`layout`] Read a fetched Vault Layout copy again from the C++ layer

`rola_layout_entries` stopped accepting a compound `truth@<vault>` name and gave the fetched copy
of a Vault's Layout its own `rola_layout_entries_remote` call. The C++ `LayoutScope` now uses that
call for a `truth@<vault>` name, so a copy that was never fetched reports `not_cached` again and
`WorkspaceScope::truth_layout` reads the fetched copy. The `cxx-layout` program compiles and
answers again.

### 18. [`modules`] [`storage`] [`fsck`] Read tree nodes in a full fsck check

`rola fsck --full` now reads a tree node key with `read_tree` instead of the content-only reader, so a healthy store reports clean rather than listing every tree node as missing. A missing, corrupt or malformed tree node is still reported in its matching list. Content keys keep their existing reader, and `storage extract-file` remains content-only.

### 19. [`modules`] [`workspace-analyze`] [`cache`] Tell a changed file by its change time and identity in the digest cache

The digest cache now records a file's change time and the identity the filesystem gives it, and a
file whose stamp is not older than the cache itself is read again. A write that keeps the file's
length and modification time no longer answers with the digest the cache held, which could report
the path clean and leave the change out of a commit. On Windows the change time and identity are
read through Win32. The first run after this version writes the cache again, because the format
changed.

### 20. [`utils`] [`cli-theme`] [`palette`] Draw named colors in the Pretty theme from the terminal palette

In the `Pretty` theme, a color named by the palette, `cyan`, `RED` and the rest, is now written as
the terminal's own sixteen-color entry, so it follows the terminal's theme. A color written as an
exact code, `#RRGGBB`, is still drawn in 24-bit. The `Simple` and `Text` themes are unchanged.

### 21. [`utils`] [`cli-theme`] [`theme`] Lower Pretty on an explicit color depth

A `COLORTERM` that names a depth below 24-bit lowers a listed terminal to the `Simple` theme. An absent depth leaves the listed terminal at `Pretty`.

## Optimized

### 1. [`app`] [`rola`] Make the common commands stop repeating scans, hashes and cache writes

`rola status <PATH>` reads only the file the path names instead of walking the whole tree, and a
whole `rola status` reuses the fetched copy and standing one reading already made; `--no-source`
leaves the variant graph unbuilt. Tree readings load the Workspace's ignore rules once and read
each tree's `.rolaignore` files during the walk that reads its work.

`rola track` reuses the readings its plan made and updates only the cache entries that changed,
and recording a tree reuses the staged scan and writes its nodes and baseline together.
`rola align` records only the files a restore actually wrote, shares one runtime and writes the
cache once; a restore that changes nothing writes neither cache nor journal.

`rola layout fetch --with` skips the full index pre-sync and opens its resources once, and
`rola bring` syncs the index down only when a target version or variant is missing. `rola sync`
exchanges index summaries before any key, skips that exchange when the plan is empty, and
refreshes the Layout's trees from one set of opened resources. `rola layout entries` streams
entries and reads a named entry alone; opening a Layout opens only the shards that hold data, and
a write that leaves the logs past the compaction threshold compacts it once.

### 2. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Write the Tree dock's description when the keyboard leaves it

The Tree dock writes the description of a tree's next version when the keyboard leaves the editor,
before the panel gives the tree up, and on Ctrl+S. Writing it on every keystroke made a file of the
tree's mark change while the words were still being typed, which kept a listing that watches the
tree refreshing; the draft now costs one write per visit to the field, with the words as they stand
when the keyboard goes. A star beside the Track button says the editor holds words the draft does
not, and Ctrl+S saves them without leaving the field.

### 3. [`librorolala`] [`write`] Reuse readings and opened resources in the write flows

`track` builds a plan from one tree reading and passes the stamps, digests and spans it found to
enumeration, storage and the final cache update, so a recorded file is not hashed again and an
apply no longer ends with a whole-tree scan.

Fetching content asks a Vault for the keys a target is missing, batches the nodes of a tree level
into one exchange, and expands a target's tree projections level by level. `bring` resolves its
target versions and variants first and syncs the index down only when one is missing. `sync` reads
only the modified tracked files to plan, skips the index exchange when the plan has no entries,
and refreshes the trees of a Layout from one set of opened resources.

A tree commit writes its nodes as one pack and writes the baseline record with its entries, reusing
the staging scan when that cache is there. A tree retrack reads the version it moves to through the
same Vault-backed structure reading as the other tree paths, so moving back to an older version
brings the directory nodes that version names.

### 4. [`librorolala`] [`write`] [`align`] Skip the files a tree restore already holds

A tree restore wrote every file the version names back over the work, even a file that already
held that content, and the reading that followed hashed every one of them again because their stamps
had changed. A file whose digest the last reading holds, or whose content already hashes to the key,
is now left alone, and the structure is read from the baseline when it holds the version the Layout
names. A tree of several hundred files now restores in well under a second after one file changed,
rather than tens of seconds.

A restore that changes nothing writes neither the cache nor the journal. The files a restore
actually writes are recorded with their content before and after, the digest cache is updated once
for all of them, and the whole restore shares one runtime rather than making one per file.

### 5. [`modules`] [`chunking`] [`chunk`] Cut content with a table-driven normalized gear hash

`Cdc` now looks each byte up in a fixed 256-entry GEAR table instead of computing splitmix64 per byte, and changes its mask at the target length: stricter before it and looser after it. Chunk sizes cluster closer to `min` plus `average` and fewer chunks hit `max`, while the same bytes still cut the same way and manifests written before read back unchanged. `Text` inherits the new cut.

### 6. [`modules`] [`daemon`] Ask a Vault for presence by key and compare index summaries before exchanging keys

Content fetching asks a Vault which of the target keys it holds through an internal
`remote-presence` action and caches the answer for each candidate, instead of listing the whole
store.

Index sync first exchanges a summary of each index's key sets and transfers nothing when the keys
already match. When they differ, only keys in sets the other summary does not name are offered and
carried. Actions can declare themselves internal to daemon exchanges with `Action::EXPORT = false`,
so the presence action has no C ABI entry point or request structure.

### 7. [`modules`] [`layout`] Open only the shards a Layout holds and compact past the threshold on a write

Opening a Layout opens only the shards that hold a snapshot or a non-empty log; an empty shard is
opened when it is first written or refreshed. The compaction threshold and check the daemon kept
now live on `Layout` as `compact_if_stale`, run once after the first successful write of a handle
and never by a read.

`Layout` exposes per-entry visitors so a listing walks shards without copying every entry, and the
Workspace's copy detection recognizes a Layout opened this way by its model-version marker.

### 8. [`modules`] [`status`] Read status against one fetched copy and one standing walk

A status reading opens the fetched copy of the Vault's Layout once and uses it for the ownership
split, the standing and the wrong-base list. The standing is walked once and the wrong base is
filtered from it, and version, variant and comparison reads are cached for the length of the
reading.

The existence reading names each content key once through a set instead of scanning the keys it
has already named.

### 9. [`modules`] [`tree`] Read a tree's rules, work and nodes in one pass

A tree scan reads each directory's `.rolaignore` as it enters that directory, so a tree's own
rules no longer cost a separate walk before its work is read; `TreeRules::load` remains for
readers that want the rules alone. Tree status builds the recorded, staged and work node trees
once and reuses them for both comparisons, and skips a comparison whose two sides are equal.

A staged tree scan is kept in the staging area for its commit, and a commit writes the baseline
record and its entries together. `content_keys` keeps its order while deduplicating through a set.

### 10. [`modules`] [`workspace-analyze`] Read only what a tree comparison needs

A read-only tree reading with nothing lost no longer opens or hashes untracked files, since no
move can pair them; those files are still reported as untracked. On Windows a file stamp reads the
change time and identity through a metadata-only handle rather than opening the file for reading.

The crate also exposes the readings a write flow reuses (`tree_diff_entries`), a single-path check
(`modified_at`) that reads only the file named, and a tracked-only modified reading
(`tree_diff_modified`).

## Feature

### 1. **\[BREAKING!\]** [`app`] [`rola`] Draw query results as tables with short, colored identifiers

Query commands now draw tables where they list records: a header, aligned columns and a color for each kind of value, in place of their previous default templates. A `Uuid` is drawn as its first eight digits, a hash as its first seven, and an object key as bare hexadecimal. Commands that resolve a `Uuid` against a Layout, such as `tree set-refs`, `status` and `layout fetch --with`, accept such a prefix when it names one UUID among their candidates, and `--json` and `--format` keep writing the full values. The `entries` and `layout entries` tables also name the account that holds each entry, drawn as `-` when nobody holds it.

A script that read the old default output has to ask for `--json` or `--format`, or read the table. The progress rows keep their columns, but the theme now chooses their line characters and the translations choose their labels.

### 2. **\[BREAKING!\]** [`app`] [`rola`] Draw version chains as compact lanes with source capsules

`rola status <TARGET>` and `rola vcs-index lookback` draw a version chain as compact lanes: one
column per branch, a branch merged into the chain more than once staying on its column, and a merge
joining that column rather than opening another. Rows are read newest version first, and a variant
merged in beside a version stands just above it. A merged variant whose base version belongs to a
branch is placed there instead of being left out, and the same change written down twice is drawn
once. A variant no link reaches starts its lane at its own node and closes into the version it is
based on, so its line draws no merge the chain does not hold.

Every row keeps the seven-character variant hash, the creator and the italic message. A source
capsule names where the row stands: `(LOCAL:path)` in bright white, `(ORIGIN:path)` in bright cyan,
and `(path)` in bright green when both sides name the same entry. When both sides name the same
entry the remote's path is the one drawn, so a root tree shows the path the Vault knows it by rather
than an empty name; when each side has an entry of its own, both capsules are drawn, the local one
first; and a local capsule naming the Workspace root is `(LOCAL)`, a remote one `(ORIGIN)`, with no
path after the colon. Lane lines cycle green, magenta, yellow and
cyan, and a node is the bright form of its lane's colour. `--no-source` hides the capsules.

`--compact` and `--no-graph` are removed. A caller that passes either has to drop it: the chain is
always drawn as lanes, and `--no-source` is the only switch over the drawing.

### 3. **\[BREAKING!\]** [`app`] [`rola`] [`fs-ops`] Leave a Workspace's `.rola` data out of fs-ops

`rola fs-ops mv`, `cp` and `rm` now leave every Workspace's `.rola` data directory where it is: a
move takes the rest of the tree and keeps the data at the old path, a copy and a removal skip it, and
a path that is `.rola` or sits inside one is left alone. `--allow-destroy-workspace` takes the data
with the operation, which is what every run did before this version.

A caller that relied on moving or removing a Workspace's data passes the flag. The Desktop's own
file operations use the default, so dragging a Workspace root no longer carries its `.rola`
directory with it.

### 4. **\[BREAKING!\]** [`app`] [`rola`] [`layout`] Replace the `truth@VAULT` Layout name with `--remote`, and read a Vault's copy by the Vault

`rola layout entries`, `rola layout tree-diff`, `rola layout path remove` and `rola layout path
move` read the Vault's own Layout with `--remote` instead of naming it `truth@VAULT`. The flag takes
no value and names the Vault the Layout being worked in tracks, and on the two writes it asks that
Vault to change its own Layout. `--layout` names a Layout of the Workspace's own and nothing else,
and a name written `NAME@VAULT` is an unknown name in every command, in the library and in the C ABI.
Writing `--remote` beside `--layout` is refused where the flags are read.

`rola fetch` and `rola layout fetch` lose `--layout`: the path and `Uuid` words of `--with` are read
in the copy of the Vault's Layout the fetch has just written, or in the Layout being worked in when
no copy of that Vault is here; a word inside a tree the copy names is read from the structures the
tree pins.

The C ABI splits the surface by meaning. `rola_layout_entries` reads a Layout a place holds, and
`rola_layout_entries_remote` reads the copy of a Vault's own by the Vault rather than by a compound
name. `rola_write_layout_move_fetched`, `rola_write_layout_soft_delete_fetched` and
`rola_write_layout_remove_fetched_entry` take the Vault where they took `truth@VAULT`, and an empty
Vault name is refused as an argument.

The Desktop reads and writes a Vault's copy through those calls rather than through the command
line, so a place names the Vault of its address, which need not be the one the local Layout tracks.

Breaking: a name written `NAME@VAULT` is no longer a Layout. A run that writes one to a command that
changes a Layout is answered as an unknown name, which exits 11 rather than 190, and no shim is kept
for the old spelling.

### 5. **\[BREAKING!\]** [`librorolala`] [`write`] [`sync`] Carry the rewind-all switch across the C ABI and the bindings

`RolaWriteSyncRequest` now carries `rewind_all`, and `RolaSharp`'s `SyncRequest.RewindAll` and the C++
`SyncRequest::rewind_all` fill it. A plan made with the field names every entry this account holds
whose local version is below the Vault's as `rewind`, and applying that plan moves those entries back
without moving content. `rewind_path` stays the command line's alone, so a caller that wants one
entry moved back asks for every held entry and reads the plan to see which ones may move; a zeroed
request still moves nothing back.

`ROROLALA_ABI_VERSION` is now 10301. A caller built against the previous header has to be rebuilt to
name a rewind; the fields the request already carried stay where they were.

### 6. **\[BREAKING!\]** [`modules`] [`protocol`] Negotiate action versions and state the model version of a store and a Layout

An action now declares the API it belongs to and which version of that API it is, beside the id it answers to. The daemon's build script reads the three together and writes the table of every action the build serves, so a row and the behavior behind it cannot disagree, and two actions claiming one API and version stop the build.

`capabilities` (id 21) is what two ends run before an action is chosen. Each sends the protocol version it speaks and, for every API, the versions it can run. Both take the lower protocol version, and for each API both of them name, both take the highest version at or below it. The selection is pure and symmetric, so the two ends reach the same table from the same pair without an exchange to agree on the first, and `proc_action_by` asks the peer for the id that answers for the chosen version.

Action ids are `u16` end to end. The request carries one, and the two bytes that confirm it are the whole id rather than its low half. An id above 65535 is refused by the build, and an id a build does not serve is answered with `UnknownAction`.

A store states the model version its content is written in, as `version` in `rolast.toml`, and a Layout states its own, in `model-version` inside its directory. This build writes 1 and reads every version up to it. A store or a Layout above that is refused with the version found and the version read, before anything is written into it, and a configuration that states no version is read as 1.

Breaking: the request names an action with a narrowed id and the confirmation echoes the whole of it, so a daemon and a program have to be built together and an earlier pair cannot reach this one. A repository is not broken by the version a store or a Layout now states: this build reads everything an earlier one wrote, and refuses what a later one writes.

### 7. [`app`] [`rola`] Adjust the history of a place inside a tree

`rola tweak`, `rola cut` and `rola collapse` now resolve a path inside a tree to the entry it names rather than to the tree. The chain they adjust is the entry's own: a tweak rebuilds the versions above the point it edits, a cut starts a new chain from a kept version and gives the entry a fresh `Uuid` unless `--keep-uuid` is given, and a collapse folds the local versions into one. The record goes into the tree's staging area with the entry change beside it, and the work is brought up to the version whose content is the same, for a file's content or a tree's files. A plain file inside a tree still names the tree.

### 8. [`app`] [`rola`] Make the Workspace root a tree with local refs

The Workspace root can now be a tree. `rola tree init . --set-name NAME` clears the root and makes an empty root tree, and `rola bring <TREE> . [--set-name NAME]` takes a tree the Vault holds over the root; both delete everything under the root except `.rola` and `.rola-tree`, clear the local Layout, and ask for confirmation unless `--force` is given. A root tree's first name waits in `.rola/info/tree/current`, and the first `sync` creates the Vault entry under it and writes `.rola/info/tree/refs/NAME`. `rola tree refs` lists the names, `rola tree set-refs` creates or moves one, and `rola tree rm-refs` removes one. `rola retrack . <REF>` switches the root through a name, `rola retrack . --fork --set-name NAME` forks a root tree and names the result, and `rola status .` draws `(current:NAME)` and `(REF:NAME)` beside the root entry's version. A collecting run reads the names as roots, so a tree only a name reaches survives, and a name that cannot be followed stops the collection. A root tree is settled like any other tree: `rola align . --restore` puts its work back to the version it records, and a position inside it is put back with `--restore-modify` or `--restore-staged`; a plain file inside it is recorded with `tree add`, `track` or `fs-ops`.

### 9. [`app`] [`rola`] Name status rows by version hash and accept them in bring --join

`rola status <FILE>` and `rola vcs-index lookback` now name each row by its version hash.
`--show-variant-hash` adds the variant hash in a column to the left, and `--json` reports
`version_hashes` by version number so a script reads the same hash the terminal shows.
A spine row names the version its variant produced, so the top row names the highest version,
while a merged variant row names the version it is based on.

`rola bring <HASH> --join <FILE>` accepts a variant hash or a version hash, whole or as a head. A
version hash names the variant it points at, and the report names that resolved variant. The same
resolution applies to the tree variant merge.

### 10. [`app`] [`rola`] See every place a `Uuid` sits before its ownership moves

A `Uuid` may sit at a Layout path and at positions of any number of trees, the positions inside a
pinned tree included, and `rola hold` and `rola giveup` now judge a move over every place the entry
sits. A path that names a position inside a tree resolves to that position rather than to the tree
over it, and a directory name brings in every position under it, each its own `Uuid`.

A claim reads the version of the places the run named. Letting go, without `--force`, requires
every place of the `Uuid` to be at the version the Vault's Layout names and to hold only what the
place records; a place whose work was changed refuses the run and is named. A file position's work
is clean when the file's digest is its projection, and a tree position's work is clean when its
directory scans to the structure its projection names. `--force` goes past the version and the
work, and never past the holder.

What the Vault agrees to is written to every place afterwards: the fetched copy of the Layout for a
Layout path, and the staging area for each tree position. The tree's version is still the one a run
that names its root commits. A staged change to an owner alone is not work, so a handover of one's
own leaves a tree that still agrees with what it records. The structured answer lists every place
the `Uuid` sat at as `occurrences`.

### 11. [`app`] [`rola`] [`align`] Settle tree positions with rola align

A path inside a tree is now settled as the position it is. `rola align` reads a path from the Layout
or from the nearest tree's staged or recorded structure, including a position inside a pinned tree.
`--delete` confirms a lost position gone by taking it out of the tree's staging area, `--rename`
confirms a move the reading found and stages the position at its new path, and `--break` takes the
move back. `--move TO` asserts a move to another path in the same tree, another tree, or the Layout;
the position keeps its `Uuid` and version and moves into the destination's staging area or the
Layout, and the `.rola-tree` mark follows a tree position that crosses between the two. A Layout
tree moved into a tree becomes a position and loses its own mark, while a tree position moved out
to the Layout becomes a Layout tree with a mark, baseline and local id.

`--restore-move`, `--restore-modify`, `--restore-staged`, `--restore-delete` and `--restore` put back
a position's move, content or loss, and `--restore` on a tree root writes the trees its positions
pin. A move onto a `Uuid` the destination already names is refused, and nothing changes. A removal
already staged can be put back with `--restore-delete` or `--restore` before the tree version is
recorded.

A position the ignore rules govern is refused unless `--include-ignored` is given. A position inside
a pinned tree is read and restored, and moved with `--move`; the tree's reading reports the pinned
tree itself as modified, so `--rename` and `--break` settle positions the tree holds directly.

A plain file inside a tree has no `Uuid` or version to settle: align refuses it as `not_an_entry` with
exit code 221 and points to `tree add`, `track` and `fs-ops`. The help and the other refusals say the
same. The staging change and the files a run rewrites under the path it named are journaled, so
`rola undo` restores the staging area and the Layout as the run found them; a file whose work was
never in the store is reported when undo cannot write it back.

### 12. [`app`] [`rola`] [`bring`] Bring a place inside a tree with rola bring

`rola bring` now lands a reference inside a tree as a position of that tree rather than as a Layout
entry. The version's content goes into the work, the tree's staging area records the record and the
projection, and the Layout is left as it was; the tree's version is still committed by a run that
names its root. The record is written with the content key `bring_in` read while it brought the
content in, so the position names what is in the work rather than a key read again from the version.

A landing is read against the tree's staged structure and the work, so a path the tree already
holds, a path below a file or a position, or a place an earlier reference of the run lands at is
refused before anything is written. A reference that would pin the tree holding the landing, or a
tree above it, is refused, since the version would name the structure that names the position. A
landing inside a tree is accepted even when the Layout already names the same `Uuid` at a path of
its own, since the two records are allowed to coexist; only a Layout-level landing is refused as
already held.

### 13. [`app`] [`rola`] [`fs-ops`] Move and copy places trees hold with rola fs-ops

`rola fs-ops mv` and `rola fs-ops cp` now keep a tree's staging area in step with the Layout. A path
of the Layout that lands inside a tree becomes a position of that tree, a position that leaves a
tree becomes a path of the Layout, and a position moved between trees keeps its record with its
`Uuid` and version. A move always keeps the `Uuid`; a copy gives the copy a new `Uuid` unless
`--keep-uuid` is given. Keeping the `Uuid` needs a tree on one side, and a copy between two paths of
the Layout refuses the flag with exit code 110. A kept `Uuid` the Layout already names is refused
where the copy lands at a path of the Layout, since one entry has one path.

The mark follows the content. A Layout tree entry that moves into a tree must have no staged work,
and its `.rola-tree` mark and staging area come off. A position pinning a tree that moves out to
the Layout, or is copied there, leaves a `.rola-tree` mark, a baseline and a local id where it
lands. A tree copied or moved into a tree stops being a tree of its own. A move into a tree is
refused when the source directory holds Layout entries other than the path being moved, and when a
Layout tree entry still has staged work. A position inside a tree that pins another tree is refused
by `mv` at either end and by `cp` at the destination, before any work moves; `rola align --move`
moves such a position. A copy writes the new position or Layout entry at its destination and leaves
the source as it was; a move takes the source out of the records that held it.

A destination a move or copy involving a tree would overwrite is refused with exit code 111 before
any work, staging or Layout changes: a place of a tree already taken by its staged structure or by
a file, directory or link on disk, and a path of the Layout an entry already names when a tree
position is the source. The staging changes the operation makes on tree entries are journaled, so
`rola undo` puts them back with the files it moved or copied.

### 14. [`app`] [`rola`] [`logging`] Add runtime logs with level colours

`rola` writes runtime diagnostics to standard error. A line at `info` is the message alone; a line at another level is headed `Trace:`, `Debug:`, `Warning:` or `Error:`, drawn in the colour of its level: `Trace` cyan, `Debug` gray, `Warning` yellow, `Error` red. `RUST_LOG` selects the level and defaults to `info`: `Debug` and `Trace` stay hidden until it names them, and it selects by target, which a line does not write. `--no-log` turns the diagnostics off, and `--no-color` or a plain theme writes the head without colour.

While a terminal progress bar is drawn, a log line is written above it and the bar is redrawn below. Logs never reach standard output.

`rola-daemon` writes the same lines under the `rola::daemon` target: one when a connection requests an action, one when the action starts, and one when it finishes or fails. An action also names each entry it changes, `Held`, `Given up`, `Created`, `Removed`, `Moved` or the version a set names, and both ends of the exchange write that line. `librorolala` writes the same kind of line for a local write: each version `rola track` records, each path `rola align` acts on, each entry `rola bring` lands and each file a sync pulls is named in a line of its own.

### 15. [`app`] [`rola`] [`retrack`] Move a place inside a tree back with rola retrack

`rola retrack <path>` now resolves a path inside a tree to the entry it names rather than to the tree. A version target moves the version the entry pins, an entry target switches its `Uuid` from the local Layout or the fetched copy of the Vault's Layout, and `--fork` gives it a fresh one. Unless `--only-index` is given, the target version's work is written back as well: a file's content, or a tree's files. Work that was never recorded is refused until `--force` is given. The record goes into the tree's staging area with the entry change beside it, and the tree's next `rola track` records it in the tree version. A plain file inside a tree still names the tree.

### 16. [`app`] [`rola`] [`skills`] Add `rola skills` to install and remove the bundled skills

`rola skills install` writes every skill under `res/skills` into `~/.agents/skills`, one directory
per skill, and `rola skills uninstall` removes them. The skills are embedded in the program at
build time, so an installed binary carries them with nothing beside it. More skills, or another
source root, are added to `SKILL_SOURCE_ROOTS` in `app/cli/rola/build.rs` and need no command
change.

Installing replaces a skill directory whole, so a file an older version left and this one does not
carry is removed with it. Uninstalling touches only the skill names this build carries, leaves every
other skill under the user directory alone, and reports a skill that is already gone rather than
treating it as a failure.

### 17. [`app`] [`rola`] [`status`] Add `--no-cache` to `rola status`

`rola status` now writes the stamps and digests it verified to the Workspace's analysis cache, so
the next reading can reuse them instead of reading and hashing unchanged files again.
`rola status --no-cache` leaves the cache as it was. The flag is listed in the command's help and
completion.

Library callers choose the same behavior with `StatusReadOptions`, and the C ABI
`rola_status_locate` keeps reading without writing.

### 18. [`app`] [`rola`] [`status`] Draw `rola status` findings with bright symbols and whole-line merge errors

Each finding in the status list is now two spaces, one symbol, one space and its text, with the
symbol carrying the colour and the text plain. Structural changes use `+` bright green, `-` bright
red, `>` bright blue for a move, and `*` bright yellow for a move that also changes content. A
modified entry uses a bright green `*`; one nobody holds uses a red `*` on a red line, and one that
has to be claimed first uses a yellow `!` on a yellow line.

A tree's rows use `?` in bright green for an unstaged add, bright red for an unstaged delete and
bright yellow for an unstaged modify, `-` in yellow for a partly staged change and `*` in green for
a fully staged one, and a conflict keeps the partial mark. A merge line begins with `&` and is
yellow as a whole; a broken merge is red and names its reason in parentheses at the end, and a
moving merge adds a second `>` line naming the paths it moves between.

The gray that marked a modified entry is gone, and every symbol is drawn in the bright form of its
colour.

### 19. [`app`] [`rola`] [`status`] Present positions as their own changes in tree status

A position inside a tree is one place its `Uuid` sits. `rola tree status`, and `rola status` inside a
tree, draw each change at a position as a line of its own. Each line names the position's path, the
`Uuid` it follows, the version it pins, what it targets and, when the staging area records a move,
the move: a version update reads `<uuid>@<old> -> <new>`, a `Uuid` update reads
`<old> -> <new>@<version>`, and a new position writes only its new `<uuid>@<version>`. The `Uuid`
and version are shortened to their heads, eight and seven hexadecimal characters, with the identity
and revision roles; `rola tree diff-stat` adds the same short identity, and the whole values stay
in structured output.

Structured workspace status output carries `kind: "entry"`, `uuid`, `version`, `target_kind` and
`update` for each change. The human workspace drawing folds those positions into each tree's
content line and leaves the detail to `rola tree status`.

A named entry's chain now names who holds it, in `rola status <PATH>` and in
`rola vcs-index lookback`; a plain file inside a tree is still not a name of its own.
`rola tree ls-tree` lists a position as `160000 entry <uuid>@<version>` and its path. The library's
`TreeDiff` gains `entries` for changes to positions, since the Layout walk does not read inside a
tree.

### 20. [`app`] [`rola`] [`support`] Add `rola support` to print what this build reads and what the place states

`rola support` prints every action this build answers to, by its four-digit id, then the newest model version of a store and of a Layout it reads. When the run is inside a Workspace or a Vault it adds that place's path and the two versions the place states, each marked `supported` or `unsupported` with the newest version this build reads.

A version above this build ends the run with the status an incompatible version takes and a hint to update `rola`, and `--json` answers the same reading as data. It reads no daemon: what the build is comes from the build, and what the place states comes from the place.

### 21. [`app`] [`rola`] [`sync`] Publish a version behind the Vault's with `rola sync --rewind-path` and `--rewind-all`

`rola sync` can now move the Vault's entry back to the version this Workspace holds, which is how a
reset made with `rola retrack` is published. `--rewind-path <PATH>` names one entry, and
`--rewind-all` names every entry the account holds. The two are refused together, and beside
`--down-only` and `--no-layout`.

Only the account holding an entry may move it back, and only when this Workspace's version is
provably on the chain below the Vault's. A Vault version the index cannot compare is still pulled
down rather than overwritten, and an entry held by another account comes down with the rest.

No content moves: the version below the Vault's is already in the Vault's index and store. The plan
draws each rewind before the run asks, `--force` answers the question, and a `--dry-run` writes
nothing. The versions above the one moved back stay where they are, so a later `bring` or `retrack`
reaches them. The C ABI carries the same choice as `rewind_all` on `RolaWriteSyncRequest`, and the
C++ and C# bindings fill it; a caller that wants one path moved back asks for every held entry and
reads the plan to see which may move.

### 22. [`app`] [`rola`] [`sync`] Refresh the trees a Layout names when a sync moves down

`rola sync` now refreshes the entries of every tree the Layout names after a run whose direction
includes down, using the same refresh as `rola tree refresh-entries`. `--skip-tree-entries` leaves the trees at
the versions they pin, and a dry run reports without refreshing. A tree that cannot be refreshed is
named with its error in `refresh_failed`, separate from the blocked positions, so a storage failure
does not read as modified work. A position whose work was changed
here is reported and not overwritten. A tree that cannot be refreshed is named in the result
without stopping the run, and the result carries how many positions were brought forward and which
were blocked, as `refreshed` and `refresh_blocked`.

### 23. [`app`] [`rola`] [`track`] Record a place inside a tree with rola track

`rola track <path>` now records a path inside a tree without naming the tree's root. A plain file becomes a new entry with its own `Uuid` and version, and a path that is already an entry moves to the version the run records. The record is written to the tree's staging area under `.rola-tree/staging`, with the entry changes beside it, so `rola tree status` shows the change and the tree's next `rola track` records it in the tree version. A path inside a position that pins another tree makes a version of that pinned tree and moves the position to it. The Layout holds no entry for any of these: the tree is still one entry of the Layout. A path inside a tree is read by that tree's own `.rolaignore`, so naming an ignored path is refused unless `--include-ignored` is given. A file name component holding a backslash is refused rather than split into a phantom subdirectory. The staging change is journaled, and a tree commit that clears the staging records it too, so `rola undo` takes the staged version back or restores both the old tree version and the staging the commit cleared.

### 24. [`app`] [`rola`] [`tree`] Draw `rola tree status` with the symbols, counts and hints of `rola status`

`rola tree status` now draws its reading the way `rola status` draws a workspace: a bright symbol
for each kind of change, a block header that counts what the block holds, a `Warning:` line when
the tree cannot be recorded, and `Help:` lines that name the command to run next. `rola status`
inside a tree draws the same lines, because the two share the drawing.

`rola tree diff-stat` colors its change letters in the same language and marks a tree that cannot
be recorded with a `Warning:` line.

### 25. [`app`] [`rola`] [`tree`] Fold what a directory holds into the tree's places

`rola tree init` now folds the Layout entries under a directory into the tree's first staged
structure as positions. An entry with a version becomes a position keeping its `Uuid`, its record
and the key it projects to. A file entry the Layout names no version for has nothing a position
could pin: the Layout stops naming it, and its work stays in the directory as unrecorded work. A
directory that was a tree of its own becomes a position pinning the version its mark stood for, and
its `.rola-tree` mark, baseline and staging area come off; a tree entry with no version stays a
tree of its own, and what it holds stays its own.

A tree the collapse would take in while it still holds staged work is refused with exit code 96
before its mark is taken. The confirmation names the recorded files and trees under the directory
as the entries the first version records. The Layout entries the positions replace are removed
after the staged structure is written, and the staging area names each new position as a `U`
change.

### 26. [`app`] [`rola`] [`tree`] Refresh the entries a tree records with rola tree refresh-entries

`rola tree refresh-entries` brings the entries a tree records to the versions the Vault holds. Each
position is read by its `Uuid` against the copy of the Vault's Layout the last fetch left in the
Workspace; a position whose version moved has the new version's content written into the work and
its record and projection written into the tree's staging area. The tree's own version is not
committed, and `rola track` on the root still records it.

A position whose work was changed here is reported as blocked and left as it stands, and a `Uuid`
the copy names no version for is reported as unknown. The head version of a position is read from
the local Layout when the Layout names a path for its `Uuid`, and from the fetched copy of the
Vault's Layout otherwise; a local entry with no path does not count as a head. A position pinning a tree is refreshed from
the inside first, even when the Vault's Layout names no version for the outer position: the version
it pins is read as a structure, its positions are refreshed, and a change makes a version of the
inner structure and then of each structure that pins it, outward. When nothing inside moved and the
outer `Uuid` has no version in the copy, the position is reported as unknown. That takes an account
to name as the creator, and the versions made say `refresh entries`. When the content a position
moves to is not in the local store, a refresh brings it from a bound Vault before writing the work,
so an ordinary fetch followed by a refresh succeeds without a fetch of the content. The command
needs a tracked Vault and a copy fetched here, reports the positions it updated, blocked and could
not name, and exits with 94 for arguments or a run outside a Workspace, 95 for a path outside a tree
and 99 for a tree or copy it cannot read or write.

### 27. [`app`] [`rola-daemon`] [`cfg`] Add `rola-daemon cfg` to read and change the machine's preferences

`rola-daemon cfg` lists every preference as `key = value`, one a line. `cfg <KEY>` shows one key,
`--value` shows only its value, `cfg <KEY> <VALUE>` writes it, and `--check` checks the file
against the schema, refusing a key the schema does not name and a value of the wrong kind. A write
refuses a file it would reduce, so an unknown key is reported rather than dropped. The listing is
also drawn through `--format` and `--json`.

`--disable-auto-creation` is a run flag: a daemon started with it makes neither the default
Vault's directory nor the Vault.

### 28. [`app`] [`rola-daemon`] [`web`] Serve a read-only web view of the registered Vaults

`rola-daemon --web` starts an HTTP listener on `127.0.0.1` beside the daemon and serves a
read-only view of every registered namespace. `--no-web` keeps it off for one run, and
`--css <FILE>` adds a stylesheet after the embedded one. The new `[web]` section holds `web`,
`web-http-port`, `web-style` and `web-style-override`, and the run's flags come before the
machine's preferences.

The view has three tabs: the Layout as one tree with holder and kind filters, the same entries
grouped by holder with the unheld ones under `?/`, and the version index by object kind. An entry
page shows its fields, its version chain and, for a tree entry, its root node. Pages send no
content bytes and accept no form that writes.

The embedded styles are `default`, `drafting` and `retro`. The preference schema now carries
integers, decimals and strings, so both windows edit the port and the style names, and the
override has a file picker.

### 29. [`app`] [`rola-daemon-gui`] [`preferences`] Add a Preferences page to the window over the daemon

Both windows, the Win32 one and the GTK 4 one, gain a Preferences tab. It lists every key under
its section, shows the sentence the daemon's schema holds for it, and checks or clears a switch by
calling `rola-daemon cfg`. The keys, kinds and sentences are compiled in from a header generated
by `cargo dev daemon-gui` from the schema, so the page cannot list a key the daemon does not have.

### 30. [`app`] [`rola-migrate`] Add `rola-migrate`, the program a migration tool ships as

`rola migrate <tool>` is handed to `rola-migrate` beside the program, the way `rola daemon` reaches `rola-daemon`, and every word after `migrate` is passed on as it was written. The program carries a table of tools, lists what it carries when asked for nothing or for `--help`, and ends a run with the tool's own code: 0 when it finished, 1 when it did not, and 2 when the word named no tool this build carries.

A tool is one file under `app/cli/rola-migrate/src/tools`: its name is the file's in kebab case, `tree_bumper.rs` is `tree-bumper`, and the first line of its `pub fn migrate_tool_entry` doc is what the listing shows. The table and the module that declares the files are written from the directory by the build script and compared by `cargo ci generated`, so adding a tool is adding a file. The program parses its own flag with `arg-picker` and leaves each tool to parse the rest the same way, without mingling.

The first tool is `tree-bumper`. It rebuilds a tree recorded as one flat `RLTR` structure into the nodes this build reads, moving the whole version chain rather than its tip so the history stays readable, and moving each tree's baseline with it. A tree with work staged and never recorded has that staged structure converted as well, so a reading of the tree does not stop at it. Nodes are written first, the Variants and Versions as one index pack after them, and the Layout entry last, so a run that stops partway leaves the entry where it was and a second run finishes what is left. A Workspace's fetched Layout copies are migrated with it, and a Vault's Layout the same way. `--dry-run` says what would move and writes nothing, and `--at` names the Workspace or Vault from outside it. The old objects are kept, and the collecting grace takes them when nothing names them.

The program is laid out by `cargo dev export-cli` beside the others, and its README states what a tool is and what a machine needs to check one.

### 31. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Mark a tree's positions as entries in the Desktop tree

The Desktop's tree panel now keeps the kind of each path on its rows and writes an `entry` mark
beside the name of a position, so a place a `Uuid` sits is told apart from the file or directory it
projects to.

### 32. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`sync`] Rewind every held entry from the Overview's sync strip with Shift

Holding Shift on the Overview's Upload only button now asks to move back every entry this account
holds whose local version is below the Vault's, instead of forcing the upload. A question states what
the rewind moves and that the newer versions stay in the Vault's history; the run begins only after it
is confirmed, and the warning for a part left out follows when the scope leaves one out. Update only
and Sync both ways keep the forced run they had, and the up button's tip while Shift is held names the
rewind rather than a forced change.

### 33. [`librorolala`] [`tree`] Carry a tree's positions across the C ABI

The C ABI's `RolaTreeEntry` now carries what a position pins. `rola_tree_entry_kind` answers `entry`
for a position, and `rola_tree_entry_entry_target_kind` answers `file` or `tree`;
`rola_tree_entry_uuid`, `rola_tree_entry_version`, `rola_tree_entry_owner`,
`rola_tree_entry_description` and `rola_tree_entry_preference` carry the record the position holds,
with the version in hex. Each accessor answers an empty string when the path is not a position, an
owner answers empty when nobody holds the entry, and a preference answers empty when none is named.
The mode, storage and target accessors answer empty for a position. The FFI notes on
`rola_tree_structure` state the entry handles and their release.

The C tests build a tree holding one position pinning a file and one pinning a tree, check each
accessor on both, and check the empty answers on the plain paths. The generated C# binding carries
the new calls.

### 34. [`librorolala`] [`write`] [`entry`] Read and write a place inside a tree

A version command names a path of the work, and that path may be a position inside a tree rather
than a Layout entry. The new `write::entry` layer answers which one it is: `locate` reads the
Layout first, then the staged structure of the nearest tree or what that tree records when nothing
is staged, and follows a position pinning a tree into that tree's own structure as deep as
positions go, stopping on a projection it has already walked and beyond the node depth limit. It
answers the identity, the record the path stands at and where the result goes back to.

`write_back` writes a Layout entry where it stands and writes a tree position into the tree's
staging area under its lock, with the entry change recorded beside the structure. A position held
inside a tree that is itself pinned is a place of another version's structure, so `write_back`
refuses it and `write_position` writes it through `write_inside`: each inner version is made
first, then each structure that pins it moves to the version made, and the outermost position is
written back last, so a failure leaves the structures above it unchanged.
`write_back_projecting` lets a caller that already holds the content key write the record without
reading the version again.

The layer reads the content key a version projects to, lists every position a structure holds with
the positions inside pinned trees included, and keeps the `U` and `V` record of the staging area in
step with each write.

### 35. [`librorolala`] [`write`] [`journal`] Record a tree's staging in the journal so undo puts it back

The journal now records a tree's staging state as a `tree_staged` effect: the staged structure, the
entry changes and the conflict list before and after the run. `rola undo` restores that state, so a
run that took a position out of a tree, moved one or confirmed a rename puts the staging area back as
it was, beside the Layout entries the same run wrote. `track`, `retrack`, `tweak`, `cut`, `collapse`
and `fs-ops mv` or `cp` record the same effect for the staging changes they make on tree entries, and
a tree commit that clears the staging records it too, so undo restores both the tree's Layout version
and its staging. A run that rewrites files under the path it
named journals them as file effects too. The history reading names the effect
`tree_staged`, with the tree as its path and `changed` as its state, and the C# record lists that
kind.

### 36. [`librorolala`] [`write`] [`sync`] Carry and put back what the positions in a tree pin

A tree position names a version of its own and the content that version projects to, and a transfer
now carries both. The keys a chain collects walk each position's version chain, the content a file
position projects to, and the nodes and content of a tree position, with seen sets keeping a
position that points back at what was already walked from being followed for ever. Writing a tree
back writes a tree position's projection as the tree it names, and removes the paths an old
projection named that the new one does not, keeping work neither projection named.

A fetch of a tree brings the content each position reaches and, for a recursive run, the chain each
position stands on, so a tree holding a tree position arrives whole in a store that had none of it;
what a position cannot read or fetch leaves the target reported as missing rather than counted as a
success. A fetch also makes sure the index holds the version each position pins, syncing it when
the run allows it and refusing when the run forbids the sync. A collecting run keeps the version
each position pins, so its index objects and the content it names stay live with the tree. An
existence check follows the positions as well: a tree whose pinned content is missing from the store
answers as not held.

### 37. [`librororala`] [`write`] Guard tree positions in tree add, status and sync

`rola tree add` now skips a path whose work changed at an entry position and warns with the path, the `Uuid` and the version it pins, hinting at `rola track <PATH>`; a changed position under a directory scope or a lost position under one is skipped the same way, while an unchanged position is no change and no warning. `--force` stages the changed position as the plain file or directory the work now reads as and detaches it.

`rola status` draws each position change under its tree's content line as `<path> (entry <uuid>@<version>, <change>)` with short identity and revision heads, a mark per change kind and a hint at `rola track <PATH>` when one is unstaged. `rola tree status` hints at `rola track <PATH>` when the unstaged changes include a position, and hints at `rola tree add` only for plain unstaged work or untracked files. The structured status output is unchanged.

`rola sync` plans position-level moves inside a tree (`positions` on the plan, the C ABI `RolaWriteSyncPosition` and the C# and C++ bindings) and reports the tree as `ungrounded` when a position's local version chain or content is missing from the local index or store, `refused` when another account holds a changed position, and `diverged` when a changed pin does not descend from the old pin or the Vault's Layout version, which `--force` sends. The Vault validates each tree version before writing it: every position it reaches must have its version chain in the Vault's index and its content in the store, and a changed position another account holds is refused unless the caller administrates the Vault. A version that fails validation is answered as the new `EntryWrite::Ungrounded` (`RolaDaemonEntryWriteKind_Ungrounded`) and leaves the Vault's Layout unchanged.

The C ABI gains `force`, the skipped-position accessors and `RolaWriteTreeAddSkipped` on `rola_write_tree_add`, and the new skipped and positions fields are carried through the C# and C++ wrappers.

### 38. [`modules`] [`chunking`] [`chunk`] Cut UTF-16 and UTF-32 text at their line ends

`Text` recognizes single-byte, UTF-16 LE/BE and UTF-32 LE/BE text from byte-order marks or fixed-width zero-byte layouts. Wide encodings hash one byte per code unit so zero padding does not flatten the hash, and cuts move to the matching code-unit newline, so editing a line keeps the other lines as chunks in these encodings too.

### 39. [`modules`] [`chunking`] [`policies`] Add the maya-binary-basic chunking policy

`maya-binary-basic` cuts a Maya binary document at its scene nodes, at content-defined runs inside
the groups large enough to split, at runs of connection records inside the connection list, and at
content-defined runs inside a leaf wider than 64 KiB. A save rewrites the file from its first byte,
so a cut at these inner boundaries leaves the nodes, connections and mesh bytes the save did not
touch as chunks the store already holds. The policy claims `.mb`.

The corpus of ten patterns is captured from Maya 2023, over a Steve character chain and a cake
chain. Over it the policy scores 0.697 against 0.589 for `cdc-1k`, the best general cut, and the
score is recorded in `modules/chunking/corpus/maya-binary-basic/SCORE.md`.

### 40. [`modules`] [`chunking`] [`policy`] Recognize a chunking policy by its content signature

`Policy` gains `recognizes(content: &[u8]) -> bool`, and the generated registry exposes `claiming_content` returning the matching policy in name order. `psd-basic`, `blend-basic` and `maya-binary-basic` implement the check, so content without an extension can select the same policy its file would.

### 41. [`modules`] [`daemon`] [`preference`] Give the daemon a preference schema, a default localhost Vault and automatic creation

The daemon's `preference.toml` now has `[auto-create]` (`directories`, `vaults`) and `[registry]`
(`register-default-vault`) beside `[security]`. Every key is declared once as a field, and the
build reads the fields, their kinds and their documentation into a schema: the `cfg` command and
the window over the daemon list, write and check a key from that one table.

The namespace table always names `localhost`, pointing at the Vault under `local-vault` in the
machine's data directory, unless the file names one of its own or `register-default-vault` is
false. A listening daemon makes that Vault when it starts: the directory when `directories` allows
it, and the Vault in an empty directory when `vaults` allows it. `--disable-auto-creation` turns
both off for one run. A directory holding anything is left alone.

A daemon that cannot start now stops rather than waiting for a cancellation it will never be sent.

### 42. [`modules`] [`status`] Let a status reading choose whether it writes the analysis cache

`StatusReadOptions { cache }` and `Status::read_with` let a caller decide whether a status reading
writes the stamps and digests it verified to the Workspace's analysis cache. `Status::read` keeps
its old behavior and writes nothing, and the C ABI `rola_status_locate` still calls it.

`rola status` asks for the cache unless `--no-cache` is given.

### 43. [`modules`] [`storage`] [`choice`] Choose the fallback cut from sampled content and size

When no extension claim or forced cut decides, storage reads up to three 8000-byte windows from the opening, middle and end instead of only the first bytes. Text is recognized across UTF-8, UTF-16 and UTF-32 and also requires a printable share for single-byte content. Content with a matching policy signature uses that policy, including on the transfer path that has no extension. High-entropy content at 7.5 bits per byte or more stays Raw and uses 64/256/1024 KiB cuts from 4 MiB and 256/1024/4096 KiB cuts from 64 MiB, while other large binaries keep the 16/64/256 KiB cut. File writes and transfers take the same sample and choose the same way.

### 44. [`modules`] [`tree`] Record positions in a tree as a fourth node kind

A tree version can now name a `Uuid` version at a path without a Layout entry of its own. A
position is a fourth node entry kind, numbered 4, holding the identity it follows, the target
kind (`file` or `tree`), the owner, the version it pins, its description, the preference it
carries and the projection key. A file position projects to the content key of the version it
pins, and that key counts among the content of the tree. A tree position projects to the root
node key of the pinned tree, which is read as the nodes of that tree and is not counted as
content. A position pinning a tree also keeps the description key of the pinned version's root
node, since the work cannot rebuild a root that says something. A root version and a projection
with no key are refused, as is a file position carrying a tree version's description key.

The node format stays at `RLTN` version 1: the frame and the entry layout are unchanged, and the
kind set grows by one. A file, a directory and a symbolic link are kinds 1, 2 and 3, and a reader
that does not know kind 4 refuses the node as malformed rather than reading its bytes as another
kind. A position is a leaf of its parent, a path is named once, and the same `Uuid` may sit at
several paths of one tree, each pinning its own version and carrying its own owner, description
and preference. Any field of a record that changes changes the node bytes and so the tree version
it sits in. Status and merge treat a position as the file or tree it projects to: a file position
whose work no longer matches its projection reads as a modified position, and a scan produces a
plain file entry for it, which is what lets `tree add` detach it and `track` record a new version.
A restore of a tree writes a file position's content where it stands. The daemon's read-only web
view lists a position as `entry` and links its projection, `git-rola` reads a file position as
its file and refuses a tree position, and the legacy flat-structure reader in `tree-bumper`
refuses a position.

The staging area records the changes a commit would carry beside the staged structure, in
`.rola-tree/staging/entries`. A line names one tree-root relative path: `U` for a path that
gained a position or changed its `Uuid`, with `-` for a path that held none, and `V` for a
position of the same `Uuid` whose version moved, with the old and new keys in hex. A partial
`rola tree reset` recomputes this file from the recorded and the remaining staged structure, so the
changes of the paths it did not reset stay written down. A tree path is split on `/` only, and a
component holding a backslash is refused rather than read as a subdirectory. A backslash, a
tab and a newline in a path are written `\\`, `\t` and `\n`. The lines are sorted by path, one
per path, and describe the difference between the recorded and staged structures; a removed
position writes no line, since the structure difference already says it, and a change to an owner
or a description alone moves neither the `Uuid` nor the version and writes no line. A missing or
unreadable file reads as no record, and a reading then falls back to the structure's own
difference. A staged structure equal to what the tree records stages nothing: the structure and
its entry changes are removed. The file is removed when nothing changed and leaves with the rest of
the staging area. The tree version is still committed by the run that names the tree's root.

### 45. [`modules`] [`tree`] [`status`] Read a moved position as a rename in tree status

`rola tree status` and the workspace status now read a position that moved in the staging area or in
the work as a rename instead of a loss and a gain. A lost position is paired with the added path
that holds the same record, or whose file matches the position's projection, and a position pinning
a tree is paired with the added directory whose subtree rebuilds the pinned root. The staged or
unstaged change names the old path beside the new one and carries the position's `Uuid`, version and
target kind, and a moved position pinning a tree does not leave its children reported as untracked.

### 46. [`utils`] [`cli-theme`] Add semantic roles and a table drawing to the CLI theme

A value now carries a role, `Header`, `Identity`, `Revision`, `Content`, `Location`, `Person`, `Muted` or `Path`, and the theme paints it for the chosen terminal. A `Table` sizes its columns to their contents, draws the header in the header role, and takes a role for each cell, so a program no longer writes its own alignment or color decisions.

The pretty theme marks the header bold and underlined, and the simple theme keeps the plain text for a terminal without color.

## Refactor

### 1. **\[BREAKING!\]** [`modules`] [`plinth-host`] Extract the desktop host into the Plinth framework

The desktop host is the Plinth framework, which lives in its own repository,
`github.com/rorolala-vcs/plinth-host`, and the build clones it into `THIRD_PARTY/PlinthHost` at the
commit `cargo dev plinth` pins. `Plinth.Contract` 0.20.0 is the plugin boundary, whose one plugin
type is `IPlinthPlugin`; `Plinth` is the shell, and `PlinthHost` is the program. The product is the
implementation under `app/desktop`: `RorolalaDesktop.dll` supplies the configuration root, the
window's picture and the dock a called run opens, and the plugins are unchanged in what they do. A
Plinth built without an implementation runs the same shell with no plugins.

`RorolalaDesktop.exe` and `RorolalaDesktopHost.exe` are gone. `rola desktop` and `ROLALauncher`
start `PlinthHost.exe`, which runs the shell and reports a run that ends badly in the same way. The
export keeps `plugins/`, `i18n/`, the icon sets and the configuration paths where they were, and
adds `application/RorolalaDesktop.dll` beside the host.

A plugin must implement `IPlinthPlugin` and be built against `Plinth.Contract` 0.20.0 rather than
`RorolalaDesktop.Contract`, and a caller that named either old program must name `PlinthHost.exe`.
The readiness line and the exit code a call ends with are unchanged. A plugin built against 0.19.0
is rebuilt against 0.20.0. The framework is not carried in this tree: the build clones it before a
.NET project that references it is evaluated.

### 2. **\[BREAKING!\]** [`modules`] [`tree`] Record a tree as nodes and refuse the flat structure

A tree version is now the nodes it is made of rather than one flat structure object. Each directory
is a node holding its local names, what each name leads to, and the key of the node below it when
the name is a directory, and the root node carries the description. The root key is the version's
storage key. Nodes are kept in a `tree-index` pack of their own, apart from objects and manifests,
and a reader loads only the directories on the way to a path, so a subtree costs the path to it
rather than the whole tree.

The flat `RLTR` structure is refused rather than migrated. A Workspace whose trees were recorded by
an earlier version reports those versions as unreadable and has to record its work again; the old
objects are kept by the collecting grace window and then taken away. There is no migration path,
and `rola` does not read a tree written before this version.

Staged trees and baselines are written in the new shape as well. A tree's baseline keeps one record
of the version, the root key and the encoded structure, so a reading of the recorded tree does not
open the store for it; a record that is missing, cut short or from another format is read from the
store and written again. `rola tree status` writes the digest cache only when an entry in it
changed. Status and diff compare node keys, so a directory both sides hold under one key
is skipped whole, while a merge still names its paths and the subtrees neither side touched project
back to the keys they had. A sync of a tree descends from its root a node at a time, and the FFI
entry that took a flat structure as hex is gone: `rola_tree_structure` reads a tree by the directory
it is in and the key of its root node.

### 3. **\[BREAKING!\]** [`utils`] Name the desktop tools under Plinth

`RolaI18N` is now `PlinthI18N` in `Plinth.I18n`, and the namespaces and assemblies
`RorolalaDesktop.Menus`, `RorolalaDesktop.SysIcons` and `RorolalaDesktop.Fonts` are now
`Plinth.Menus`, `Plinth.SysIcons` and `Plinth.Fonts`, in assemblies `PlinthMenu`, `PlinthSysIcons`
and `PlinthFonts`. The translation reader keeps its behaviour, and the menu renderer, the system
icon sets and the face are otherwise unchanged.

A plugin that uses any of these updates its `using` directives and project references. The four
projects are `Utilities/DesktopI18n`, `Utilities/DesktopMenu`, `Utilities/DesktopSysIcons` and
`Utilities/DesktopFonts` in the framework's clone, and only the check suites under
`utils/desktop-i18n/test` and `utils/desktop-menu/test` stay in this tree.

### 4. [`app`] [`rola`] Summarise write command results as counts

`rola track`, `rola hold`, `rola giveup` and `rola bring` now close with one summary line: `N entries recorded`, `N entries now held by you`, `N entries no longer held` or `N entries brought in, M failed`. A failure is still written one line each, so what could not be done is named. The human drawing changes; `--json` and `--format` are unchanged.

### 5. [`app`] [`rola`] [`help`] Draw rola's command help from usage language documents

Every `rola` command's help is now written as a usage language document and drawn from its parsed
form. The document states the usage shapes, flags, commands and notes once, in both languages, and a
renderer in `rorolala-utils-cli-theme` lays the result out as tables. The untitled first section is
the usage row, with the document description beside it; every other section starts with its title
and a rule, then one row per item. A row's left side is the command or flag name and its parameters,
and every section shares the description column, so descriptions line up. Command and flag rows are
set in, annotations span the line, and an empty annotation keeps the groups of a section apart. The
width is the one the theme's tables use, so the rule reaches the terminal edge. The headings `FLAGS`
and `COMMANDS` keep the program's translated names, and the other titles come from the document. The
`experimental` and `usage_lang` features of `mingling` are enabled for this.

### 6. [`app`] [`rola`] [`track`] Write the track editing sheet as a group line and path lines

`rola track` writes `./.rola/EDITING.md` with the group message on the first line and one
`path : message` line for each subject, instead of a `:: GLOBAL ::` section and a `:: KEY ::`
section per subject. A run with one subject writes no path line, so the first line is the whole
message, and its note names that file's path rather than a count. The message rules are unchanged:
an own message still joins the group after `: `, a leading `!` still keeps a file out of the
group, an empty own still carries the group alone, and the 256-byte limit and the
reopen-on-warning loop stay. `rola tree desc` keeps its own editing header.

### 7. [`app`] [`rola-daemon`] [`help`] Draw rola-daemon's command help from usage language documents

The help `rola-daemon` prints for itself and for `list`, `register`, `remove`, `check`,
`serve` and `cfg` is now written as usage language documents and drawn from their parsed
form, as `rola`'s help is. Each document states the usage shape, flags, commands and
notes once, in both languages. The renderer draws the usage row first, then one table per
section: the title and a rule, then the name and parameters of each entry in columns and
its description in the shared description column. The width is the same one the theme's
tables use, so the rule reaches the terminal edge and the descriptions take whatever the
columns leave.

### 8. [`app`] [`ROLALauncher`] [`interface`] Draw the launcher in the Desktop's dock furniture

The launcher's window is now drawn from the same furniture as the Desktop's rola-vcs docks: a 32px dark strip, square corners and 1px splitters, 36px pane heads, 35px status bars, 24px square buttons with 14px marks in the panes, menus and dialogs, uppercase 11px labels and 11px muteds. The window frame keeps the previous version's flat settings, minimize and close zones. The Vaults dock is headed by the Phosphor plug and the Workspaces by the case; a Workspace row carries no mark of its own. The rows, menus, dialogs and picker carry the same measurements.

Every picture is a Phosphor regular file from the pinned set, drawn by `cargo dev icons`. The hand-drawn marks and the vendored Git logomark are gone, and a git-rola Workspace wears the branch mark. Every action and state remains: the address menu, the handshake lamps and summary, the account, import and create controls, the error and busy states, toasts, notices and the three frame styles.

# 0.4.0 (2026-11-30)

## Bugfix

### 1. **\[BREAKING!\]** [`app`] [`rola`] [`fs-ops`] Read a directory destination as the place a path is put

`rola fs-ops mv` and `rola fs-ops cp` read a destination that names an existing directory as the
directory the path is put into, under the name it already has, so `mv a.psd ok/` lands at
`ok/a.psd` instead of failing with the filesystem's permission error. Any other destination is
still taken as the name the path is to have.

A destination that is the source itself, or that lies inside a source directory, is refused with
`ErrorFsOpsBlocked`: the first would change nothing, and the second is read while it is written,
since a rename the filesystem refuses falls back to a copy that walks the source.

A caller that relied on a directory destination being replaced or overlaid names the resulting
path instead: `cp folder folder-copy`, with `folder-copy` present, now makes `folder-copy/folder`.

### 2. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`contract`] Let the input method reach a field bubble

The fields the Overview's track message, the rename bubble and the Accounts dock open are now shown in the window's overlay layer rather than in a flyout's own window. A flyout's field is in a window of the popup's own, which has no input method context on Windows or Linux, so a Chinese composition could not start there; an overlay field belongs to the window the reader is working in. A key the input method is processing is left to it as well, so Enter commits a composition rather than closing the field. The contract carries `FieldBubble` for the three and is raised to 0.18.0, so a plugin built against 0.17.0 must be built again, though the surface only gains the type.

### 3. [`app`] [`rola`] [`retrack`] Answer a retrack with no earlier version instead of panicking

`rola retrack` on a path whose recorded version is the first of its chain used to panic while counting the chain back. It now ends with `error_retrack_out_of_chain` and exit code 250, naming the version that has no earlier one.

### 4. [`app`] [`rola`] [`tree`] Read a short hash in the tree commands that name a version

The commands that name a tree version read a whole hash and nothing else: `tree ls-tree`, `tree cat-desc` and
`tree diff-stat` took a head of one for a path and answered that no tree was there. They now read a head as the
other commands do, resolved among the versions and variants the index holds, and a head that names nothing or
several of them is reported with the same words the rest of the program uses.

A variant hash now reads the same structure wherever it is given, so the three commands agree about what one
names instead of only `cat-desc` following it.

The other places the program reads a hash were checked and already resolve a head.

### 5. [`app`] [`RorolalaDesktop`] [`docking`] Give a dock's header strip back when the dock leaves its group

A dock's header strip is one control the plugin draws, and the region that showed it kept it after the dock was taken out of its group. When the group was pruned, for example because the dock was pulled into a window of its own, the strip stayed parented to a region nothing could reach: the Overview's sync and refresh buttons were gone, and bringing the dock back and choosing its tab threw `The control already has a visual parent`. The region now gives the strip up when the dock leaves it, and a region that is pruned clears the strip before it goes.

### 6. [`app`] [`RorolalaDesktop`] [`hosting`] Ask a question once, after the keys that asked it are up

On Wayland, a confirmation such as Delete's was opened again for as long as the key that opened it was held, and closing one only started the next. The toolkit's modal window disables the window behind it, the backend stops reading that window's keyboard, and the key repeat it keeps running therefore never hears the release that would have stopped it. A question is now put once every key is up, which is where the repeat ends.

One question is on screen at a time. A second one asked while the first is still to be answered waits its turn rather than opening a second window over a window that is already answering, and a question repeating the words of one already waiting or on screen is dropped: a repeat of one keystroke is one question, and a caller waiting on the repeat is answered nothing rather than left waiting.

### 7. [`app`] [`RorolalaDesktop`] [`plugins`] Follow the chosen file across the tree, the listing and the Version Graph

The Folder Tree and a Directories listing are two views of one work, and a file chosen in either is now chosen in both: the tree opens the steps that hold it and selects its row, and the listing follows the program's choice instead of keeping a selection of its own. A directory chosen in the tree keeps its choice while the listing walks into it, so the Version Graph stays on that place rather than falling back to the whole work. The paths the choice compares are compared the way the platform names them, so a difference in case no longer breaks the match, and the empty path that names the computer on Windows is compared as the word it is.

The Version Graph reads a choice sooner than a change to the files, and a second press on the file that is already chosen is heard, so a graph that was showing the whole work comes back to the file. A pill naming a local entry now makes that file the program's choice before a browser is asked to show it: a file a hide rule leaves out, one that is no longer on disk, or a reading whose Workspace root has not landed yet all leave the graph on the file the reader pressed rather than where it was.

A retrack from a node's menu moves the file the drawing is centred on, which is what the menu has always said it does, rather than another local entry the card happens to name. Two local entries may therefore record one version, each keeping its own `Uuid`, which is the only identity a Layout keeps unique. A path retrack that ends well without moving the record now says so in a notice rather than leaving the reader to wonder whether the press was heard.

This plugin's own runs say that the files may have changed without naming a directory, because a Layout write moves a version pointer anywhere in the work. The status, tree and ownership readings are now let go of for that signal as well, so a graph drawn after a retrack reads the record that is there rather than the one from before the run.

### 8. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Ask a row again when the answers behind it were let go of

A row's badge, state and ownership are read as the row is made, so a view that keeps its rows across a read
keeps what the answers said before it. The Folder Tree lost its badges for a full refresh because a freshly made
strip was compared against the answer kept for the row before it was filled, which the comparison took as one
already saying it. The strip is now given up before the new one is filled.

A refresh, a command's touch and a reading that lands all drop the answers a listing draws from, but a listing
that kept its rows never asked them again, and nothing started the read that would have brought them back. The
rows on screen are now made again for a read of the directory, and the reader keeps the height they had
scrolled to. A change of one entry's content still makes that one row again and leaves its neighbours as they
are.

This is what the Version Graph's own operations needed: a retrack or a fetched variant says the files changed
through the host, which is the same signal the Ownership commands use, and every view of the work now answers it.

### 9. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Stand a place's tile on the plate a file's stands on

A grid of a place, `rola@` or `git-rola@`, drew its pictures bare, where a grid of a directory stands every
picture on a rounded plate: the `Mid` ground with a `Splitter` line and the picture inset so the plate reads as
its frame. A place's tile now stands on that plate too, so the two grids read as one grid. A place has no
thumbnail, and so no type icon at the plate's corner, since the picture a place draws is what the entry is.

The plate itself is stated once, in `Plate`, rather than where a tile is drawn, because the two listings make
tiles and a plate written twice is two plates that disagree the first time either is changed.

### 10. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`icons`] Give a tile the room its badges stand in

The ends of a crowded badge arc were drawn past the picture's edge, and the picture is the whole of a
tile: an icon drawn large put the first and the last badge outside the tile's own box, where the
listing cuts what is drawn and where the pointer does not reach. The room a tile leaves around its
picture is now at least what an arc reaches into, so every badge stands on the tile it is worn on. At
the size a grid opens at the room already there is enough and nothing moves; a larger picture gains the
room its badges need, and the tiles of a line therefore stand a little further apart.

### 11. [`app`] [`RorolalaDesktop`] [`theme`] Square the top-level menu's corners

The panel the menu button opens is drawn with square corners, as the submenus inside it already are. A rounded first level over square submenus read as two menus of two designs.

### 12. [`librorolala`] [`fetch`] Let a bring finish offline from content the store already holds

`rola bring --join --offline` refused a variant whose content was already stored, saying the content could not be brought here: an offline run reported every key it was asked for as missing without reading the store. `Sources::bring` now reads the store first, so a run that may not ask a Vault reports only what is genuinely absent. An entry bring, a variant merge and a tweak now finish offline from the Vault's cached Layout copy and the content the Workspace already holds.

### 13. [`librorolala`] [`write`] [`sync`] Write a tree's work when a sync pulls its version

A sync that pulled a tree version tried to write the structure as a file at the tree's path, so it
failed wherever the directory was already there: Windows answered `Access is denied`, and the other
systems answered that the target is a directory. The pulled version is now written the way a bring
writes one: the structure is read, the work is laid down under the tree, the paths the new version no
longer names are taken away, and the baseline and the local id record the version that is now here.

### 14. [`librorolala`] [`write`] [`track`] Refuse a tree another account holds, as a file is refused

`rola track` refused a changed file that the fetched copy says another account holds, but a tree was
recorded without `--force`: the check only looked at files, and a tree's commit wrote the committer in
as its owner. A tree another account holds is now refused the same way, whether it is named itself,
through a file inside it, or through a directory that contains it, and `--force` still records it. The
refusal now counts entries rather than files.

### 15. [`modules`] [`rola-sharp`] Locate accounts and members without a Vault

`RolaAccounts.Locate(null, rule)` and `RolaMembers.Locate(null, rule)` passed a zero Vault pointer to a native export that requires one, which panicked inside the library. The two now call `rola_account_locate_local` and `rola_member_locate_local`, the same search with the Vault's root left out, so a run with no Vault in scope lists the Workspace's and the user's keys instead of crashing.

## Optimized

### 1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] Stop reading and drawing every view when a window comes back

Coming back to one of the program's windows read every listing's directory again, drew every listing
with its tiles, and asked the Overview and the Version Graph to read the work again: one activation cost
a walk of the tree and a rebuild of every row and every tile. The main window was also told about it
twice, because both the window and the shell subscribed to the same activation. Nothing is read or drawn
for an activation any more, and the interface that carried it, `IPluginHost.Refocus`, is gone.

A plugin that read something outside the program when a window came back has no such moment to wait
for: it reads when it is opened, when the files change, and when the program says the files may have
changed through `IFileChanges`. What another program does to the files is picked up by the next read the
program is asked for, and the Overview's own timer goes on reading the work while it is on screen.

### 2. **\[BREAKING!\]** [`modules`] [`daemon`] [`sync_all`] Name the window storage sync-all is to carry with

`rola storage sync-all` now carries content with as many reads in flight as `--concurrency` names, held to what the Vault is set to serve, which is what every command that moves content already does. What carries the ask is the action's input, which was empty until now and read by neither end. A Workspace and a Vault of different versions therefore cannot run `rola storage sync-all` against each other: upgrade both ends together. A caller that reaches the action through the C ABI is unaffected, since an empty input still means the default window.

### 3. [`app`] [`RorolalaDesktop`] Draw a large directory, the Version Graph and the terminal with less work

The file browser's grid now realizes only the lines its viewport reaches. A tile's picture, its preview and the badges it wears are built when the tile comes near the viewport and let go when it is far from it, so opening a directory of thousands of entries no longer makes a tile, a preview request and a provider walk for every one of them before the first frame. The grid keeps the line packing, the room around a picture, the wrapped name and the scroll extent of the grid it replaces, and a small tile still measures the same. The providers that speak for a directory are asked once for that directory rather than once per row, the preview cache drops its oldest answer instead of all of them, the system icon theme is resolved once per run rather than once per kind of file, and a reordered listing is aligned by a lookup rather than by a search.

The Version Graph computes the counts and the hover's lineage when the drawing or the pointer changes rather than on every frame, reuses its brushes, pens and broken lines, culls the ghost nodes outside the viewport, and skips an edge whose hull the pointer is not in before sampling it. The terminal and the ring over a pending entry stop their clocks while the dock holding them is behind another tab.

Nothing about what is drawn changes: the same tiles, the same cards, the same words and the same colours, at the same places and the same scroll extents.

### 4. [`app`] [`RorolalaDesktop`] Make dock dragging and startup do less work

A dock's room is now written once and the region slides to it with a render transform, so the 220 ms answer no longer measures the file list, graph or terminal under it on every frame. The five drop points are cached for the group under the pointer, and the crossing grips are skipped while a drag is arranging the layout. A dock picked up on a large display is pictured at no more than eight million pixels.

The File System plugin enumerates a directory on a worker and draws it on the window's thread, for a listing, a navigation or a tree step alike. The scan reads names and kinds in one pass, and it no longer asks the platform whether each entry is a directory or parses a path for every comparison. Moving to another directory, or choosing another row in the directory already shown, leaves the tree as it is; it is read again only when the files change.

Plugin discovery reads each assembly's reference table before loading it, so a plugin's private dependencies are no longer mapped and reflected. The Desktop program is published ready to run for its runtime identifier, so the startup path is not compiled on every launch.

### 5. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Redraw a dock once for a change instead of once per event

The File System plugin's directory dock and folder tree hand what a change asks for to one queue,
`Frame`, which runs it once at the end of the turn. Several events raised by one step, one read or
one touch now cost one layout and one draw rather than one each, and the same action asked for twice
in a turn runs once. The flicker a dock showed when it opened, stepped into another directory or read
itself again is gone: a dock that enters the window draws only what its constructor has not drawn, a
step points the list or the grid it already has at the new listing instead of putting another control
in its place, and a listing or a tree read again puts the reader back at the height they had scrolled
to. What an eye, a hide rule or a badge strip says is redrawn only when the answer changed.

The navigation bar asks for one toolbar update per turn as well.

### 6. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Leave the views alone when a background fetch changes nothing

A background fetch that brings the Vault's Layout already here no longer tells the listing and the readings that the files changed. The run fingerprints the copy's generation pointer and the fetched ignore rules before and after the exchange; when both are the same, the view is left as it is. A foreground change still reads once its next fetch ends, and a refresh the user asked for still reads when it finishes.

### 7. [`modules`] [`daemon`] [`sync_storage`] Read a content's chunks with the window in flight again

A sync's sending side read a chunked content one chunk at a time, opening every pack afresh for each of them, after the window it was granted stopped being passed down. The chunks are once again read through one batch per store with that many reads in flight, in the manifest's order, and the sending side no longer hashes what the receiving side checks on arrival. This is the carrying every command that moves content goes through, `rola bring`, `rola sync`, `rola align`, `rola retrack` and `rola fetch` included.

### 8. [`modules`] [`storage`] [`content`] Publish a content into packs instead of a file apiece

A store publishing another store's content wrote one file for each chunk, and read each chunk through a batch of its own. The content is now read through one batch of the source and written through one batch of the target, so a content of ten thousand chunks is two packs rather than ten thousand files.

### 9. [`modules`] [`storage`] [`read`] Read content through memory mappings instead of copying it

A content is read as the ranges of the packs it sits in rather than as a copy of them: a chunk stored as it is is handed on as the range it occupies, and only a chunk a codec has to undo becomes a buffer of its own. `fsck --full` checks each content against its key without putting it in one buffer first, a transfer writes those ranges straight into its frames, and a file being written is mapped instead of read whole, so a large material costs the pages that are hashed and not a second copy of itself.

Naming content also runs on more than one thread above 128 KiB, and the three streaming hash loops the tree carried are one. The workspace analysis and the git bridge read a file the same way, and the mapping and the run of pieces both are built on are `utils/mapped`.

## Feature

### 1. **\[BREAKING!\]** [`app`] [`rola`] Write list answers as JSON Lines under --json

A list command whose answer grows with the repository, a tree or its history now writes one JSON record a line under `--json`, rather than one document. The commands are `entries`, `layout entries`, `storage ls-storaged`, `storage ls-manifests`, `inv-idx list`, `vcs-index ls-versions`, `vcs-index ls-variants`, `vcs-index ls-str`, `layout ls-ownership`, `layout tree-diff`, `status` and `fsck`.

A record is the element the document would have held. `status` and `layout tree-diff` add a `kind` field naming the list, and `status` streams its workspace-wide reading while naming a tree or asking for unjoined variants still answers with one document. An empty listing writes no line. `--json-pretty` writes each record indented.

A caller that read one document reads the lines instead: `{"entries": [...]}` becomes one `{"path": ...}` a line, and a template still names the list while a record carries the element's fields. An error is still one `{"name": ..., "reason": ...}` document, written before any record.

### 2. **\[BREAKING!\]** [`app`] [`rola`] [`fs-ops`] Copying a path records the copy in the Layout

`rola fs-ops cp` now keeps the Workspace's Layout in step with a copy made inside the same
Workspace. Every tracked entry under the source gets a new `Uuid` at the destination path and
keeps the source's version, owner, description and chunking preference, so the copy shares the
version and history and is a separate entry rather than a second name for the same one. A copied
tree directory gets a new `.rola-tree/id`, the fork's `Uuid` when the tree is tracked and a fresh
one when the directory is marked but untracked. Untracked files, and files inside a tree, are
plain copies; a copy that crosses Workspaces, or enters or leaves one, changes no Layout. The
edit state follows the copy, so a copy of a modified file is reported modified. A destination
path that already names an entry is replaced: the old entry is dropped and, when the source is
tracked, the fork takes its place.

This is a breaking change for callers that copied a tracked path and expected the Layout to be
left alone.

### 3. **\[BREAKING!\]** [`modules`] [`daemon`] [`actions`] Carry one direction in a full store or index sync

`sync-all` and `sync-index-all` take a direction, so a caller can carry only what the Workspace holds or only what the Vault holds. The direction crosses to the Vault before either side says what it holds, so both ends carry the same halves. `RolaDaemonSyncAllRequest` gains a `direction` field, and `rola_daemon_action_sync_index_all` takes a `RolaDaemonSyncIndexAllRequest`. A caller is rebuilt against the new header, and a Workspace and a Vault of different builds cannot run either sync against each other.

### 4. [`app`] [`rola`] Draw the unjoined variants in the chain behind --show-unjoined-variants

`--show-unjoined-variants` draws the variants no link reaches into the chain now, each at the level
of the version it is based on, rather than listing them instead of the chain. `rola vcs-index
lookback` takes the same flag, since the two commands draw the same chain.

`rola status --show-unjoined-variants --json` still answers with the listing, and the JSON of a
lookback is unchanged.

### 5. [`app`] [`rola`] Draw the version chain as one row per variant

`rola vcs-index lookback` and `rola status <TARGET>` now draw the version chain as one row per
variant: the variant's hash, who made it, and what it said between quotes. No version row is drawn,
and no version number or version hash appears, since a version is only what its variants hang from;
the variant that made the oldest version is the last row.

The variants based on one version are bracketed on the left, the merged ones above and the spine
last, and a merge is a line from the variant that joins down to the variant it merges in. A variant
merged in that is not drawn below the one that merges it has no row of its own: the line names its
short hash instead, in bright magenta, which is the colour that says a variant is not part of the
drawing. Colours say which kind a row is: bright yellow for the chain, bright green for a variant
merged into it, bright magenta for one merged in from outside, and bright cyan for work that is not
recorded. The version the Vault records is marked by a line over the row that produced it, and
`--compact` draws one line per variant with the merge named after it.

Every column is measured in display width, so a Chinese creator or message keeps the columns and the
lines in place.

### 6. [`app`] [`rola`] Stop a running write with Ctrl+C

`rola bring`, `rola track`, `rola align`, `rola retrack`, `rola hold` and `rola giveup` stop when Ctrl+C is pressed. The signal only sets a flag, so the step in hand finishes, the write returns after it, and what was already written stays: the caller reads where the run stopped instead of assuming nothing happened. A handler that cannot be installed leaves the run uncancellable rather than failing the command.

### 7. [`app`] [`rola`] [`collapse`] Add collapse, folding the local versions above the origin into one

`rola collapse` folds the local versions above the one the tracked Vault records into a single version, keeping the content of the top. The fold starts where the Vault's fetched Layout says the entry stands, and at the first version when the Workspace tracks no Vault or has no copy of its Layout, so what is folded is the work this side has that the Vault does not. `--keep` holds a version apart from the fold and `--keep-join` holds every merge version, so a folded chain keeps the checkpoints the caller asks for.

The entry keeps its Uuid and the folded version is written with the top's content, so a checkout of the entry is what it was. The work on disk is left alone, and only the version the entry records moves, so a fold never overwrites a file holding a change nobody recorded. A chain with nothing above the origin is refused with `error_collapse_*` and exit code 249.

### 8. [`app`] [`rola`] [`cut`] Add cut, starting a file's history anew at a kept version

`rola cut` cuts a file's old history away and starts it again at a version the caller keeps: everything below that version is left out, and the versions kept are replayed onto the root, so each of them changes only its base. The entry is given a fresh Uuid, which forks it from the Vault, and `--keep-uuid` keeps the one it had. `--strip-join` drops every merge in the kept range.

A path with no origin is cut at its first version, and a file holding an unrecorded change keeps that change: what moves is the base of each version, never the work on disk. The content of the top version is what the file holds after the cut, and the versions left behind stay in the index. A merge still waiting to be joined, a path the Layout does not record and a target that names no version are refused with `error_cut_*` and exit code 249.

### 9. [`app`] [`rola`] [`fetch`] Bring the Vault's index with a fetch

`rola fetch` now brings the Vault's whole version control index down after the Layout and its ignore rules, so the Workspace's index holds every version, variant, creator and message object the Vault has. The index moves one way only, because a fetch reads. `--no-index` leaves the index as it is: a `--with` target whose version the index lacks is then refused rather than syncing it, and the refusal names `--no-index`.

### 10. [`app`] [`rola`] [`fetch`] Fetch the content of entries, variants and versions with rola fetch --with

`rola fetch --with <ANY>...` brings the content its words name, so each can be produced here. A word is a path or a directory of the Layout, or of a tree the Layout holds, a `Uuid`, a variant's hash, or a version's hash, the last two whole or as the head of one; a hash is resolved among the objects the index holds, and one that names no variant or version ends the run rather than being passed over. `--shallow`, the default, brings the one version an entry is at or the content a variant points at; `--recursive` brings the whole chain behind either, so a variant's chain starts at the version it is based on. A path that names no entry, no directory holding one and no position inside a tree is skipped, which leaves new files that were never recorded out of the fetch.

Path and `Uuid` words are read in the copy of the Vault's Layout the fetch has just written, or in the Layout being worked in when no copy of that Vault is here; a word inside a tree the copy names is read from the structures the tree pins, so a path or a `Uuid` below a tree root resolves even though the Layout names only the tree. A tree target brings the nodes and content of every position it reaches, so a tree holding a tree position arrives whole; `--recursive` also walks the version chain of every position it reaches. A fetch of content needs the index for the versions it names, and a run with `--no-index` that lacks one refuses the target instead of syncing the index. `rola layout fetch` is the same command.

### 11. [`app`] [`rola`] [`fsck`] Add fsck to check that the store holds together

`rola fsck` checks the content store a run stands in and changes nothing. By
default it names the packs whose index does not read, the packs whose index
reads but whose file is gone, the manifests that do not read, and the contents
whose manifests name chunks that are gone. With `--full` it reads every key and
checks the content against its key. Findings go to standard output, one line
each, and the run exits 246 when there are any, 247 outside any store and 248
when a store could not be checked.

### 12. [`app`] [`rola`] [`layout`] Archive a path under @/removed/ with layout path remove --soft

`rola layout path remove <PATH> --soft` moves the entry's path to `@/removed/<YYYY-MM-DD>/<PATH>` instead of unbinding it or taking the entry out, dated in UTC on the machine that runs. The entry stays, and a reader of the Layout finds it as a deprecated entry rather than gone.

The move is the one the Vault already serves, so `--layout truth@VAULT` asks the Vault to make it and writes the fetched copy to what it answered. An account that holds nothing may still archive, because a move changes where an entry is rather than who has it. A path already under `@/removed/` is refused, and so is one whose day's archive already names its target: nothing there is written over. `--offline` refuses as it does for a move.

### 13. [`app`] [`rola`] [`opslog`] Add opslog, listing the operations a Workspace recorded

`rola opslog` lists the operations this Workspace recorded, newest first: one line per run with the command that made it, when it ended and how many changes it holds. A run that changes the Layout or the work writes one group under `.rola/cache/log/`, and every command that does so writes one: `track`, `retrack`, `bring`, `align`, `sync`, `tweak`, `collapse`, `cut` and `fs-ops`. The list is the stack `rola undo` reads.

A group that does not read is skipped with a warning naming the file rather than failing the list, so one damaged record does not hide the others. A Workspace with nothing recorded says so and ends successfully, and a run outside a Workspace is refused the way every other command that needs one is. A git-rola project, whose record is `rola.toml` and `rola.lock`, records nothing.

### 14. [`app`] [`rola`] [`status`] Show how many entries are ahead, behind or apart in status

`rola status` now closes with how this side stands beside upstream: a sentence saying how many
entries differ and how many of those have diverged, a blank line, then one line per entry, the
diverged ones first as `Y` in bright red across the whole line, behind as `↓` in bright yellow and
ahead as `↑` in bright green. A path upstream does not name counts as ahead, an entry in step is left
out, and a run whose fetched copy is not here says nothing about the two sides. The `Help:` lines
stay at the end, and a divergence adds the `rola retrack` hint. The JSON output carries the three
lists under `vault`.

### 15. [`app`] [`rola`] [`status`] Tell a change nobody holds from one another account holds

`rola status` used to count every content change it could not record in one number, whether another account
held the entry or nobody did, and told the reader to ask whoever held it. The two are now said apart: a path
another account holds is listed as before, and one nobody holds is listed under its own note with
`rola hold <PATH>` as the thing to do about it. The reading behind the command gains an `unclaimed` list beside
`unowned`, so a `--json` run reads the two apart too, and both are still kept out of `modified`.

The `Everyday` list in `rola -h` now names `hold` and `giveup`, which the program has had but the help did not
mention.

### 16. [`app`] [`rola`] [`storage`] Let storage sync-all carry one direction

`rola storage sync-all` takes `--up-only`, which sends only what the Workspace's store holds and leaves the Vault's alone, and `--down-only`, which brings only what the Vault's store holds and leaves the Workspace's alone. Naming neither syncs both ways, and naming both is refused.

### 17. [`app`] [`rola`] [`tweak`] Add tweak, adjusting a chain's history and rebuilding what follows

`rola tweak` adjusts what an entry's chain records: the description and the creator of a version, the content it points at, and the variant it merges with, and it inserts a version above one or removes one. An entry is a file, or a tree whose files the Layout holds as one entry, and a path inside a tree names the tree. A version is content addressed, so an adjustment is written as a new variant and a new version, and every version above it is replayed against the new base with the content, creator, message and merge it carried. The Layout then records the replayed tail, and the old chain stays in the index. Changing an entry's version keeps it the kind it was made, so a tree whose version moved stays a tree.

An adjustment waits in `.rola/info/tweaking/<uuid>/<version>/plan.md`, and the listing names each one. `--now` applies the whole plan, `--cancel` drops one by the number the listing gives it, and `--interact` writes the range into `./.rola/TWEAKING.md`, opens the editor and applies what comes back. The range starts at the version the tracked Vault records when a fetched copy of its Layout says which one that is, and at the first version otherwise, so the sheet holds the work this side has that the Vault does not. The work on disk is brought up to the version the entry records when it stood as recorded, and left alone when it held changes, so a run never overwrites work nobody recorded. A tree is brought up the same way: one whose work matches what it records has that work rewritten, and one holding a change keeps its work and has only its baseline moved. Content that cannot be fetched leaves the work standing as a change to make rather than writing something wrong.

A refused adjustment ends with an `error_tweak_*` failure and exit code 249, and an argument the command cannot use ends with `error_unmatched`. `rola retrack` and `rola tweak` now read the file they take through the same rules, in `librorolala::write::path`, so the two cannot disagree about what a path of the work is.

### 18. [`app`] [`rola`] [`undo`] Add undo, putting back what the last operations changed

`rola undo` puts back what the last recorded operations changed, newest first, and takes a count so several come off the stack at once. Each change is compared with the tree as it is now: a run whose every change still stands is reversed at once, one that stands only in part says so and asks before it goes on, and one that stands nowhere stops the run and leaves the stack below it alone.

The Layout and the work move together. An entry goes back to the version before it and the file to that version's content, a file the run made is taken away, and a path a run moved goes back where it was. A file that changed after the operation is refused rather than written over, with a failure naming it and exit code 249, until `--force` says to write it. `--soft` moves only the Layout and leaves the work on disk as it is, which is how an undo puts a recording back without touching the files. A group that was undone is taken off the stack, and no undo is recorded itself, so `rola opslog` lists what is left.

### 19. [`app`] [`rola`] [`vcs-index`] Let vcs-index sync-all carry one direction

`rola vcs-index sync-all` takes `--up-only`, which sends only what the Workspace's index holds and leaves the Vault's alone, and `--down-only`, which brings only what the Vault's index holds and leaves the Workspace's alone. Naming neither syncs both ways, and naming both is refused.

### 20. [`app`] [`rola-daemon-gui`] Start the daemon when the window is asked to run

`rola-daemon-gui` accepts `--run`, and a run with it presses Start once the window is up instead of waiting for the button. Both windows, the Win32 one and the GTK 4 one, read the flag from their own command line. On Linux a run that finds the window already open hands the request to that window, so the start reaches it rather than a second process that exits at once. A window whose daemon is already up leaves it running, which is what the insensitive button already says.

### 21. [`app`] [`ROLALauncher`] [`vaults`] Open the daemon's window from an address's menu

The menu an address in the launcher's Vaults dock opens now begins with Open daemon, which starts `rola-daemon-gui --run` from beside the launcher and leaves it running. The window is the address book's own program, so it is reached from the place that reads its registry. A window that could not be started is reported in a notice that names the program. The address whose menu was used is checked again a moment later, once the daemon has had time to bind, so the lamp reports the daemon that was just started rather than the one that was not running before.

### 22. [`app`] [`RorolalaDesktop`] [`docking`] Dock a panel against the window's own edge

Dragging a dock near the outer edge of the pane now offers that side of the whole arrangement rather
than the side of the group under the pointer. A drop there wraps the entire layout tree in a new group
on that side, so a dock reaches the edge of the window however the tree happens to be arranged. The
offer appears only as the pointer comes near the edge, and the points a group shows inside the pane
are as they were.

### 23. [`app`] [`RorolalaDesktop`] [`docking`] Fill the room a closed dock's group leaves with the groups beside it

Closing the last dock of a group takes the group with it, and the groups beside it used to take the room it held in one step: the tree was pruned and the new layout was drawn already in place. The groups now move into the room over the panel duration with the standard easing, so the nearest region is seen growing into the space that was left rather than being found there. A group that is still in the tree but has nothing open in it, a toggle whose last open dock was closed, fades out where it stood while the ones left close in.

The regions are placed as rectangles on the arrangement layer a drag already uses, because the tree places a region by a share and a share cannot be eased. The tree is drawn again when they arrive, at the rectangles they arrived at, so nothing jumps at the end. A look that draws no travel keeps the change instant, and the movement is not played while a drag, a dock flying back to its region, or another fill-in owns the regions.

### 24. [`app`] [`RorolalaDesktop`] [`docking`] Keep five layouts and dock switches in the title row

The title row no longer carries the preset layouts laid beside the program. It carries five layout slots and a button for every registered dock, each the size of a slot and standing in one row: a tool is filled with the elevated ground while its answer is on and the sunken one while it is off, and a dock's button names the dock as soon as the pointer reaches it. A row that cannot hold every dock ends in dots, and the Window menu lists the docks it left out. A layout is kept in `ui_layouts/<slot>.json` under the user data directory, and the slot in force in `ui_layouts/current.json`, which starts at one. A slot with no file opens the starting arrangement and is written when the arrangement next changes or the program closes. The arrangement in force is saved before another slot is opened, and each slot keeps its own docks and its own windows of docks, so a switch restores both. A dock whose open mode is `New` makes another instance on every press, as the Window menu does. The old `layout.json` and the `layout-presets` directory are left where they are and are no longer read.

### 25. [`app`] [`RorolalaDesktop`] [`font`] Draw the desktop programs in Noto Sans

The Desktop program, the launcher and the crash window are set in Noto Sans, which travels with them rather than being taken from the machine. `cargo dev fonts` fetches the pinned set into `THIRD_PARTY/Fonts/NotoSans`, and an export lays the same directory under `build/bin/desktop/THIRD_PARTY/Fonts/NotoSans` with the SIL Open Font License, so a package carries the face and its terms. The Version Graph's own drawing reads the same family.

### 26. [`app`] [`RorolalaDesktop`] [`menu`] Show the layout presets as tabs in the title row

The title row carries one tab per layout preset, and a press switches the arrangement and marks that tab as current. The presets ship as `File`, `VCS`, `Git`, `Settings` and `Terminal` in that order: `VCS` keeps the second version control arrangement, and the first is removed. The `Layout` menu and the `Rorolala` name with the starting directory are no longer drawn. The menu button now stands at the right under macOS and a tiling window manager, and the `Window` menu and the plugins' menus stay in its flyout.

### 27. [`app`] [`RorolalaDesktop`] [`plugins`] Show entries that are not on disk as pending, in progress or lost

The File System plugin keeps a catalogue of virtual entries: a path that is not on disk but is shown
in its directory, in the list, the grid and the folder tree. A pending entry is drawn faded under an
unclosed ring that turns while nothing is known about it; a proportional one fills that ring as it
goes; a lost one is written in the look's red with its picture under a red stamp. None of them can be
chosen, opened, renamed, removed or dragged, and a real file that appears at the path takes the place
of the entry that was waiting for it.

The Rorolala plugin puts a pending entry on every path a bring is about to write, filling the rings
with the proportion the run's progress capsule shows while it carries content, and a lost entry on
every path `layout tree-diff` reports as lost and on every unstaged deletion inside a rola-tree. A
reading keeps them in step: a file that comes back, or a bring that finishes, puts its row away.

What a ring is filled with is said on the window's thread rather than the one the run's progress is
read on, because a ring is bound to the entry behind it: a proportion written from the reading's own
worker made that binding throw, which ended a bring that had already carried everything and told the
user the run had not finished while the work was there.

### 28. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Draw file icons on a plate with a row of badges on the corner

A file's icon now stands on a rounded plate: the `Mid` ground with a `Splitter` line, the icon inset so the plate reads as its frame, and a preview embedded inside it when there is one. The entry's type icon takes the plate's bottom right at four tenths of the tile once a preview is there.

A tagged contribution now stands on the look's face tinted with its own colour: the ground is `Bright` with 35% of the mark's colour laid over it, the picture is drawn in that colour lifted on the dark look and deepened on the light one, and a 1px ring of the ground taken towards white or black with the look replaces the shadow. A mark that names the ink of its picture, the tree's park, keeps a bead of its own colour and that ink instead. The badges of a tile stand in one row along the top right corner rather than on an arc about it, the first at the left and the last past the corner; four fit across the icon a grid opens at and five at the largest zoom, and what does not fit is dropped. A tree row keeps the row it already had, and the listing's larger selected frame is unchanged.

### 29. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Draw the file listing with the Adwaita icon set by default

A configuration that has never chosen an icon set now draws entries with GNOME's Adwaita theme. The set travels beside the program with `pure-style`, and `cargo dev adwaita` fetches its pictures at release 51.0 before an export. The repository carries the set's own `icon-theme.toml` and not the pictures: the SVGs, the GNU LGPL v3 text and the release stamp are fetched with it. A configuration that already names a set keeps it, the system's own icons remain an option, and `pure-style` is unchanged.

### 30. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Round a thumbnail's corners and keep its type at the corner

A grid tile that shows a file's own preview now cuts the thumbnail's corners round and draws the entry's type icon at its bottom right, at four tenths of the tile. A tile with no preview keeps the type icon at the whole tile, and the contribution badges keep their arc at the top right.

### 31. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Type a name in a bubble under its row

Renaming a row in a directory listing or in the folder tree opens a field in a bubble under the name
rather than a box standing in the name's place. The row is not rebuilt for the edit, so the name
keeps the place the layout gave it, and the listing is not read again just to put the name back.
Enter takes the name, while Escape or a press anywhere outside the bubble leaves it as it was; before,
a field that lost the keyboard took what it held.

At most one bubble is on screen, and it holds the keyboard, so the dock's shortcuts wait while a name
is being typed.

### 32. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Wash the rows a colour reaches and tint the icon it is given to

A colour a plugin gives a directory is now a ground rather than a line. The Folder Tree washes each row the
colour reaches: the folder it was given to at one strength, and the rows under it more lightly, so a marked
folder reads as the place the colour belongs to. The coloured vertical line beside marked steps is gone, and the
tree's own guide lines are drawn through a marked subtree in that colour rather than in the look's grey, level by
level, so where the colour reaches is where its lines reach.

A listing no longer draws a line under a name, which read as an underline on every level of a marked tree. An
entry the colour was given to wears it on its own icon instead, as the hue of the picture, the same blend a lost
virtual entry takes its red from; an entry that only inherits the colour is left alone. The address bar gives
the one crumb a colour is given to a faint fill and a thin edge in that colour, the size of the box the pointer
draws, and the words keep their own ink.

The park a rola-tree wears stands on the look's Mid and draws its picture in the look's Front rather than in the
tree's own colour: the colour belongs to the rows the tree marks, and the park says what the folder is.

### 33. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Watch the directories on screen and refresh only what a change reached

A change another program makes to the files is now noticed by the directories on screen, and only what it
reached is read and drawn again. The File System plugin watches each directory a location or an open tree step
shows, one non-recursive watcher per directory, and drops the watch when the last of them stops showing it. A
burst of events is gathered for 250 ms, then said as one of two things: a directory whose set of entries may
differ, or an entry whose content or time may differ.

A set change is read again by the location showing that directory and by the tree step over it. A content change
is not read at all: that one row or tile is made again, and its neighbours keep the containers they had. The
Overview and the Version Graph keep the change across the board, since they read the whole work and re-read on
their own timer.

`IFileChanges` gains `ChangedIn(directory)` and `TouchIn(directory)`, and the Rorolala VCS plugin's three
readings gain `Forget(directory)`, which drops the reading for that directory and the directories holding it and
keeps its neighbours. A watcher buffer that overflows is answered with a change across the board.

### 34. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Wrap a tile's name under it and let its line grow

A grid tile's name is now wrapped under the picture rather than cut off with an ellipsis: what does not fit
in the width of the icon is carried onto the next line, and a name with no break in it is broken where the
line ends, so the whole name is read without opening the entry. The tile is as tall as its name needs and
the line it stands on is as tall as its tallest tile, so one long name makes its row taller and leaves the
pictures of the line on one row. A table row is one line high and keeps its names cut off at the end, since
a row of two lines is not a row.

### 35. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Archive an upstream entry with Delete in the rola@ view, and remove it for good with Shift+Delete

The upstream view's `Delete` now archives what is chosen: the row's path, and every entry path under it when the row is a folder, are moved under `@/removed/` in the Vault's own Layout, so the entries stay and read as deprecated. An account that holds nothing may archive, which is the difference from the removal that cannot be taken back.

`Shift+Delete` is that removal, and it stays the holder's: the command line refuses it for an entry this account does not hold, and the place offers nothing it knows will be refused. Both gestures ask first, as every delete does. The delete menu states both, as `Soft delete` and `Delete permanently`, so the permanent one is named rather than hidden behind a modifier. A place that states its own removals no longer shows the browser's single delete item beside them.

### 36. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Go on offline when the Vault cannot be reached

The Overview already fetches the Vault's Layout once a minute. Its transport failure, the command line's status 152, is now read as the Vault being unreachable, and the window uses that instead of an offline control: a bring, a variant join and a retrack go on from the fetched copy and the Workspace's store, while a sync, an ownership move and a content fetch are refused at once with a notice rather than waiting on a leg known to fail. The next fetch that reaches the Vault turns the online path back on. A fetch that failed for any other reason, an account that is not here or a Workspace that names no Vault, leaves the state as it was.

### 37. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Read the ignore rules and the operations in the Workspace dock

The Workspace dock now holds the project as two panes: the ignore rules on the left, as the list of a file and as the file's own text, and the operations the Workspace recorded on the right, with what each run changed and an Undo for the newest one. The rules are the Workspace's own file, edited in place: a pattern is a row, a run of `#` lines is one note that is dragged, edited and deleted whole, and the order of the rows is the order the loader applies them in. The rules a Vault handed down are shown above, read only, and a base no Workspace holds still says so in the line it always said.

The log is the stack `rola undo` pops, read through the C ABI: a row is one run, opening it shows the effects the journal recorded, and Undo puts back the newest run and drops it from the stack. The dock's header reads both again, the log reads itself again when a run writes to it, and a change to a rule is told to every view of the work, since turning a rule off is an entry that appears and turning it on is one that goes.

### 38. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Fetch a version's content from the Version Graph's node menu

A right-click on a node of the Version Graph now offers the content the node is made of, under the Fetch category: `This version's blobs` brings the content the node's variant points at, and `All versions' blobs` also the chain of the version it is based on. Both items wear the download picture, and an item whose content is already here is not pressable, since a fetch of it would carry nothing.

The run is `rola fetch --with` with the node's variant as its word, so a node below the top is fetched exactly as it is rather than as the version its entry is at now, and a tree comes with the files its structure names. Nothing is written into the work: what follows a run is the graph read again with those versions' content marked as held here, including when the graph stands on the whole work.

### 39. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Read one file's versions as a list in the Version Graph

The Version Graph's corner holds a third switch, Compat view, that reads the graph of the one chosen file as a list rather than as a field of cards: one row per version, newest first, with its entry pills, the lane it stands on, its message, creator, whether its content is held here, its version and variant hashes, and its number. A draft the file holds stands above the version it would be recorded on, a variant the chain merges in stands on a lane of its own, and a variant nothing merges in stands on a broken lane above the version it is based on.

The switch is always pressable, and the list keeps the file it was last about when the choice is taken away or becomes several files: the entry pills lose their ink rather than the screen emptying itself. What a row says about itself stands under that row and follows the pointer, fading and sliding into place as the pointer moves. A right-click on a row or a pill opens the same menu the drawing's cards do, a press on a pill naming a local entry goes to that file and makes it the choice, the keyboard walks the rows, and the wheel scrolls the list.

When upstream records another version of the same file, the two chains are read as one list: upstream's first and on the leftmost line, the file's own chain as the branch beside it, and the history the two share under the version they parted at drawn straight and faded. Every version the file's chain gives rise to is listed, including a future version no entry names: a chain of them keeps the line straight, a fork gives the line to its first chain and puts the rest on a lane that comes back into the version they left, and a branch's own forks do the same from the branch.

A version that records a merge draws the variant it merged in as a lane of its own beside the chain that variant is based on: the merge is a line from the version's node down that lane, and it enters the variant's node from above. A merge in progress draws the line broken, in the ink a record still waiting is drawn in.

The rail tells the branches apart by colour: the line is the primary, and each branch beside it takes the accent and the three status colours in turn, coming back to the primary after the fifth.

### 40. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Show the whole Version Graph again from its corner

The Version Graph's corner holds a second button under the hover switch: the show-all button clears
the chosen file and draws the whole work again. It gives the same answer as a press on empty drawing,
for a reader who wants every lane back without finding a patch of ground to click, and a tooltip
names it.

### 41. [`app`] [`RorolalaDesktop`] [`plugins`] [`sight`] Add the Sight preview plugin to the Desktop

The Desktop ships a new plugin, Sight, whose dock previews the file the File System plugin has
chosen. The dock holds only four things: the preview, a previewer button and an info button in the
preview's top-right corner, and the info table those tools show in its bottom-right corner. It draws
no file name, path or size, which the listing already states.

The two tools are drawn as the Version Graph's corner tools are, one under the other. The previewer
button wears the picture of the previewer in force, with its name as the tooltip, and opens the list
of every previewer in the File System's hidden-rules menu style; Auto wears the picture of the one
that answered last. The info button wears the info picture and switches the metadata table, which
stands in the preview's bottom-right corner and is drawn as the graph's own hover table.

Five previewers are built in: text, image, a line-by-line diff of two chosen files, an OBJ model
rendered as flat-shaded triangles, and a PSD header with its flattened composite when it is plain
8-bit RGB or RGBA. An image, and a PSD's composite, is moved by dragging, enlarged around the pointer
by the wheel without an upper bound, and put back by F; the whole pane takes the gesture rather than
only the picture, and every change of place, size or turn is eased into view as the graph's own view
is. Holding R and moving sideways turns it, Shift keeps the turn on ten-degree steps, and the angle
is said at the pointer. A tool dock under the picture turns it in quarter steps and puts it upright
or resets the view. Another plugin adds a previewer with `SightPreviewers.Register` and another kind
of metadata with `SightMetadataProviders.Register`; the dock lists whatever is registered and asks
every metadata provider in registration order.

The preview is not given up when the choice moves: a file with no preview, a cleared choice or a
read that failed shows its answer in place of the last preview, which is kept in memory, so choosing
the same file again, unchanged, brings it back at the scale and place it was left at without reading
it again. A read that is under way leaves the last preview on screen until the new one is ready, and
a file whose content changed is read again.

The plugin depends on the File System plugin alone, so it reaches neither the Vault nor the C ABI,
and a diff is between two chosen files rather than through Rorolala's history.

### 42. [`app`] [`RorolalaDesktop`] [`ROLALauncher`] [`theme`] Follow the look's file while the other program is open

The Desktop program and the launcher are drawn from one `theme.json`, and each read it when it started: a
colour or a day/night choice made beside a window that was already open was seen only by the next run of it.
Both programs now watch the file and read it once a write has settled, so a choice made in one is drawn in the
other while both are open. What is read is put into the choice already held rather than in place of it, because
that object is what the preference panel edits and what the palette answers from.

A read that fails because the file was caught mid-write is left for the next write rather than reported, and a
watch whose directory is not there yet follows nothing.

The launcher's colours were already the Desktop's: it compiles the same configuration and theme sources, and its
settings write the same file. What was missing was the live half.

### 43. [`app`] [`RorolalaDesktop`] [`theme`] Draw the program's motion at the level the look states

`theme.json` now states a `motion` level, and the Appearance section of the Preference dock offers it beside the variant: `full` draws every movement, `reduced` keeps the short fades and removes travel, and `off` makes every change arrive at once. The choice applies as it is made, including the transitions the look put in its styles.

The durations, the distances and the easing every transition is built from now stand in one place, so the surfaces that animate, from the look's hover washes to notifications, progress capsules, the plugin manager's cards, a dock's tab contents, the points a dragged dock is aimed with, the card a drag carries, the Version Graph's hover mark and a panel that lands from a drag, answer the one setting rather than a constant apiece.

An arrangement drawing a listing brings its rows in with a fade after a step, and the band a frame is drawn over the empty space arrives with the pointer.

A dock taken by its header is now drawn as itself under the pointer, at seven tenths of its size, and the place it came from is left empty until it lands. The content slides into the region it landed in with an exponential settle.

A drag aimed at a group is answered by the arrangement where the look draws travel: the groups make room for the dock while the pointer is on an answer, the room opening from the seam the dock would take; the groups go back to where they stood, and the room shuts, when the drag leaves or is let go of somewhere with no answer; and the release lands the dock in the room that was made. Nothing is drawn over the groups then, because the movement is the answer, and a drop is aimed at a cluster a band inside the group's own edge rather than at all of it, so the edge of a group is not where the group beside it is offered. That band is a distance rather than a share, because the edge of a large group is as near the group beside it as the edge of a small one. A level that draws no travel keeps the five points, over the whole of the group, since a layout that changes at once is a layout nothing was read from. A `Debug` group under the kernel's own settings offers a switch that draws the answers over the room a drag makes, in the shape a drop is hit in, so that where a drop would land can be watched against the room the layout opens there.

What the pointer is aimed at is taken once for the drag and kept, since a room opening under it moves the groups on screen and must not move what it is aiming at, and a layout drawn again while the pointer still holds the dock puts the room back where it was rather than playing it again. A drop that would put a dock back among the docks it is already beside is no answer at all: it is the same place, and the split written again would only reset the share the two already have.

A plugin draws its own surfaces from the same statement through `IPluginHost.Motion`, so a plugin's animation follows the one setting rather than keeping a duration of its own.

### 44. [`app`] [`RorolalaDesktop`] [`theme`] State the light look's semantic colours in the bright set

The light look now states its twelve semantic colours in the bright set the dark look states, rather
than in darker shades chosen to be read as words on a light ground. A state is no longer coloured by
the ground it is drawn on: a badge is a filled bead whose picture is always the light ink, and the
bright colours are the ones that picture reads on, so a state is the same bead whichever look the
window is in. The two variants' fields remain in `theme.json` for anyone who wants the two looks
stated apart; a file that names none draws both in the one set, and the light set is stated as the
dark one so the two cannot drift.

### 45. [`app`] [`RorolalaVCSPlugin`] [`overview`] Narrow the Overview's track to ticked rows

The To track group draws a box in the left room of every row a track can record. A box is invisible until the pointer reaches that room, stays visible while it is ticked, and fades with the program's motion: reduced motion keeps the fade and motion off removes it. Ticking any box turns the group's button from TRACK ALL into TRACK SELECTED, widens it to hold the word, and records only the ticked paths. A tick that no longer names a recordable row is dropped with the reading, and the button returns to every file the group holds.

### 46. [`librorolala`] [`history`] Export the history operations over the C ABI

`rola_write_collapse`, `rola_write_cut`, `rola_write_undo_plan`, `rola_write_undo`, `rola_write_tweak` and `rola_write_tweak_cancel` make the history commands callable from C and from C#, and `rola_history_operations` lists what a Workspace recorded, newest first. Each call runs the same `librorolala` workflow the command runs, and refuses with the same reasons: an operation that stands only in part is answered with `stop` or `continue` chosen by the caller, since an ABI has no question to ask, and a file that changed after an operation is refused unless the request carries `force`.

`undo`'s core moves out of the command and into `librorolala::write::undo`, split into a read that classifies the stack and a walk that reverses it group by group, so the command and the ABI cannot drift apart. The changes an undo writes are the changes the next reading compares against, which is what keeps `rola track` from being told there is nothing to record after an undo put a file back.

The operations `rola_history_operations` answers now carry the changes each run recorded, one `RolaHistoryChange` per effect: the kind of thing that changed, the path before and after when it moved, and one word for what became of it. A reader that draws a log no longer reads the journal's format, so the two cannot disagree about what a run did.

### 47. [`librorolala`] [`write`] Export the content fetch as rola_write_fetch_with

`librorolala` carries the fetch of named entries' content as one workflow, `FetchWithRequest::fetch_with`, and the C ABI exports it as `rola_write_fetch_with`. It reads the copy of the Vault's Layout a fetch left, or the Layout the Workspace works in when no copy is here, and reads path and `Uuid` words through the structures of the trees they name. A tree target brings every position's content and, when asked, the chain it stands on. It syncs the index down-only when a named version, or a version a position inside a tree pins, is not in the local one, and refuses rather than syncing when the request forbids it. The command line and a C# caller enter the same function, so the order they read and fetch in cannot drift.

### 48. [`librorolala`] [`write`] Move the Layout, storage and index writes into librorolala

The write workflows behind `rola layout path` and `rola layout entry` now live in `librorolala::write`: storage puts and extracts, Layout batches, path bind, unbind, move and switch, entry write, remove, owner changes, description changes, preference changes and version changes, the tree cache rebuild, VCS index object writes, file version writes, single file tracking, single path retracking and alignment in a Workspace or a Vault, content fetching, and the sync plan and its carry, the collecting planning and sweep, the checkout cache writes, restores and forgets, and store and index repacking. The tree's own writes live there too: `tree init`, `tree add`, `tree rm`, `tree reset` and `tree write-desc`. The command line and the C ABI call the same functions, so their order, their checks and their failures cannot drift.

The five whole workflows are there as well: `write::ownership` plans and applies a hold or a giveup, `write::bring` resolves references, brings entries in and merges a variant, `write::track` plans a recording and applies the messages in one batch, `write::align` runs every alignment mode, and `write::retrack` moves a recording. A shared request layer resolves the Workspace, the account, the Vault name and address, and the candidate Vaults from values rather than from a command's resources. The C ABI exports the one-shot flows as JSON requests and answers: `rola_write_bring` for both the bring of entries and the variant merge, `rola_write_retrack`, `rola_write_align` for the whole workflow with the single-entry form renamed `rola_write_align_entry`, `rola_write_ownership_plan`, `rola_write_ownership_apply`, `rola_write_track_plan` and `rola_write_track_apply`, each taking a `RolaProgress` and a `RolaCancellation`. The sync workflow is a request-shaped plan and apply as well: the plan fetches the Vault's Layout before reading it, a plan holding a blocked entry is refused before anything is written, and both check the caller's cancellation between entries.

### 49. [`librorolala`] [`write`] [`layout`] Write a fetched Vault copy and fork an entry

`rola_write_layout_move_fetched` and `rola_write_layout_remove_fetched_entry` move a path or remove an entry in the fetched copy of a Vault's own Layout, making the Vault's action first and writing the copy only to what it answered. `LayoutWriter` gained `MoveFetched`, `RemoveFetchedEntry` and `SwitchEntry`, the last carrying the entry's preference along with its version, owner and description. The desktop's low-level Layout commands no longer start `rola`.

The archive a soft delete makes is a change of its own as well: `LayoutOp::SoftDeletePath` moves a path under `@/removed/<date>/`, dated in UTC, and `rola_write_layout_apply` carries it as the `RolaWriteLayoutOp_SoftDeletePath` tag. A caller names the path it has and never the archive's convention, which is why `rola_write_layout_soft_delete_path` and `rola_write_layout_soft_delete_fetched` exist rather than a caller computing a target: the second asks the Vault to make the move and writes the copy to what it answered, as the other two fetched writes do. `LayoutWriter` gained `SoftDelete` and `SoftDeleteFetched`, `VaultWriter` gained `SoftDelete`, and the C++ layer states the change as `LayoutOpKind::soft_delete_path`.

### 50. [`modules`] [`rola-sharp`] Add the C# bindings

`RolaSharp` is the C# bindings: a generated `RorolalaBinding`, the `Scope` family over users, daemons, Workspaces, Vaults, Layouts, stores, VCS indexes, statuses, trees, ownership, inverse indexes, version graphs, books and ignore rules, and the writers over storage, Layouts, the tree cache, VCS indexes, file versions, one file's tracking and one path's retracking, and store and index packing. The read side no longer writes the tree cache; the write side calls the same `librorolala` workflows as the command line. Workspace and Vault scopes can be opened from any nested directory. The tree scope answers a tree's mark as well as its status: the Layout entry id, whether a description is staged and what it says. The user scope reads the userdata name the assembly was built for, which is `release` unless the build names another, and takes a name explicitly when a caller wants one; `Home` is gone, because the name rather than the user's home is what it reads.

The writers over the whole workflows are there too: `Bring`, `BringVariant`, `Retrack`, `Align`, `PlanOwnership`, `ApplyOwnership`, `PlanTrack` and `Track`. Each takes a request record and answers a result record, the plan a track asks for is the exact text the native side answered with, and the single-entry alignment is now `AlignEntry`. The sync writer takes a `SyncRequest`, the plan it was handed and a `Progress`, so what a panel previewed is what it applies. An ownership plan can be handed back to `ApplyOwnership`, and every write failure has its own kind, tree and missing Vault included.

`RolaPaths` now answers the file a Workspace keeps its own ignore rules in and the directory a fetch leaves a Vault's rules in, both read from the constants the library exports rather than spelled in the bindings.

### 51. [`modules`] [`rola-sharp`] [`history`] Run the history operations from RolaSharp

`HistoryWriter` folds a chain, cuts it, applies a sheet to it and puts back what the last recorded operations changed, and `OperationLogScope` reads the operations a Workspace recorded, newest first, with `UnreadableCount` for a file that did not read. `UndoPlan` reads the stack and says how each operation stands without writing anything, so a caller that asks its own way can ask first, and `UndoPartial` says what an operation that stands only in part means to it.

The writer is one over a Workspace the caller has already read, as every other writer of this assembly is, and the read side releases every native handle before it answers, so a scope holds managed memory between reads and nothing else. The C ABI's own kinds cross as they are: `Collapsed`, `CutResult`, `Tweaked` and `Undone` carry the fields the answer names, and a refusal is the `RolaWriteError` every write raises.

`RecordedOperation` carries what its run changed as `RecordedChange` records, so a caller that shows a log reads the effects the journal recorded rather than the journal's format.

### 52. [`modules`] [`storage`] Bind a Workspace, a Vault or a git-rola project to separate stores

The store a Workspace, a Vault or a `git-rola` project writes content to is a set of stores rather
than one directory. `workspace.toml` takes `[default] storages`, `vault.toml` takes
`[storage] storages` and `rola.toml` takes `[[storages]]`; each is an order, and the place's own
store is last when `.` is not written among them. A write goes to the first store that is there, and
a read tries each in turn until one answers. `rolast.toml` records the Workspaces and Vaults that
write to it under `[workspaces] connected` and `[vaults] connected`, and
`rola pack --garbage-collect` keeps what every recorded place keeps. `rola create --storage`,
`rola init --storage`, `rola storage create`, `rola bind <DIR>` and `git rola bind` make and bind a
store; the last also binds a Vault address under a name. A store that is read-only can be bound for
reading, and a write to it fails rather than moving to another store. `RolaSharp` reads the bindings
into `WorkspaceConfig.Storages` and `VaultConfig.Storages`, `StorageScope` reads every store of the
place it was made from and writes through the first one that can be written, and
`StorageWriter.Create`, `WorkspaceWriter.BindStorage` and `VaultWriter.BindStorage` are the C ABI
calls for making and binding a store. A collecting run refuses a store with no usable root even
with `--force`, a store that records nobody gets its one `.` and not one per list, and a binding that
is gone or read-only is said on standard error instead of being skipped in silence. A read that
spans several stores is planned as one batch, so each store's packs are opened once and a content of
many chunks is read from whichever store holds each of them in the order they are named. `git rola
bring` and `git rola update` build a runtime that can open a socket again, so fetching content from a
Vault no longer panics.

### 53. [`modules`] [`storage`] [`fsck`] Answer whether a store holds together

`RorolalaStorage::fsck` answers with an `FsckReport`: the findings of a check
that reads the layout first and content only when `FsckOptions::full` asks it
to. The structural check names broken pack indexes, pack files that are gone,
manifests that do not read, and contents whose chunks are missing. The full
check reads every key the store names and checks it against its key. Nothing is
repaired.

### 54. [`utils`] [`constants`] [`abi`] State the ABI version and pin every transparent layout

The C header now states the version of the ABI it describes, as `ROROLALA_ABI_VERSION`, `ROROLALA_ABI_VERSION_MAJOR`, `ROROLALA_ABI_VERSION_MINOR` and `ROROLALA_ABI_VERSION_PATCH`, and the library exports the same number as `ROLA_ABI_VERSION`.

Every transparent struct, union and enum the header declares carries a size macro and an assertion of that size, and every struct field carries an offset macro and its assertion, so a caller compiled against another layout is stopped at compile time. The header also states once what every export assumes: string encoding and ownership, out of range reads, handle ownership and threading, the absence of an initialisation call, and which calls can fail.

## Refactor

### 1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`contract`] Remove the empty IRola capability interface

The Desktop's `IRola` interface and the `Rola` member of `IPluginHost` are removed. The interface
was empty from the day it shipped: no plugin read it, and the plugins that need Rorolala call the
bindings in `modules/rola-sharp` directly. `HostServices.Rola` and `RolaCapability` go with them.

A plugin that read `IPluginHost.Rola` must drop the read. The contract assembly is raised to 0.17.0,
so a plugin built against 0.16.0 is refused at load and must be rebuilt.

### 2. **\[BREAKING!\]** [`librororala`] [`ffi`] Stop sending and answering JSON across the C ABI

The C ABI no longer takes or answers JSON. Every read that answered a document now answers a typed handle, every write result is a typed handle, and every request is a struct the caller fills, so a C or C++ caller reads fields instead of parsing a document.

Every old JSON export is gone: no export is named after a JSON document, and no export takes a request document. The aggregate read `rola_v2_read_json` and its `RolaV2ReadError` are removed, and so are the JSON error export and the three tree writes that took a JSON array of paths, which now take a `RolaStrSpan`. `RolaJsonError` is no longer part of the header.

The `RolaActionError` JSON payload is now a struct with the message, line and column as fields, so an error message still crosses without a pointer the caller does not own.

`ROROLALA_ABI_VERSION` is now 10200. A caller built against the previous header has to be rebuilt: the removed functions and request documents do not exist, and the exports they replaced take different arguments.

### 3. **\[BREAKING!\]** [`modules`] [`daemon`] [`abi`] Type the daemon action requests and answers across the C ABI

The daemon actions are a request struct or a slice the caller fills, not a `const char *` document: `RolaDaemonSyncAllRequest`, `RolaDaemonListRemoteRequest`, `RolaDaemonSyncHashesRequest`, `RolaDaemonListRemoteIndexRequest`, `RolaDaemonReadRemoteIndexRequest`, `RolaDaemonFetchLayoutRequest`, `RolaDaemonRequestOwnershipRequest`, `RolaDaemonGiveupOwnershipRequest`, `RolaDaemonFetchIgnoreRulesRequest`, `RolaDaemonRemoveRemotePathRequest` and `RolaDaemonBringRemoteIndexRequest`, beside the `RolaDaemonRemoteCreate` and `RolaDaemonRemoteSet` arrays `rola_daemon_action_write_remote_entries` reads. `rola_daemon_action_sync_index_all` takes no input at all. Every string in a request is borrowed for the call.

The answers that were JSON documents are typed handles: `RolaDaemonOwnerships` and `RolaDaemonOwnershipOutcome` for a hold or a giveup, `RolaDaemonEntryWrites` and `RolaDaemonEntryWriteOutcome` for a batch and a single write, `RolaDaemonChainOutcome` for a brought chain, `RolaDaemonEntryRemoveOutcome` for a removal and `RolaDaemonPathMoveOutcome` for a move, each read through its getters and released with its own `free_` function.

`ROROLALA_ABI_VERSION` is now 10300. A caller built against the previous header has to be rebuilt and to fill the request structs instead of serialising a document.

### 4. **\[BREAKING!\]** [`modules`] [`rola-sharp`] Remove the first-generation C# bindings and keep RolaSharp as the one assembly

The first-generation C# bindings are gone from `modules/rola-sharp`. The project, the assembly and the namespaces are `RolaSharp` and `RolaSharp.Write`, the names the removed generation held, and the `Scope` family and the writers are the whole surface. A caller of the removed `RolaLayouts`, `RolaLayoutEntries`, `RolaWorkspaceConfig`, `RolaAccounts`, `RolaMembers`, `RolaTreeMark` or `RolaKeyLocateRule` moves to `LayoutScope`, `WorkspaceScope`, `UserScope`, `AccountScope`, `TreeScope` and `RolaPaths`; the key rule is no longer a public handle. A binary built against the old `RolaSharp.dll` has to be rebuilt, since the assembly carries the same name and a different surface.

### 5. **\[BREAKING!\]** [`utils`] [`location`] [`user-data`] Keep each build's user data under its userdata name

The user-level directory is now `<data home>/rola/<userdata-name>/`, where the name is chosen when
the artifacts are built: `cargo dev export --userdata-name=<name>` (default `develop`) and
`cargo dev publish` (always `release`). The keys, the account the work acts as, the address
history, the last exit code, the daemon's registry and preference, and the Desktop program's
configuration and cache all sit under the name. A run built for one name does not read another
name's files.

A machine that already has files under `~/.local/share/rola/keys`, `rola/daemon` or
`rola/desktop` does not find them after this change. Move them under `rola/release/` for a
published program, or `rola/develop/` for a development export. The old layout is not read and is
not migrated.

### 6. [`app`] [`rola`] Run the write commands through librorolala

`rola bring`, `rola track`, `rola align`, `rola retrack`, `rola hold` and `rola giveup` no longer keep their own workflow bodies. Each builds the library's request, calls the same function the C ABI calls, and keeps only the arguments, the completion, the editor, the words and the drawing. What a run prints and the exit code it ends with are unchanged, except that a variant merge no longer says what was fetched from the Vaults, since the library answers the merge without that report.

### 7. [`app`] [`ROLALauncher`] [`settings`] Center the launcher's setting names and drop their hints

The launcher's settings window no longer draws a sentence under `Day or night` and `Window frame`. Each name sits on the middle line of the row its control is on, and the two hint keys are gone from the translations. The dialog is shorter because it sizes to its content.

### 8. [`app`] [`RorolalaDesktop`] [`icons`] Draw every Desktop picture from Phosphor Icons

The Desktop program, its plugins and the launcher now draw their interface pictures from Phosphor Icons instead of Google's Material Design set. `cargo dev icons` clones `phosphor-icons/core` at a pinned commit into `THIRD_PARTY/phosphor-icons` and draws the `regular` weight, and each `icons/` directory carries the MIT license and the commit it came from. The pictures keep their role, so the keys and the generated C# constants are renamed to the Phosphor names they now draw: `CropSquare` is `Square`, `MoreVert` is `DotsThreeVertical`, and `EditNote` is `NotePencil`. A picture worn as a badge is drawn again at bold under a `-bold` key, because a tile shows it at a dozen pixels where the regular weight closes up, and the menus, the progress capsules and the dock headers keep the regular picture. The set's MIT license is laid beside the programs as `THIRD_PARTY/Icons/Phosphor/LICENSE`, so an export carries the terms of the pictures it embeds. The file listing's own icon sets, Adwaita and pure-style, are unchanged.

### 9. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Stop drawing a word over an empty folder

The folder tree and a plain directory listing no longer draw a folder picture and a word over a place
that holds nothing. The row the tree has is the answer, and the word sat over space that belongs to
the tree. A logical listing, which lists what a provider answers at an address rather than what a
directory holds, keeps its word, because there the empty answer is about the address.

### 10. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw the folder tree as a list of places

A folder's step in the tree is now its name alone: the shared folder picture is gone, since the
chevron already says which rows open. A file keeps its picture, and the picture stands where the name
of the folder holding it begins rather than one indent further in, so a file reads as something
inside the folder rather than as a step beside it. Badges stop six pixels before the row's right
edge, the guides start half an indent from the pane's edge and reach the foot of each step, and the
tree no longer scrolls sideways.

The look gives a step the pane's whole width: the wash reaches both edges, its corners are square,
the arrow has room on either side, and a step is two pixels taller.

### 11. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Draw the Accounts dock in the work's own language

The Accounts dock is drawn in the language the Overview and the Workspace dock use: a heading naming the accounts and counting them, a plus that asks for a new pair, and a row per account with the mark of the one in use and the square buttons for what may be done about it. The page had a field open at its top and three words for each row, which read as a form beside the work rather than as one of its panes. The create field no longer stands open; the plus opens a bubble holding only the name, where Enter makes the pair and Escape leaves it, so reading the accounts is the whole of the page when nothing is being made.

A row wears the account's key, its name, the current account's mark beside the name and three square buttons: use it, export its public key, remove it. The account in use wears its Use in the colour of what is settled, and the removal wears the error colour through, its mark included. An empty key store and a read that failed each say their one line under a mark.

### 12. [`app`] [`RorolalaDesktop`] [`theme`] Draw a scrollbar as a quiet pill over the content

Every scrolling pane in the Desktop now draws its scrollbars over the content rather than beside it,
so a bar that appears or goes away does not narrow what is being read. The vertical bar has no arrow
at either end and its thumb is a pill whatever its length. It is invisible until the pointer is in
the pane, is drawn faintly then, and is drawn more strongly while the pointer is over the bar itself.

### 13. [`app`] [`RorolalaVCSPlugin`] Bring and own entries through the C# writers

The bring flow, the join path, the ownership menu and the ownership sources no longer start `rola`. Bring builds a `BringRequest`, the join a `BringVariantRequest`, and ownership plans with `PlanOwnership` before it applies with `ApplyOwnership`, keeping the per-path failures and the allow-partial behaviour. No desktop file references the V1 assembly any more; the layout path move and the Vault's own ownership doors stay on the command line.

### 14. [`app`] [`RorolalaVCSPlugin`] Read the ignore rules, the Workspace and the account from the C# bindings

The ignore rules, the Workspace check and the account the work acts as now come from `RolaSharp`'s `IgnoreScope`, `WorkspaceScope` and `UserScope`. The V2 user scope gained the current account name, which the old user reader had and no V2 member answered. Listing order, i18n keys and the silence of a read that cannot be made are unchanged.

### 15. [`app`] [`RorolalaVCSPlugin`] Run track, align and retrack through the C# writers

The track, retrack and align commands no longer start `rola`. Track plans, keeps the subjects the plan answered and applies that same plan with the one message the panel holds; retrack and the align modes build their request and call the writer; the tree restore makes the tree-relative path absolute before it asks. A refusal whose category the desktop has no words for is shown as the writer's message. The command line remains only for the file removal an unmerge does before its align.

### 16. [`app`] [`RorolalaVCSPlugin`] [`graph`] Read the version graph from the C# bindings

The version graph's variant reading comes from `RolaSharp`'s `VariantGraphScope`, with the same records, the same silence when there is no graph, the same one warning for a read that fails otherwise, and the same drawing. V1's version graph type stays until a V2 consumer needs the fields it alone carries.

### 17. [`app`] [`RorolalaVCSPlugin`] [`layout`] Move a path through the C# Layout writer

A move in the Workspace's own Layout, and the bring's local move, no longer start `rola`: they open the Layout the panel holds and call `LayoutWriter.MovePath`. A move in a fetched Vault copy and the new-uuid fork stay on the command line, because the writer cannot write a fetched copy and its `ChangeUuid` is not the fork the command makes.

### 18. [`app`] [`RorolalaVCSPlugin`] [`overview`] Read the overview from the C# bindings

The overview, status, standing, merge, upstream, lock and sync panels read through `RolaSharp`'s `StatusScope` and `OwnershipScope` instead of V1's `RolaStatus` and `RolaOwnership`. The fields, the i18n keys and the silence when there is no Workspace are unchanged; the graph and tree panels keep V1 until their own slices.

### 19. [`app`] [`RorolalaVCSPlugin`] [`sync`] Run sync through the C# writer

The sync panel and the sync strip no longer start `rola`: they build a `SyncRequest`, plan with `PlanSync`, and apply the same plan with `Sync`, draining `Progress` on the dispatcher into the same records and bars. The scope dropdowns no longer show the `--no-index`, `--no-layout` and `--no-storage` flags, since the command no longer runs; their labels, checked state and effects are unchanged. The Vault Layout fetch that planning makes before the apply has no bar yet, because only the apply holds a progress handle.

### 20. [`app`] [`RorolalaVCSPlugin`] [`tree`] Read a tree from the C# bindings

The tree panel, the tree reading and the graph bars that show a tree read through `RolaSharp`'s `TreeScope` and `TreeStatus`. The records, the silence when no tree is there and the i18n keys are unchanged; the graph records themselves stay on V1 until their own slice.

### 21. [`app`] [`TerminalPlugin`] Run the terminal's pty through the C# bindings

The terminal view opens, reads, writes and resizes its pseudo-terminal through `RolaSharp`'s `Pty`. The argument encoding and the size clamp are the ones the old wrapper made, so the program started and the terminal's extent are the same. The plugin references V2 alone now that its only V1 use is gone.

### 22. [`librorolala`] Resolve accounts and Vaults from one implementation

The account search and the Vault name and address rules are now `librorolala::keys` and `librorolala::remote`. The command line's key search and `ResCurrentRemoteVault` delegate to them, and the ABI request layer calls the same functions, so the scopes, the order, the shadowing and the failure wording have one place to be kept right.

### 23. [`librorolala`] [`vcs`] Drop the chain's terminal drawing

The terminal drawing is gone from `rorolala-vcs`: `draw`, `Cell`, `Role`, `Drawing`, `VersionRow` and
the layout that fed them. What a terminal shows is drawn in `rola`, and the chain's shape stays, since
the Desktop's Version Graph reads it. Nothing the command line or the C ABI exposes changes.

### 24. [`librororala`] [`abi`] Name every C ABI export after one rule

Every exported function, type and release now follows one rule: a function is `rola_<area>_<subject>_<verb>`, a type is `Rola<Area><Thing>`, and a release is `free_` followed by the type in snake case. `locate_rola_workspace` is `rola_workspace_locate`, `VaultConfig` is `RolaVaultConfig`, and `free_rola_vcsindex` is `free_rola_vcs_index`, to name three.

Two exports are gone because another already answers the same question: `try_get_variant_from_object` and `try_get_version_from_object`, where `rola_vcs_index_object_variant_read` and `rola_vcs_index_object_version_read` remain. The header now also refuses a name that does not follow the rule, so a new export cannot land outside it.

# 0.3.0 (2026-11-17)

## Bugfix

### 1. [`app`] [`rola`] [`sync`] [`tree`] Carry a tree's whole chain when a sync uploads or a checkin brings it in

A sync uploaded the structure of every version in a tree's chain but expanded only the head structure's files, so a new Workspace could see an older version's name and structure and still not put its content back: retracking that version fetched files the Vault had never been given. The chain now expands the content of every tree version on upload, and a sync with no Layout plan does the same for the variants it carries. A checkin now brings every structure in the tree's chain, not only the head, so the older version a retrack reads is here, and a fetch can ask the same Vault again for what a tree's structure names instead of stopping after its first ask. A Vault that was written before this fix has to be synced again from a Workspace that still holds the older versions.

### 2. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`icons`] Draw badge pictures at whole pixels and without a circular clip

A badge's picture was clipped to a circle and scaled to a fractional size, so a small mark lost its corners and read as a blur. The picture now keeps its square mask, is scaled to a whole number of pixels, and the badge is laid out on whole pixels; the badge's own ground remains the circle. The picture is also reduced once to the size it is drawn at and kept, rather than being reduced by the compositor every time it is shown.

### 3. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw a chosen tree row once and centre its badges

A chosen tree row is one rounded wash over the whole step, rather than a wash on the row and a second one around its name and icon. The badges at the row's right are centred on the step, so the room above and below them is the same.

### 4. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Keep the local pill on the draft while a file is edited

The Version Graph no longer draws an edited file's local pill on the version its draft is based on as well as on the draft. While the file has an unrecorded change, its draft is the one card that names it; the baseline version keeps the entries of the other sides.

### 5. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Keep the message field's pointer and row steady

The message field under the Version Graph is the whole room beside the TRACK button, but the pointer read as text only over the line the message is drawn on: the padding around that line and the empty width after it read as ground, although a press there focused the field. The field now names the text cursor itself, so every part of its room inherits it.

The hint is a text block and took the body type rather than the field's, so it was taller than the line that replaced it and the strip shrank when typing started. The hint now takes the field's own type, so a row showing the hint and a row showing a message are the same height.

### 6. [`modules`] [`storage`] [`pack`] Forget a pack's listing when its last index goes

A pack left empty by a removal is dropped from the store and from the list of packs at once, rather than waiting for a directory timestamp that a file taken out does not move on every filesystem, so a store that has let go of its last pack does not go on naming it.

## Optimized

### 1. [`modules`] [`chunking`] [`text`] Stop a text cut at the bound when a line runs past it

A text cut was moved on to the end of the line it landed in with no bound, so a file of one enormous line, a minified script or a single-line JSON, had its first cut moved to the end of the file and was stored as a single chunk. The move now stops when the line has more than `max` left to run, and the line is cut through there.

Short lines are unchanged: a chunk still ends at a line end, and may run past `max` by the line it moved over. No chunk is longer than twice `max`.

### 2. [`modules`] [`inverse-index`] [`table`] Build the inverse index in the buffer it is written from

`Table::encode` built the records in a buffer of their own and copied them behind the header, for a table that may be tens of megabytes. The records are now written directly behind the header and the digest is filled in afterwards.

### 3. [`modules`] [`protocol`] [`frame`] Read a carried frame into the buffer it is being put together in

A frame read for a blob carried in pieces allocated a buffer of its own and then copied it into the blob being assembled. `read_frame_into` reads the frame into the tail of the destination, so a large content crossing a sync is copied once rather than twice.

### 4. [`modules`] [`storage`] Cut unclaimed binary content on its content, and write chunks in packs

Binary content no policy claims and no ZIP signature marks was written whole, so an edit to a large PSB, TIFF, EXR, TGA, WAV or FBX binary rewrote the whole file. Content of at least 256 KiB is now cut on its content, with chunks of 16 KiB to 256 KiB, so an edit costs the chunks it fell in.

A chunked write lays its chunks down in a pack rather than as one file each, and a chunked read plans every chunk before reading any of them, so a content of thousands of chunks no longer costs a file, a pack lookup and a pack open per chunk. A pack lookup takes the root state the caller already holds, so the store is canonicalised once for a content rather than once per chunk. The manifest is still written loose, and the chunks are published before it is written.

Neither the cut nor its bounds are recorded in the store, so content written before this reads back unchanged. The first save after upgrading re-cuts a large binary once, and later versions share chunks with it.

Reads and writes no longer copy content on the way through: a payload stored as it is is borrowed rather than encoded into a second buffer, a manifest is decoded in place, and a file's key is hashed as it streams. An extract writes each chunk to the file and hashes it as it goes rather than putting the whole content together in memory.

### 5. [`modules`] [`workspace-analyze`] [`fingerprint`] Stream a binary file through the status reading instead of holding it

`rola status` read every changed file whole to fingerprint it, so a two gigabyte `PSD` took two gigabytes of memory. A file is now opened, sniffed on its first 8000 bytes, and hashed as it streams when it reads as binary; only a text file is held whole, because the spans a move is guessed from are cut out of all of it. The tree reading uses the same stream.

## Feature

### 1. **\[BREAKING!\]** [`app`] [`rola`] [`tree`] Version a directory as one tree

`rola tree` is the namespace for a directory that is a version in its own right: `init`, `status`, `add`, `rm`, `reset`, `desc`, `write-desc`, `cat-desc`, `ls-tree`, `ls-staging-tree` and `diff-stat`. A directory holding `.rola-tree` is one unit of work, `rola track` records its staged structure as one version, and it is named and described in the same list as a file: the group message, its own `--file-message` by position and the same editor sections all work for it. `rola status` inside a tree reads the tree itself, while naming a tree draws its version chain the way naming a file does, with a draft above the chain while its work is unrecorded. From outside a tree, its work is one row among the Workspace's structural and content changes, a tree object beside the paths, with trees drawn before files and zero parts left out. The tree commands end with exit code 94 for arguments they cannot use, 95 for a path outside every tree, and 99 for a tree that cannot be read or written.

`rola tree reset` puts the staging area back to the recorded version, for the whole tree or only the paths named, and leaves the work untouched. `rola tree desc` opens the same editing file and editor as `rola track` and stages what the editor wrote only after it ends successfully, so a cancelled edit leaves the staged description as it was.

A tree records the Layout entry it is at in `.rola-tree/id`, so a directory moved outside Rorolala is found again as one move by `rola status` and `rola layout tree-diff`; a tree with no id to match reads as a loss and a gain, and `rola align --move` connects the two so the next reading pairs them. The mark is given the hidden attribute where the platform has one, so Windows no longer shows a tree's own data beside its work. A scan that meets a tree looks through its directories for trees nested inside it rather than stopping at the first, so the inner tree is the entry the Layout names. A `.rolaignore` file in any directory of a tree applies to that directory and its children, a deeper file deciding after a shallower one, as `gitignore` does. A Workspace whose root is a tree keeps it at the reserved root path, shown as `.`.

`rola align --restore` puts a whole tree back from a version, and a tree whose directory was deleted is restored whole: which paths are trees is read from the Layout rather than from a mark that is gone, so the directory, its `.rola-tree` skeleton and its baseline are recreated, a path inside the tree names the tree, and a file sitting where the tree belongs is replaced.

The first `rola tree add` of a large tree reads each file once and publishes whole content, chunks and manifests as a few packs; `track` carries those packs into the Workspace store instead of publishing loose entries. A later add leaves an entry whose scanned content key matches the staged entry alone and reads only what changed. A tree of about 660 files and 11 MB fell from about 24 seconds to about 0.4 seconds for its first add and from about 6 seconds to about 1 second for its first track, and a repeated add fell from about 24 seconds to about a tenth of a second.

A tree whose own Layout entry is a wrong change says so in `rola tree status`, in the lines `rola status` draws inside it, in `rola tree diff-stat` and `rola layout tree-diff`, and in its GUI badge, rather than presenting the change as ordinary modified work. Removing a tree's path from the local Layout removes the tree's entry with it; a file's path still unbinds as before.

Naming a tree or anything under it in `rola hold` or `rola giveup` names the tree's one entry, so its ownership moves as one thing. A tree merges with `rola checkin --join <VARIANT> --tree-merge`, which compares two structures over their shared version and leaves `~theirs` copies beside the work for what both sides changed.

Breaking: the Layout snapshot format is version 3 and its records carry a kind byte. A Workspace or Vault written by an earlier version cannot be read by this one, and a Vault written here cannot be read by an earlier one. A sync carries the kind of each entry it creates, so a Vault's Layout records trees as trees, and a path the two sides name as different things is refused rather than transferred. A tree's structure names what its version holds, so a sync carries the head version's structure and its description and file content in a second exchange.

### 2. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] Check ownership before opening a file from the Desktop

A single file opened from the Desktop now passes through the host's open pipeline, and `RorolalaVCSPlugin` registers the ownership check that runs in it. A tracked file another account holds opens only after the warning that a change would be recorded as an error. A tracked file nobody holds offers to hold it and open it, to open it as it is, or to cancel; holding runs `rola hold`, reports the run on the progress stack, and opens the file when the run ends. A hold that fails offers a retry, an open without holding, or cancel, and goes back to the warning when another account took the file in the meantime. A batch of entries opened from a menu or with `Enter` is opened as before, since the question is asked once for one file.

The plugin contract changes with it: `IOpenHook.OnOpen` is now `IOpenHook.OnOpenAsync`, `IPluginHost` carries the `OpenPipeline` a plugin opens through, and `IDialogs.Ask` answers which button of a `Choice` was pressed without running the answer's action. The contract assembly is raised to 0.16.0. A plugin implementing an open hook must move its body to the asynchronous method; a host implementing `IPluginHost` or `IDialogs` must add the new members.

### 3. [`app`] [`cli`] Draw the help page as a heading, a marked usage line and underlined flags

The help page of every `rola` command, and of `rola-daemon`, now opens with its description as a `#` heading, drawn in bold rather than as one more line of prose. The command name in a usage line is drawn in green and underlined, each flag in a flag list is underlined, and a note sits in an alert drawn with a `|` gutter and its own word. The error help lines are one sentence each and say what a reader can do, rather than restating what the error line above them already said.

A help page was one flat block of text: the description, the usage line and the flag list read alike, so a reader looking for the usage line read the whole page to find out where it was.

### 4. [`app`] [`cli`] [`RorolalaDesktop`] [`plugins`] [`tree`] Restore a tree's file to its baseline or its staging area

A file inside a tree could only be put back as part of the whole tree, while a file outside one had its own restore. `rola align` now takes `--restore-modify` for a file inside a tree, which writes the version the tree records over it, and `--restore-staged`, which writes what the tree has staged. The file menu a tree holds offers the two as `Restore to baseline` and `Restore to staged`, asks before the work is overwritten, and reports a run that fails.

### 5. [`app`] [`cli`] [`RorolalaDesktop`] [`plugins`] [`tree`] Retrack a tree to a version, an entry, or a fork

A tree's retrack moved only its pointer to another version; a file's also took another entry's `Uuid` or forked a fresh one. `rola retrack` now does all three for a tree: a version writes the tree's recorded structure over the work, an entry makes the path record that tree and writes or keeps the content as the two versions stand, and `--fork` gives the tree a new `Uuid` and writes the id its mark keeps. The Version Graph's fork of a local entry runs that retrack rather than changing only the Layout, so the tree's mark and its Layout entry stay one identity. A file inside a tree names the tree for a retrack in both the command line and the graph, since the Layout holds the tree as one entry. Content a tree version names but this store does not hold is brought from the Vault before the tree's work is written over.

A retrack compares the version it moves to with the structure the tree recorded and fetches and writes only a path the two differ in; `--force` still writes every path. A one-step retrack over a tree of several hundred files fell from about nine seconds to about half a second.

### 6. [`app`] [`desktop`] [`launcher`] [`rola`] [`git-rola`] Open a git-rola project's Vaults in a view and record a move in its two files

The Git plugin offers `git-rola@`, a logical view of what a git-rola project is upstream of. Its
root lists the Vaults `rola.toml` declares, and each one opens that Vault's Layout, read-only and
draggable into the work to be signed in. The local side stays the file tree: a signed-in material is
marked there in the program's disabled grey, and a move made there is recorded in the project's own
files.

The logical-view prefix grammar now allows a hyphen inside a segment, which is what `git-rola` needs.

`rola desktop` hands the window a `ROLA_GIT_EXE` beside the `ROLA_EXE` it already handed it, so a
view runs the `git-rola` exported beside the window rather than one a `PATH` happens to answer.

`git rola upstream [<vault>]` lists the paths a Vault's Layout names, each with whether it is a file
or a tree, which is what the view reads.

`rola fs-ops mv` in a directory holding a `rola.toml` beside a `.git` edits the mapping in
`rola.toml` and the material's path in `rola.lock` instead of a Workspace Layout, keeping the
content and the kind. A destination the project already names is refused, and so is a move out of it.

ROLALauncher imports a directory that is a git repository with a `rola.toml`, and opens the Desktop
on it, where a new `Git Rola` layout preset pairs the file tree with its upstream.

### 7. [`app`] [`git-rola`] List a lock's paths and sign a Vault's in with bring

`git rola` has three commands more. `entries` lists the paths `rola.lock` names, one a line, as the
lock writes them; a tree is listed at its own path, since that is the name that selects it.

`bring` signs the entries of a Vault's Layout in to a project: it reads a reference the way `rola
bring` does, appends the mapping it resolved to `rola.toml`, appends the material to `rola.lock`,
and places the content. `--vault` names the Vault to read, and `--by-name` lands each reference by
its own name under a directory destination.

`refresh` applies `rola.lock` to the working tree, the state and the exclude block without reading
`rola.toml` or reaching a Vault. A material changed after it was placed stops it before anything is
moved, so an edit is never thrown away silently; `restore` is how one is thrown away on purpose.

### 8. [`app`] [`git-rola`] Place a tree material as the directory its structure names

`git rola update` now brings a tree's structure and every content the structure names into the project's store. `init`, `update`, the hooks and the wrapped git commands place a tree as the directory its structure names, take the whole directory out before git changes the work tree, and put it back after. `check` reports each path inside a tree that differs, `restore` puts a whole tree back from a lock, and a path inside a tree selects that tree. A tree is placed as work only: no `.rola-tree` mark or baseline is written, since the Layout and the index are not this program's.

### 9. [`app`] [`rola`] [`vcs-index`] Read whether a version's content is here, and ask which Vault holds it

`rola vcs-index can-retrack-offline` answers, for a variant hash, a version hash or a path the Layout records, whether every object from it to its content is stored here, so a retrack to it needs no Vault. A content kept cut is held when every chunk is, and a tree is checked down to the files its structure names. `rola vcs-index search-source` asks every Vault the Workspace has bound which of them holds that content, and answers with the Vaults that do; a Vault that cannot be reached is reported rather than ending the search. Both commands answer in the order their targets were written, and `--json` writes the same answers as data.

The reading crosses the C ABI as `rola_can_retrack_offline_json`, and the search as `rola_search_source_json`; both take a directory and a JSON request and answer with one JSON document. The search reaches the network, so `--offline` refuses it, and a search that no Vault can answer is still an answer rather than a failure.

### 10. [`app`] [`RorolalaDesktop`] [`docking`] Switch the arrangement from a layout preset

A `Layout` menu now sits at the top of the window beside `Window`, with one entry for every layout file laid beside the program in `layout-presets`. The entry is named by its file, with the underscores turned into spaces and no translation: a preset is a file a person puts there, and the file name is the one name it has.

Choosing one replaces the arrangement at once. The docks of the main window and the windows of docks' own are let go of before the preset's tree is opened, so a preset describes the whole arrangement rather than adding to what is already there. The arrangement chosen is written on the next save like any other, since it is where the work goes on from.

Five presets ship under `app/desktop/Presets/Layouts`: a file manager, settings, a terminal, and two version control arrangements. Their split ratios are rounded to the shares they were drawn at, and the untouched copies they were adjusted from stay in `__raw` and are not laid down.

### 11. [`app`] [`RorolalaDesktop`] [`menu`] Fold the menu bar into a button

The title row no longer carries a menu bar. One button in the row opens the same top-level menus in a flyout, in their old order, with the Window menu still listing the docks and its commands. The button has a tooltip and an accessible name, and a press on it does not move the window.

### 12. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`colour`] Mark folders with a colour from a plugin rule

Entries can be marked with a colour by a rule a plugin registers. A marked directory gives its colour to everything under it, and the nearest marked directory wins. The file tree draws one thick line beside the marked step through the whole height of its open subtree, a listing draws a strip at the row's left edge, and a grid draws a line under the caption; nothing fills behind a row or a tile, so names and pictures stay on the dock's own ground. Icons keep their own colours, except for the park a rola-tree wears: it is drawn in the colour the tree's own id names, in the badge column at a tree row's right and on the folder's corner in a listing. The colour layer is written after the layout pass, and a row whose place is not answered yet keeps the lines already drawn, so a resize does not clear the stripe for a frame.

The Rorolala plugin registers the first rule. It marks a rola-tree with the hue of the hash of the id in its `.rola-tree` mark, so the colour travels with the directory and a copy of one tree is the same colour.

### 13. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`hides`] Give each hide rule shown, gray and hidden states

Each hide rule now has three states rather than two. Shown leaves its entries as they are, Gray keeps them in the listing at 55% opacity, and Hidden leaves them out; a click on the rule cycles shown, gray, hidden. The popup lists the rules as Dot Directories, Dot Files, Windows Hidden Files, Git Ignored Files and Rola Ignored Files, and its eye and more button are one run at the toolbar's right, separated from the link by a 1 px rule. The eye shows the entries a hiding rule leaves out as gray without changing the rule's state, and a rule in the gray state fades its rows in the file tree without taking them out.

### 14. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`icons`] Explain every file badge on hover

Every badge a file wears now says what it means when the pointer rests on it. A picture with no words of its own reads its phrase without an argument, so an icon only mark can explain itself. The tree's own state, its status and its staging badges take a sentence of their own rather than repeating the word of the column beside them: a new or modified entry says what tracking it would record, a staged badge says how much of the content is staged, a tree badge says the directory is one object, and a wrong change says it has to be dealt with. The lock, standing and merge badges already had full sentences.

### 15. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`rorolala-vcs`] Offer a tree as a kind of folder a listing can make

A folder tree's menu and a directory's menu now offer a tree beside the plain folder. The file system still makes and names the directory; Rorolala VCS then makes it a tree through `rola tree init`, and the row is read again for the mark. The item wears the park picture the tree already wears, and a new one is called `New Tree` until it is named.

### 16. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`title`] Name a directory and its address relative to the base

A directory dock inside the tree's base is named by its part under that base, so a tab reads `art` or `art/shots` rather than the whole path, and its address bar starts at `.` for the base and adds one step for each directory under it. The detail a tab and a window title show on hover is still the full path, a directory outside the base keeps its full path, and a logical place keeps its address.

### 17. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Choose several entries in the file tree

The file tree now supports the same choice as a directory listing: a plain press chooses one row, Ctrl toggles one, Shift takes a visible range, and Ctrl+A chooses every row on screen. A modified press on a directory changes the choice without navigating, while a plain press still opens it. Copy, cut, delete, drag and the context menu act on the whole choice, and a tree read again keeps its choice by path. A press on a step already in the choice keeps the whole of it while the press may become a drag; a press that becomes a click still chooses that step alone.

### 18. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw a tree's levels as guides and its status on its row

A row at level n draws n vertical lines in its indent, one at the middle of each step, so a level reads as one line down the tree. The lines stand behind the row's header and take no press. A resize posts the refresh once and shows or hides the lines rather than rebuilding the row's children, so a tree being resized no longer ends with a null reference inside the grid's arrange.

A tree's own row wears the mark its status names rather than the one the paths under it would add up to: a green plus for something new and a yellow edit note for something changed, read from the tree's status.

### 19. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Give the folder tree the listing's delete, rename and new-folder keys

The Folder Tree now answers `Delete` and `Shift+Delete` over its chosen steps, `F2` to rename the one chosen step, and `Ctrl+Shift+N` to make a directory in the chosen directory, or in the base when none is chosen. While a name is being typed, the tree leaves `Ctrl`, `Alt` and its own keys to the box, and `Escape` cancels the edit.

### 20. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Force a track from the Version Graph with Shift (#7)

The TRACK button under the Version Graph turns red while Shift is held. A press then records the chosen changes with `rola track --force`, and a question names the files whose changes a plain track refuses before anything is written. Without Shift the button records the changes as before.

### 21. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Manage a tree's staging area and description in a Tree dock

The Tree dock shows one tree the browser points at, named by the tree in its tab. The description of the next version fills the five lines at the top, on the look's darker ground and over a splitter line. The staged tree and the work's changes fill the rest in two equal parts, one above the other, or side by side once the dock is wider than 320 pixels; each part is a collapsible tree with its own scrollbar, drawn as a region on the darker ground with the splitter for an edge. The open paths are a virtualized list of rows, so a directory with many files costs only the rows on screen. A bulk action names the tree or the directory rather than every path, so it is one run however many files the tree holds. The Staged and Changes areas each carry a checkbox that stages or unstages the whole of them, and each path carries a checkbox that stages or unstages that path. A path's letter says what changed: `A` for new, `M` for modified, `m` for a metadata change, `D` for deleted, `R` for renamed, `T` for a change of kind, and `C` for a conflict. A changed path's context menu offers putting it back to the version the tree records, which also recreates a path the work has deleted, and showing it in the listing. A directory chosen after a file is the tree the dock shows, so a tree with nothing in it can still be chosen and read.

The description is written to `.rola-tree/description` as it is typed, with no save button. The dock records nothing: the Version Graph's TRACK button records the tree, and the Overview says how the work stands.

### 22. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Mark a Version Graph node whose content is stored here

A node in the Version Graph whose content is entirely stored here wears a green check in its top right corner, so a reader can see which versions can be retracked without a Vault. The reading behind the graph answers the same question for every node in one lookup, a variant that records a version is the one marked, and a tree is marked only when its structure and every file it names are here.

### 23. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Show owners and move ownership in the upstream view

The upstream view had an owner column but no owner badge, and its ownership item only said where a held entry was. Its rows now wear the same pencil and lock the work's own rows wear, the owner column is headed the way the work's is, and a right click over one row or many offers taking and giving up ownership as one batch. Those items run `rola layout req-ownership` and `rola layout giveup-ownership`, so ownership moves in the Vault without a version being made.

### 24. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`columns`] Show a tree's status and staging in a directory listing

Inside a rola-tree, the Directories dock shows Status and Staged columns in place of Upstream, Standing and Owner. Status says whether a path is new, changed or a wrong change, and Staged says whether all of it, some of it or none of it is staged. Each answer is also worn on the path's icon: a plus for new, an edit note for changed, a red priority mark for a wrong change, and a full, half or empty circle for the three staging states. The column widths are written after the layout pass, so resizing a window no longer changes the definitions the arrange is walking. A tree's status is read once per listing through `TreeReadings`, off the window's thread, rather than once per row.

### 25. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`fetch`] Fetch the Vault's Layout from a loop and show its state under the Overview

The desktop no longer fetches the Vault's Layout as a side effect of a sync, a record switch or a retrack. Those changes mark the copy behind, and the plugin's own loop fetches it once a minute, without a command card and without a failure in the window. A successful fetch refreshes the readings and everything the mark asked to read; a failed one only changes the state the status bar shows. The Overview ends in a 35 px bar under a 1 px rule, with a lamp that is yellow while a fetch is going, green after it brought the copy over and red after it could not, then the tracked Vault's name in capitals and bold and the address it answers at.

### 26. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Focus the chosen file's node with F in the Version Graph

In the Version Graph, `F` now does what a press on the chosen file's node does. While the drawing stands on one file's local chain, with the other nodes faded, the key brings that node to the middle and enlarges a drawing that reads small. A changed file's node is its draft, which is looked for over the whole drawing before the variant card its local entry hangs under, so a file in a modified state is focused on the modification. With nothing chosen there is no one node, and `F` frames the whole drawing as before.

### 27. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Follow a rola-tree's history in the Version Graph

The Version Graph treats a rola-tree as one versioned entry. Choosing the tree's directory, or any file inside it, centres the graph on the tree's own chain rather than on a path the Layout does not name. Choosing a version's local entry pill opens the tree's parent and selects the tree directory, so the graph and the listing agree on the object being read. The same message field and TRACK button under the graph record the tree when its directory or anything under it is chosen.

A tree's unrecorded work is drawn as a draft above its chain, including changes that are only in the tree's staging area and a staged description with no changed path. A tree whose own Layout entry is a wrong change has nothing to record when nothing is staged and no file has changed, so it draws no draft; being wrong stays with the tree's badge and status, and a draft of an actually changed tree still carries the wrong mark. The graph reads the tree's status across the C ABI, and a focus on the Workspace root is accepted as the root tree's entry.

### 28. [`app`] [`RorolalaDesktop`] [`preview`] Generate file previews in the background

A file browser's grid now shows a file's own preview where one can be made, and keeps the type icon where one cannot. The host asks its system source first and the plugins' renderers after it, keeps answers by path, write time and size, cancels a tile's request when the tile leaves the window, and reports a batch on the progress stack. Windows uses the Shell thumbnailer on a dedicated STA thread; Linux reads thumbnails the desktop has already cached.

### 29. [`app`] [`RorolalaDesktop`] [`theme`] State the program's colours in one semantic palette

The look now publishes twelve semantic colours: disabled, modify, warning, error, fail, success, allow, disallow, force and three status colours, each stated apart for the light and dark variants. Each is a field in `theme.json` and a row in the look's preferences, so the light and dark answers are chosen rather than copied into a plugin. The Rorolala VCS plugin's own four colour settings are gone, and its states read the look's set instead: new work is success, a change is modify, a wrong change is fail, a move is the first status colour, a suspected move is the second, a merge is the third, a lock this account holds is allow and one another holds is disallow, and a forced run is force. The same answers reach the list dots, tile badges, the Overview's fills, the merge badge and the standing arrows. A settled colour also asks the open listings and tree to draw their marks again, since a badge is built from a colour value rather than a resource and would otherwise keep the colour it was made with.

A tagged badge's ground is the look's dark role, read inside the badge's dark scope, so the park on a tree's folder and every other tagged badge take the dark the palette in force names while staying dark on the light look.

### 30. [`app`] [`RorolalaDesktop`] [`window`] Name the program and workspace in the title row

The main window's title row carries the wordmark `Rorolala`, a 1 px rule and the name of the directory the program was started in, trimmed with an ellipsis at 280 pixels. A window of one dock shows that dock's title centred over the window rather than in the row: the row is inset by the frame's buttons on one side and the menu on the other, so a title laid out in it would be off the window's centre. The title is the dock's, and it follows the dock when it is renamed. The dock is dragged back to the main window by a hand beside the menu, with a tooltip, rather than by the title, which is now only a title. Under the macOS frame the menu keeps the right end and the hand sits just inside it. The row is 32 pixels high.

### 31. [`app`] [`RorolalaDesktop`] [`windows`] Own and restore floating dock windows

A dock pulled into a window of its own is now owned by the main window. Closing the main window closes its children, minimizing it minimizes them with it, and restoring it gives each child back the state it had. The layout file is version 3 and records each floating window's dock, ordinal, own state, bounds and maximized state; version 2 files still load, with no floating windows. A window restored off screen is moved back onto the primary work area.

### 32. [`app`] [`RorolalaDesktopHost`] Report a Desktop run that ends with a crash

`rola desktop` now starts a host beside the Desktop rather than the Desktop itself. The host forwards the line that says the window is up, keeps the Desktop's error stream, and when the run ends with a non-zero code writes the report to a log and opens a window that shows it. A Desktop run that throws also writes the exception's stack to that stream, so the stack survives the window that wrote it. A start that found the Desktop already running, exit code 174, is passed through without a report.

### 33. [`librorolala`] [`ffi`] Read Layouts, configuration, storage and tree marks across the C ABI

The C ABI gains the reads a Desktop window needs without starting the command line beside it. `rola_layouts_json` answers the Layout a place holds, and `rola_layout_entries_json` answers what one Layout's entries hold, naming the working Layout, a Vault's own or the copy a fetch left; a failure is a `RolaLayoutError` that tells "no Workspace" from "nothing fetched" and "no such name". `rola_workspace_config_json` lists the Vaults a Workspace knows and which it reaches for, and `rola_vault_config_json` says what a Vault is and who administers it. `rola_is_tree` asks the cheap question a listing asks of every directory, and `rola_tree_mark_json` carries a tree's id and the description staged for its next version.

The rest of the read surface is filled in beside them: `parse_rola_vault_address` gives the handle the `vault_address_read_*` accessors read, `rola_vcsindex_object_json`, `rola_vcsindex_list_json` and `rola_vcsindex_rootver` read an index as the command's `--json` writes it, `rola_hash_list_len` and `read_rola_hash_list_by_index` make the inverse index's answers readable, `rola_chunking_policies_json` lists the policies the build carries, and `rola_storage_objects_json`, `rola_storage_manifests_json` and `rola_storage_extract` read a store, the last writing the content to a path the caller names. Each answer is the JSON the command's `--json` writes, so a caller parses one document whichever side answered it.

### 34. [`librorolala`] [`tree`] Read a tree's entries and status as JSON across the C ABI

`rola_tree_entries_json` takes a tree structure's bytes as hex and answers with its entries as JSON: each entry's path, kind, mode, storage key and link target. `rola_tree_status_json` takes a directory and answers with the tree's status as JSON: what its staging area holds beside the recorded version, what the work changed without being staged, what the work holds and the staging area does not, what a merge left in conflict and whether the tree is a wrong change. A caller that cannot decode `.rola-tree` hands the bytes or the directory over instead of keeping a second copy of the format. Text that is not hex or bytes that are not a structure answer as `null`, and a directory with no tree or no readable status answers as `null`, so an answer is always JSON. The strings are freed with `free_string`.

### 35. [`modules`] [`rola-sharp`] Read Layouts, configuration, tree marks and identities from C#

`RolaSharp` gains the wrapper classes the Desktop's reads need: `RolaLayouts` and `RolaLayoutEntries` for the Layout a place holds and what its entries say, `RolaWorkspaceConfig` for the Vaults a Workspace knows, `RolaTreeMark` for a tree's id and staged description, `RolaVault`, `RolaAccount`, `RolaAccounts`, `RolaMember`, `RolaMembers` and `RolaKeyLocateRule` for the identities a key scope finds, and `RolaPaths` for the names the two programs share. A reading of entries carries the state a place needs: a copy that was never fetched is told apart from a name that is wrong. Every class parses the same JSON the command line writes, so a panel reads one document whichever side answered it.

### 36. [`modules`] [`tree`] Read a directory as one version, with staging, baselines and a three-way merge

The new `rorolala-tree` crate holds what a tree is: a canonically ordered structure object built from paths, kinds, modes and content keys, with its own binary format and strict decoding. It stages work in a `.rola-tree/staging` store, keeps a baseline structure and a fingerprint cache beside it, reads status by comparing the recorded version, the staged structure and the work, and merges two structures over their shared version path by path; a path both sides changed differently becomes a conflict copy.

`TreeRules` loads the Workspace's ignore rules and the tree's own `.rolaignore` files, and the rules file itself stays tracked work.

## Refactor

### 1. **\[BREAKING!\]** [`app`] [`git-rola`] Speak git's language instead of the program's own

`git-rola` now answers the way a git command does, so `git rola <command>` differs from `git
<command>` only in its subject. Failures are git's: `fatal:` and `error:` with the prefixes and
statuses that go with them, so an unknown command, a pathspec that matched nothing and a material
that could not be put back end with 1, a command that cannot be made with 128, and a line the
program cannot read with 129. `-h` inside a command is that command's usage with 129, `--help` as
its first word is the same usage with 0, `--` ends the flags, and a bare run prints the usage with

1. The language is gettext's: `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG`, with `C` untranslated.
   A pager is chosen the way git chooses one, through `pager.rola` and `git var GIT_PAGER`, and both
   streams are written through it. `check` writes paths with git's quoting and `core.quotePath`, and
   `restore` reads pathspec wildcards under the four `GIT_*_PATHSPECS` variables. `help` and `version`
   are commands of their own.

Callers that named the program's own flags must stop: `--lang`/`-l`, `ROLA_LANG`, `APP_LANG`,
`--json`, `--renderer`, `-q`/`--quiet`, `-C`/`--confirm` and `-V`/`--verbose` are gone, and the
language comes from the environment alone. A script that read the `git-rola: ` prefix must read
git's prefixes instead, one that relied on an unknown command ending with 129 now sees 1, and one
that relied on a bare `restore` ending with 129 now sees 128.

### 2. **\[BREAKING!\]** [`app`] [`rola`] [`bring`] Rename the checkin command to bring

`checkin` reads as a commit: an author signs their own work in. `bring` reads as carrying material into the workspace being worked in, which is what the command does: it takes the content the Vault holds and puts it in the Layout being worked in. The command is now `rola bring`, and every name built on it follows: the variant mode, the help, completion and descriptions, the failures `error_bring_*`, the result summary, the exit codes 240 and 241 (`EC_ERR_BRING` and `EC_ERR_BRING_ARGUMENT`), and the `exit_codes.bring` keys. The numbers 240 and 241 do not move. No `checkin` name, alias or key remains in the program, so a script or a caller that still runs `rola checkin` has to run `rola bring`. The Chinese for the command and the operation is `带入`.

### 3. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`menus`] Reorganise every context menu into categories

Every menu opened on a file, a folder, a logical place, a dock's tab, a version graph card or a tree row now says what it offers at a path of keys rather than as one flat list. The first key is the category, the last is the entry, and the renderer the host and the plugins share folds a category of one entry into one line: `Cut File` rather than a submenu holding one item. Entries of one category from different plugins merge by key, so the File System opens `Copy` and the Version Graph adds its hashes under it, while a plugin that states its own root keeps a category of its own.

The ownership commands are four words now, `Claim`, `Give up`, `Force claim` and `Force give up`, offered on files and directories alike, with the forced pair still shown while Shift is held. The Version Graph, the Tree Panel and a place's own menu use the same renderer, and the File System's folder tree and directory listing build their menus through it, so the same category reads the same way wherever it appears.

A category wears a picture of its own as well: the action it holds when it holds one, and a plus for new things and three beads for a menu of views. An entry with no picture of its own borrows the category's, so a folded line is never the one markless row in a menu.

The words a press lands on, which a row's menu could copy, are one of the copy category's entries now, `Selected text` with the words themselves after it, beside the entry and its path, rather than a line above the whole menu.

Restoring and revealing are worded as the category's continuation rather than as entries of their own: `to baseline content`, `to staged content`, `in file manager`, `in list`, so a category and its entry read as one phrase when the category has one entry and as a submenu of phrases when it has more.

A plugin built against the previous contract is not loaded against this one: `ContextMenuItem` carries `Keys` instead of `LabelKey`, the two records gained an `Enabled` question, and a registry refuses an entry whose whole path is already offered in its context. The contract assembly is raised to 0.15.0.

Translation keys under `menu.entry.` are shared: a plugin may state a category another plugin opened, or use a leaf another one stated, and the i18n gate reads the paths written in the C# sources and accepts a key any plugin's file states. A key nothing states reads as its own last part with the underscores turned into spaces.

### 4. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Rename the desktop plugin's check-in flow to bring

The Desktop plugin's plan-and-run flow, its command wrapper, the Version menu item and the progress card now say bring. The place's strings read `Bring in` and `带入`, the menu key is `menu.entry.bring`, the progress channel is `rorolala_vcs.progress.bring` and wears the download mark, and the flow's types are `BringFlow`, `BringPlan`, `BringStep` and `BringBlocker`. The plugin runs `rola bring`, so a program that does not state that command cannot serve it.

### 5. **\[BREAKING!\]** [`modules`] [`define-format`] Record a material's kind in rola.lock

A material line now ends with `file` or `tree`, so a reader knows what the content is placed as without reading the store. The format version is 2. A lock written as version 1 is refused whole, and `git rola update` writes a new one from `rola.toml` and the Vaults it names.

### 6. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw a file tree row as a three-column grid

A file tree row is a three-column grid rather than a dock panel: the name gives way with an ellipsis, the badges keep their width at the row's right, and the row stretches to the tree's width at any panel width. The badges are drawn at twenty pixels, while the entry icon stays at sixteen.

### 7. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Draw the Version Graph in the look's own hues

The graph's grid is laid in the splitter rather than in the accent, a hover and an endpoint take the primary, and each side has a hue of its own while the accent is left to a drag in flight. The type is smaller, a card's radius is 8 rather than 12, and a creator's name is read in the second ink rather than in a tint of its own.

### 8. [`app`] [`RorolalaDesktop`] [`progress`] Show progress in a host-level stack

Progress is now the host's rather than the Rorolala plugin's. `IPluginHost.Progress` begins a run that every open window draws in a stack under its title row, and the plugin's commands use it without knowing which window is in front. The Overview no longer draws a panel of its own, and a run begun from any dock appears in the same stack.

### 9. [`app`] [`RorolalaDesktop`] [`theme`] Restate the look and dock chrome

The ground, the panel and the middle step are moved apart, and the selection wash is lowered so that it is a statement about an entry rather than a surface of its own. A row is 28 pixels and the chrome 32, a field is filled as a well, the strip of a single dock is read as a title, and the active dock is marked by its selected tab rather than by a ring. A crossing of two seams is a hit area only.

The docks' rows, bands, radii and empty states are set at the look's new steps. Code spans take the primary, a pill's letters take the front ink and its edge a third of the state's hue, and notes and ignored paths take the second step of the ink.

# 0.2.0 (2026-11-04)

## Feature

### 1. **\[BREAKING!\]** [`app`] [`rola`] [`layout`] Remove an entry from a Vault's Layout, by the account that holds it

`rola layout path remove <PATH> --layout truth@VAULT` drops the entry the path names from the
Vault's own Layout, and the path with it. Only the account that holds the entry, or one that
administrates the Vault, may remove it: another account's refusal names the holder, and an entry
nobody holds is an administrator's to remove. The local form is unchanged, `rola layout path
remove <PATH>` still only unbinds the path, leaving the entry the work's.

The write is the Vault's own: a new daemon action, `remove-remote-path` (id 19), carries the path
and the Vault answers with what became of it, so an offline run is refused rather than answered
locally, and what the Vault agreed to is written into the fetched copy as well, a reading command
sees the entry gone without a fetch of its own. What the entry's version names stays in the store,
and the version and the objects under it stay in the index: what is removed is the file as a thing
the Vault holds.

The desktop's upstream view follows: a row of a fetched copy the acting account holds is removable
with the browser's own `Delete` gesture and its delete menu item, which ask before removing as
every delete does. What the run came to is read back from the copy the run wrote rather than taken
from its status, so a removal that did not happen says so. An entry another account holds is not
offered there, since only its holder is known to the place: removing what an administrator does not
hold is the command line's.

Breaking: a Vault's Layout could not lose an entry before, and now can. An entry that is removed
there is no longer named upstream, so the next `rola sync` reads the work's own record of it as a
file the Vault does not hold and submits it again under the path the work tracks it at, unless the
work lets go of it too.

### 2. **\[BREAKING!\]** [`app`] [`rola`] [`retrack`] Record a version, or another entry, for a file

`rola retrack` now takes what the path is to record as its second word: `rola retrack <PATH> [TARGET]`.
The `--until` flag is gone, and so is the `--change-upstream` flag a earlier draft of this version
had: both are what `TARGET` says. One version back is what naming no target does.

A version target moves the entry's pointer as `--until` did: `~N` N versions back, `N` the version
numbered N, or a version's hash, a hash off the way back is a jump, and a jump is what a retrack
makes unless it is asked not to. `--only-index` leaves the file alone. A step count is a word, so it
is written `~N` rather than `-1`, which the command line reads as a flag; a run that writes one
anyway is told the spelling that reads. A Vault's name is no longer a target: what a target names is
a version, a `Uuid`, or a path of the Vault's own Layout.

An entry target (a `Uuid`, or a path of the Vault's own Layout) records that entry for the path in
place of the one it recorded, dropping that entry. What it holds is read from the fetched copy of
the Vault's Layout, or from this Layout when the `Uuid` is one it holds at no path; the entry must
hold no path of its own and must record a version. What happens to the file follows how the two
versions stand: the same version, or one the path's version is ahead of, is a change of identity
only and keeps the file as it is; a version behind it has that version's content written over the
file, since what decides whether a file may be written is the file's own state and not the flag,
changes that were never recorded are what `--force` discards, and `--only-index` records the entry
and leaves the file alone. Two chains are a jump, which a run makes unless `--deny-jump` refuses it,
the flag the version target's jump is refused with as well. `--fork` still records a fresh `Uuid`
with what the path records now, and cannot be given with a target.

What the command answers with is one shape whatever the target was: the path, the version it records,
and whether what it records changed. A run that recorded an entry also answers with the two `Uuid`s
and whether the entry was forked. The desktop's retrack passes the file and the target as its two
words and asks for no jump either way: a version the work's chain does not hold is a jump the command
makes, so the plugin no longer tells it apart.

### 3. **\[BREAKING!\]** [`app`] [`rola`] [`sync`] Submit a new file under the path the work tracks it at

A `Uuid` only the Workspace holds no longer reaches the Vault under `@/new/`: the Vault's
Layout names it at the path the work tracks it at, so `art/hero.psd` is an entry of the Vault's
Layout called `art/hero.psd` rather than `@/new/art/hero.psd`. A first submission reads where the
work keeps the file instead of in a staging tree of the Vault's, and the two trees line up from the
first sync.

Because the name is now the work's own path, a path the Vault's Layout already names is told apart
the way it was: the parent, the stem, the `Uuid` in short form and the extension,
`art/hero@1a2b3c4.psd`, with the short form growing a character at a time and the whole `Uuid` last.
The Vault side accepts any path a remote Layout may name, so no prefix is required of a creation.

What an older version submitted under `@/new/` is unchanged: such an entry is still read, moved and
deprecated as before, and a path under the marker is still a name a new entry may be made under.
There is no migration, a layout that holds both spellings is what one built across the change
looks like, and `layout path move` is what takes an old entry out of the marker.

### 4. **\[BREAKING!\]** [`modules`] [`daemon`] [`move-remote-path`] Move a path in a Vault's Layout without holding the entry

Moving a path in the Vault's Layout, locating an entry out of `@/new/`, deprecating one under
`@/removed/`, renaming or regrouping one anywhere, no longer requires the account that asks to
hold the entry, or to administer the Vault. A move changes where an entry is rather than who holds
it, so any account the Vault lets write its Layout may make one. `rola layout path move` therefore
no longer renders a refusal for an entry another account holds, and `rola req-ownership` /
`giveup-ownership` are about content writes rather than about moves.

The desktop's upstream view follows: every row of a fetched copy is renamable, and a folder is no
longer offered only when all of its entries are the acting account's.

`rola layout path move` still refuses a path that names nothing, a path that is already taken, and
a path a remote Layout may not name. Two moves racing are answered by the Layout's log rather than
by a holder check, the last write is the path the entry has, which is what a move always left
behind; what a caller that read a path and then moves it finds taken is answered as taken rather
than overwritten.

### 5. [`app`] [`rola`] [`inv-idx`] List the variants and versions the inverse index holds

`rola inv-idx list` lists what the records name: a variant is a row with its key, the version it is
based on, the variant that version fixes, the variant it merges in, and the content, creator and
message it names; a version is a row with its key, the variant it fixes, its number and whether it is
the root. The rows are the variants and then the versions, each in key order. `--kind
variant|version|all` keeps one kind, `--limit` stops the listing, and a kind this build does not know
is refused with exit code 134. A root is drawn with `is_root` and no number, since it is numbered
before the first.

`--json` writes the rows under `objects` with the same field names, and `--format` draws each row
through a template; the default is the kind and the key, a row a line. The listing is read-only: the
records are used when they describe the index, and the objects are read instead when they do not, so
a stale index is listed rather than rebuilt.

`rola inv-idx rebuild` now reads only the objects written since the last build instead of every
object, and its `--json` report says what it had to do: `mode` is `fresh`, `incremental` or `full`,
with `objects_read` and `versions_numbered` beside the counts it already had.

### 6. [`app`] [`rola`] [`layout`] Change or renew the Uuid a Layout path names

`rola layout path change-uuid <PATH> <UUID>` makes a path name another entry: the entry the path named
is dropped and the one given takes its place, holding the data the Layout already held for it. The
`Uuid` has to be one the Layout holds at no path, since an entry is at one path, another path naming
it is refused, and `rola layout path remove` is what lets it go first.

`rola layout path new-uuid <PATH>` drops the entry the path names and makes it again under a new
`Uuid`, holding what it held, so an entry can start over without the history it was recorded with
being touched.

Neither reaches beyond the Layout: the version index, the stores and the working tree know nothing of
a Layout's paths. A fetched copy of a Vault's Layout is refused as every Layout-writing command
refuses it, by the read-only name `truth@VAULT`. The Layout's own batch writes grow what the two
need: an entry can be removed in the same batch that binds its path to another, which is one write
and no moment where the path names nothing.

### 7. [`app`] [`rola-daemon-gui`] [`windows`] Give the Windows daemon window the dark theme of Windows 10 and later

`rola-daemon-gui.exe` now draws in the dark application theme of Windows 10 1809
and later. The title bar, the dialog ground, the buttons, edits, lists and the tab
strip all follow the desktop's theme, and a change of that theme is followed
while the window is open.

Dark is used only when the machine answers for itself. A build older than 1809,
high contrast, a theme value that cannot be read, or a uxtheme that does not
export the dark-mode entry points leaves the window light, and no state is half
dark. The tab strip is painted by the window after the control draws itself,
because the control's dark theme leaves the unselected tabs light.

### 8. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Draw the desktop Version Graph as the work's variant graph

The Version Graph dock now draws what the variant graph module reads: a card per variant, a lane per
file and a column per version depth, with the merges, the drafts and the entries laid beside them.
The old drawing was one file's chain, on a vertical version axis, made from the retired version-graph
reading; it is replaced rather than kept beside the new one, and the dock keeps its name and its
place in a saved layout.

A card is two rows: a description row with the creator's name, the message and the version number,
and a row of pills under it naming the variant's hash and the entries that point at it. The
creator's name is written in its own colour, not in a pill of its own, so the row of pills beneath it
is the only pill row on the card. The work's own
entries wear the look's accent and a Vault's the primary, and the chain of the entry being read is
outlined in the accent. The local pill of a file the user has chosen is drawn in the look's ink
instead, so the files a reading stands on are told from the rest of the work; choosing several marks
each of their pills. The entry at a chosen file's path on another side is the record that file tracks,
and its pill is drawn in the accent in both its border and its words. The graph stands on
the files chosen in a directory listing, or on the whole work when none is chosen, and a Vault's
fetched copy stands on the same lanes as the work. A merge that was recorded is a plain edge; a merge
still waiting is the amber broken one, both leave and arrive at the points the chain's own edges
use, at a card's middle, rather than hanging off its top or bottom. An edge says what it is by its
colour, its arrow and the cards it joins, rather than by a label over it. A file the work says is changed but not tracked stands as a
draft card, in the accent when a track would continue its record, red when the change is based on an older
version, and a base version the index
does not hold is a broken node beside the card naming it.

Hovering a card's message, a pill or the creator's name fills a table in the graph's corner with what
that thing says (the whole hash, the Uuid, the path, the owner, the reason a state is worn) and the
switch beside it turns the table on and off. A value wider than its column ends in an ellipsis, and a
right-click on the thing copies the whole of it; a right-click on a variant's hash also offers
retracking the chosen file to that version and joining the variant into it, and a right-click on
another side's entry offers switching the chosen file's record to that entry's Uuid, either moving the
record alone or letting the content follow it, an edited file is asked about before its content is
written over. A right-click on the work's own entry offers forking its path into a new Uuid, holding
what it held, which is how a file stops following an entry it was following. Pressing a local entry's
pill asks the browser to show the file it names. A card and the hash pill under it name one variant
and offer one menu: copying its hashes, joining it, ending a merge, and retracking the chosen file to
its version. A right-click on the card still offers the retrack,
join, cancel-merge and delete-changes runs the old graph offered. A press on a card brings it to the
middle of the dock, enlarged to 130% when the drawing reads smaller than that and left at its scale
otherwise, and a press on the empty ground takes the choice away, the
listing's rows and the graph's chains both, while a drag across the ground moves the drawing. The
choice's emphasis goes with it, but the cards stay where they are until another file is chosen, so a
click that chose nothing does not replace the drawing with every variant of the work. The
scale and place ease into view rather than snapping, and the wheel likewise. The drawing stands on a
grid of twenty-unit squares. Hovering an edge draws it heavier in the accent and lifts its two ends
over the rest of the cards, and the version columns carry no ruler or labels of their own: the column
position and the card's number are the reading. The drag, the wheel and `F` still move and frame the
drawing, and only the cards and edges the viewport holds are drawn.

### 9. [`modules`] [`inverse-index`] Read the inverse index the other way, and rebuild it incrementally

The inverse index can now be read as a snapshot: every variant by its key with the version it is
based on, the variant it merges in, and the content, creator and message it names; every version by
its key with the variant it fixes and its number. What a walk asks of the records, which versions
fix a variant, which variants are based on a version, which merge one in, which were made of one
content, is answered from that inversion rather than by reading the records again per step.

A snapshot also cuts a window of the variant graph: `Snapshot::graph` takes a focus, how far back
towards the root and forward away from it to walk, whether to follow merges and branches, and a cap
on nodes. What it answers with is the variants, the versions, the base and join edges, the keys the
index does not hold, and a `frontier` on each node saying which way the window stopped short;
`Snapshot::expand` walks one step further from a node. A branch is walked whole rather than stopped at
its first variant: the same variant may be advanced under another Uuid, and the versions that other
record went on to make are what a reader is looking for when it finds a fork. A branch is not taken
from the root: every file's first variant is based on it, so its dependents are the other chains
rather than this one's history, and a chain a merge brought in does not seed branches either. Nothing
is read from the objects and nothing is fetched: a version or variant the index does not hold is named
as missing.

A rebuild is now incremental. The keys the records cover are compared with the keys the index lists,
and only the difference is read; the file is built afresh only when it cannot be added to, it is
absent, does not read, or covers an object the index no longer holds. Versions are numbered by
filling outwards from the versions already numbered, so a version whose base was not written yet is
numbered by a later rebuild when the link arrives. The report now says which of the three happened
(`fresh`, `incremental`, `full`), how many objects were read, and how many versions were numbered.
The file format is unchanged, so existing records stay valid and the first rebuild after this takes
them in incrementally; `Edge::Join` gains the `join_dependents` question the other roles already had.

### 10. [`modules`] [`status`] [`variant-graph`] Read the variant graph of a workspace as one JSON document

`rorolala-status` gains `locate_variant_graph_json`, which reads the variant graph around the entries
a request names and answers with one JSON document: the graph, the entries that name it, the merges
in progress and the texts. The window is the one the inverse index walks, a focus of entries, each a
side and a path, how far back, forward and into merges to look, and a cap, and every node carries a
`frontier` saying which way the window stopped short, so a drawing that reaches the edge asks again
from the node it reached. A side is `local` for the Layout being worked in, or the name of a Vault
whose copy was fetched. The records are rebuilt first when they do not describe the index, which is
derived data and never the network; a key the index does not hold is named as missing rather than
fetched.

The words of each creator and message the window's variants name are read from the index once each
and carried beside the graph, so a drawing does not ask for them node by node. Every entry whose
version the window holds is named with the side it is on, the version it records, the account that
holds it, and whether it was moved under the deprecated marker; a merge in progress names the variant
waiting, the entry it joins into and where its variant file lies.

The C ABI exposes the same reading as `locate_rola_variant_graph_json`, whose answer is an owned
string and whose failures are a `RolaVariantGraphError`, nothing to draw, which is no Workspace, no
Layout or no index, told apart from a request or an index that could not be read. `modules/rola-sharp`
gains `RolaVariantGraph`, which asks for a window with a `VariantGraphRequest` and reads the answer
into records, and `modules/workspace` gains `Workspace::readonly_layout_copies`, which names the
Layout copies a Workspace keeps, by the Vault and the Layout each was fetched under.

## Refactor

### 1. **\[BREAKING!\]** [`app`] [`rola`] [`layout`] Remove the `.rolayout` file format

The `.rolayout` file is gone: `rola layout shot` no longer writes a Layout down as one, `rola
layout import` no longer makes a Layout from one, and the library has no reader or writer for the
format. A Layout is kept as the log it is and reached through the Layout itself, so a copy of one
moment of it written to a file is a second thing to keep in step rather than a way to hand work
over.

A caller that wrote a `.rolayout` file to move work between machines has no command to replace it:
the work travels as the Vault's own Layout, fetched from the Vault, and a Workspace made from
nothing is bound to a Vault and checks the work in from it. A file already written is not read by
this version and nothing converts it.

### 2. **\[BREAKING!\]** [`modules`] [`workspace`] Keep one Layout per Workspace

A Workspace works in one Layout. There is no set of named Layouts and no pointer naming the one
checked out: the Layout is `./.rola/layout/`, made with the Workspace, and it is the only one a run
can address. A Vault keeps its one Layout as before.

The commands that managed the set are gone: `rola layout new`, `rola layout cp`, `rola layout rm`
and `rola layout force-switch` are commands the program does not have. `rola bind` is what puts a
fresh Workspace to work, it binds the Vault and points the Layout at it when the Layout tracks
nothing, and `rola layout set-track <VAULT>` and `rola layout un-track` change what it tracks
without taking a Layout's name. `rola layout ls` lists the one Layout under the label `main`, and
`--layout` accepts `main` or a fetched Vault's `truth@VAULT`.

A Workspace made by an older version keeps working: the next time it is opened, the Layout it
worked in is adopted as its one Layout, and any other Layouts it held are left where they were and
are no longer reachable. Emptying a Vault's Layout is no longer offered by a command.

The desktop's upstream view is unchanged in what it lists and how it moves a path: its `layouts`
domain now holds the one Layout, addressed as `rola@layouts/main`.

# 0.1.3 (2026-11-01)

## Bugfix

### 1. [`app`] [`rola`] [`pager`] Never page a run that is not talking to a terminal

A run whose output or input is not a terminal now reaches no pager at all, whether or not it asked
for `--no-pager`. The pager already refused to start when its own stream was not a terminal, but
`ResNoPager` now says the same thing up front: a run read through a pipe is another program reading,
and a run whose input nobody types at would wait for a key forever. That is the difference between
an agent driving the command line and one that hangs on it.

`--no-pager` still works, and a run in a terminal pages as it did before.

### 2. [`app`] [`ROLALauncher`] Wait for the Desktop window before leaving the launcher

Opening a Workspace no longer closes the launcher as soon as the Desktop program is started. The
chosen card turns a mark and the rest of the window, the other cards, the buttons and the language
menu, is put out of reach while `rola desktop --ready` is waited for, and the launcher closes only
once the window has said it is up, so the two programs read as one. A launcher that is waiting also
refuses to leave: Escape and its own close button do nothing until the wait is over, which keeps the
start it made from being a process nobody is waiting on.

A start that ends before its window opens is reported with its exit code, and one that has said
nothing after thirty seconds is reported as a timeout. The launcher then comes back rather than
ending a start that may still arrive, and the Desktop process is left going, because a process
ended for being slow is a window lost. A start that found the Desktop program already running,
exit code 174, is answered as a window, since the run that was already up was asked to come
forward.

### 3. [`app`] [`RorolalaDesktop`] [`plugins`] Fix renaming a row in the desktop's upstream view

Renaming a folder in the upstream view (a place the Rorolala plugin answers for, `rola@…`) now renames the work's
paths. A folder that the copy of the Vault's Layout names is the work's, however long ago this side suggested it, so the
rename moves its entries to the new prefix instead of rewriting a suggestion and leaving the work where it was; the
empty folder at the new name, which was the suggestion left behind, no longer appears. A suggestion the copy has used
up is let go of rather than kept hidden, so a path the work has finished with does not bring one back, and a suggestion
the copy does not name is still moved by rewriting it.

The row a new folder makes is named the moment it is drawn. The hand-off is claimed by the listing built after the
place is read again, from the entries that have the folder in them, rather than by the view that asked for it, whose
rows are from before the making, and only by a view the user can see, so two docks over one place put the box in the
one on screen and not in a dock behind a tab.

A name being typed is no longer taken out from under the user: a read that lands while the box is up is drawn after
the edit rather than through it, the dock's own keys answer nothing while a row is an edit, and the name is put back
where the box was when the edit ends, a rename the place refuses therefore leaves the row showing the name it has
rather than a field nothing answers in. Removing a row from a place asks first unless Shift says not to, and the menu
on a row a place lets this side edit offers naming and removing it, so neither depends on a key.

The same hand-off is what names a new directory in the file system's own listing again: it too was being claimed by
the view that asked for it, which is not the view its row is drawn in.

### 4. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Squeeze the directory dock's columns instead of cutting them off

The directory dock's table kept every column at the width it was given, so a dock narrowed
below the table's own width put the right-hand columns past its edge, scrollable to, at best,
and the list's horizontal scrollbar made sure the rows kept that width however narrow the dock
was. The table is now drawn at the width it has: its columns keep the widths they are wanted at
while there is room, and squeeze in proportion when there is not, so the whole table stays inside
the dock. The widths are worked out once for the table and written into the band of headings and
into every row alike, rather than each sheet working out a share of its own, so a column stands at
one place all the way down the table and the band's headings sit over the cells they name. The
horizontal scrollbar is taken off the list for the same reason: a list that can scroll sideways
measures its rows at the width they ask for, which is the width the squeeze would never reach.

### 5. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Fill the Overview's table to the dock rather than to its last row

The Overview's table stopped at its last row: the band and the rows were as tall as the rows came
to, and the rest of the dock under them was empty ground. The table now takes the whole of the
column the reading is drawn in, the band at its top and the rows filling the rest, and the rows
scroll inside the table when there are more of them than there is room for, rather than the whole
reading scrolling as one. What stands in the table's place when there is nothing to show is
unchanged.

### 6. [`utils`] [`cli-theme`] [`rendering`] Draw a three-dash Markdown rule as a rule

A message that marked a section break with `---` now draws a rule there, as Markdown says it should,
instead of printing the three dashes as ordinary text. The test that recognized one required more
than three dashes, so only `----` and longer were drawn; three is also the length a table's
separator row uses, but the table is taken before the rule is looked for, so the two do not meet.

A fenced code block still keeps its `---` as the text it is, and one or two dashes are still
ordinary text.

## Optimized

### 1. [`app`] [`ROLALauncher`] Open the launcher before reading what it shows

The launcher window is shown at once, holding a turning mark, and what it shows, the Workspaces
list, the account, how the machine draws a frame, and the welcome's lines, is read after it is up.
How a frame is drawn and what accounts exist are both answered by running the command line program,
and the window used to wait for those answers before it appeared. Now it appears first and is built
when the answers arrive, so that a launcher is something to look at while it finds out what to show.

A Workspaces file that cannot be read is an empty list rather than a window that refuses to open,
and a look or language change that arrives before the window has been read is held until the read
has drawn it.

### 2. [`app`] [`RorolalaDesktop`] Show the Desktop window before its plugins are assembled

The main window is now made and shown once the kernel's docks and menus, the look and the saved
layout are ready, and before the plugins are initialized. What is left of the host, the plugins and
the menus they register, the single-instance listener, the dock-state subscription and the layout
restore, and the report, runs afterwards, one step per turn of the window's thread, under a black
covering with a turning mark. The covering fades once the last step has returned, so the first frame
is the window rather than a half-made shell, and a slow plugin no longer holds the window back.

A step that throws is written to the log and the remaining steps go on: a plugin that will not start
is no longer a program that will not open. The menu bar is rebuilt once the plugins have registered,
a window opened again after the assembly has finished is made without a covering, and a
`rola desktop --ready` run is answered with one line on standard output as the window opens.

## Feature

### 1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`docking`] Show which dock the user is working in

The dock the user is working in is marked: a one-pixel ring in the look's primary is drawn around the whole of its area
, the strip its tab stands in and the view under it, over the docks rather than laid around one, so the ring takes no
room from what it outlines and cannot be pressed by mistake. The ring follows the work: a press anywhere in a dock, the
keyboard going into one, a tab being chosen and a dock being opened all name that dock as the one being worked in, a
window coming forward names the dock it holds, and a dock moved into another group or window keeps the mark. When the
dock that had it closes, the mark passes to the one beside it, the other tab of its group, or a dock still open in the
window, and is let go when the last one that had it is gone, so it is never left around a dock that is not there. The
mark is drawn from the primary the look publishes rather than from a colour read when it was made, so a primary the
user changes reaches it with nothing further.

A plugin reads the same answer: `IDockFocus` says which dock is being worked in, the dock's stable name and which
instance of it, and is raised as it moves. That is what a dock's own keys are meant to be read against as they are
folded into the focus rather than bound over the whole program; the folding itself is not in this change.

**Breaking:** the plugin contract is 0.14.0. It gained the focus a plugin reads, the reveal a view asks the browser
with, the name a dock may answer for itself, and the picture a dock may be drawn by, each described in its own entry.

### 2. [`app`] [`rola`] [`desktop`] Ask the Desktop window to say when it is up

`rola desktop --ready` asks the window to write one line on standard output, `rola-desktop-ready`,
once it is on the screen. It changes nothing else about the run: the command still waits for the
window to close and still ends with the window's own exit code, and a run that did not write the
flag keeps the silence it had. It is meant for a caller that starts the command and has no window of
its own to watch, the launcher, which otherwise has to guess when there is something to look at.

`--ready` asks for a window, and `--query-window-style` asks how one is drawn and opens none, so the
two are refused together: the refusal is `ErrorDesktopQueryWithReady`, printed with its help line,
and exit code 176. The flag is offered by completion.

### 3. [`app`] [`rola`] [`docs`] Read and search the built-in book from the command line

`rola docs <TEXT>` reads one article of the built-in book by its exact name and prints it as it
was written, through the program's own Markdown rendering. `rola docs --search <TEXT>...` searches
the book instead: the words are read as one query and an article is found when every term of it is
in it, the answer is drawn across the terminal the way `gh issue list` draws a listing, no
borders, the header bold and underlined, the article's name as wide as the names that matched, its
description in a fixed column, and the matched fragment filling the rest of the width, the matched
words red and bold, and a Latin query is also found as a prefix or a substring of a word, which
the book's build indexes every word for.

`--limit <N>` caps how many search answers are shown, twelve by default and only meaningful with
`--search`. A search that finds one article, or one a run limited to a single answer, is answered
with that article rather than the table. `--raw` prints the article as it was written, Markdown
markers and all, rather than drawing it, and a `--raw` run is never handed to a pager. A `--json`
run is answered with the same result as fields: an article is its `title`,
`description`, `keywords` and `content`, and a search is its `entries`, each with the article's
name, title, description, score and fragments, and each fragment with its field, its text and the
ranges that matched. The global `--no-pager` is honoured like it is everywhere else, and a run
that names neither an article nor a query is shown the command's help.

The book is found beside the program an export or an install puts it beside, or, for a run made
from a checkout, above the directory it was run in, under `build/`; a checkout that has not run
`cargo dev book` is told the book is missing rather than answered with nothing.

### 4. [`app`] [`RorolalaDesktop`] [`docking`] Mark a dock by its picture in the Window menu and in its tab

A dock now says what it is with a picture as well as a name. The item that opens it in the Window menu draws that
picture in its own header, after the check that says whether the dock is open, the base theme keeps an item's check and
its picture in one slot, so the picture would otherwise be drawn over the tick, and its word is set the way a menu's
other words are, so that its row is the height of every other item of the menu. The left of the dock's tab wears the
picture too, in the ink of whatever it is drawn in: a strip of tabs says what is in a window by shape before it is read,
and a menu that lists a program's docks beside a file manager's is one a picture makes a row of rather than a list of.

The docks that ship are drawn by the pinned Material Design set: the Plugin Manager is a puzzle piece, the Log is a
list of lines, the Preferences are a cog, Directories is a folder, the Folder Tree is a tree of nodes, the Overview is
a checklist whose last line is ticked, the Workspace is the work as a case, the Version Graph is the way a change comes
round again through one file, the Accounts are the person the work acts as, and the Terminal is a window with a prompt
in it. A dock that names no picture has none, and its tab is the tab it was before.

A tab's picture is drawn at a whole share of the size the set draws it at, so its strokes land on pixels rather than
between them, and the room the tab keeps for it is on the picture's left: the word follows the picture as closely as it
followed the tab's own edge before there was one. The word in a tab is set at the weight the program's words are set at,
and the tab being read is not set heavier than the rest: the strip is a row of labels rather than of actions, and the one
being read is told apart by the ground it is drawn on.

A plugin says what its docks look like through the contract's newest field, a key into the icon library, the same
library a menu item's mark and an entry's badge are read from, so a registration carries a key and the picture travels
with the plugin that draws it.

### 5. [`app`] [`RorolalaDesktop`] [`docking`] Name a dock by the place it is looking at

A dock's tab now says where the dock is looking rather than only what kind of dock it is: a browser is one dock made
again for every place, so a strip of tabs all called "Directories" was a strip nobody could tell apart. What the tab
says is the real path of the place, the whole path of a directory, the whole address of a place a plugin answers for,
the drive where there is no name, and "This PC" where there is no path at all. The name is said again as the browser
steps, goes back or forward, is sent to an address, or has its base moved.

A name too long for the strip keeps its end and leaves its front out, since the last of a path is the place and its
first is only the drive it begins on; the whole of it is on the tab's tip and at the top of the tab's menu, and the
tab's width is capped besides, so one dock cannot take the strip from the docks beside it. A window that is one dock is
that dock: it is named by the same title, renamed with it as it goes, cuts it off at the front for the same reason, and
carries the whole place on its tip. The Window menu still names the kind, since its item asks for another dock of that
kind rather than for the one a tab holds.

The computer is a place a browser can be in, so it is named too, and a rule that runs a program is no longer asked
about it: browsing the drives with the Git plugin loaded used to fail where a repository was looked for from no path at
all. A dock says what it is called through the contract's newest answer, which can say both the name a tab carries and
the whole place it may be only part of.

### 6. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Copy a cell's words from a directory listing's menu

Right-clicking a cell of a directory listing now offers to copy the words shown in it, a name,
a size, a date, the owner a column says, as the first entry of the menu the row already had. The
words are written on the entry, so a menu opened over a row says which of its cells it would copy:
the size column copies the size, the owner column copies the owner. What is copied is the cell's
whole text rather than the part the column had room to show, and it works in both arrangements the
dock reads entries in, the rows and the tiles.

### 7. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Show a path from an Overview row in its folder, with the version graph following it

The path a change is read by in the Overview is now a way into the work: pressing the From or To cell of a row asks the
browser to show the place the path names. A path of the work's is joined to the Workspace root the reading was made over
and shown in the folder holding it, with the file chosen, the same choice a click makes, so the Version Graph follows
it and the row can be looked at, and confirmed, from where it is shown. A cell that names an address is shown as the
address it is, since only the plugin that answers one knows its shape, and a side of a row with no path on it is a cell
that does nothing, marked with the pointer only where there is somewhere to go.

The place is shown in the dock the user last worked in, the browser the Overview was read from, rather than a second
one made beside it; one that is not open is made, and showing it brings that dock's tab forward and puts the keyboard
in its listing. A file that is gone, or which a hide rule leaves out of the listing, is shown by its directory alone; a
path whose directory is not there either is said rather than stepped to, so the dock stays where the user left it. A
dock is told what to show with the same request it is opened with, so a browser opened onto a place and one shown a place
answer the same shape.

### 8. [`modules`] [`book-search`] Search the built-in book by word, with the matched fragments

A book written as Markdown with a YAML front matter block is now compiled into one searchable
file, and opened by a crate that answers a query with the articles it found, their descriptions,
and the fragments the query matched in them.

**The file.** `cargo dev book` (the `rorolala-dev-book-index` tool) walks `book/**/*.md` and writes
`build/docs/builtin.book`, one file holding the articles and the index over them. An article's name
is its path under `book/` with the extension taken off; its title, description and keywords come
from the front matter, and the title falls back to the first heading, then to the file name. Both
the article as written and its plain text are kept: the index is built from the plain text, and the
Markdown is there for a reader that draws it. The header carries a BLAKE3 digest of the body, so a
file cut short or written by a format this build does not know is refused rather than searched.
`cargo dev export` and `cargo dev desktop` write the file themselves, and the Windows installer,
the Linux packages, the AppImage and the Unix archive all carry it beside the programs, under
`docs/`, where `BookSearch::locate` walks up to it from `bin/rola` and from `bin/desktop/…` alike.

**The search.** Text separated by spaces is cut into lowercased words; Chinese-style text, Han,
kana, hangul, is cut into every character and every adjacent pair, so a one-character query finds
its line and a longer query asks for its phrase. An article is a hit only when every term of the
query is in it, in any of its five fields (name, title, description, keywords, content) and the
hits are ranked by BM25 with a title match worth more than a body match and the name breaking a
tie, so the same query over the same book answers in the same order. Each hit is one short
fragment, cut from the field that matched with `...` where it was cut, and the fragment's ranges
count characters rather than bytes and are already merged where two ranges overlapped.

**The fragments.** The build also cuts every word of a spaced script into runs of two and three
characters and writes them as a second index, so a query that is a prefix or a substring of a word,
`inst` or `stall` of `install`, finds the word without the book being read. A term found whole
ranks above one found through its fragments, and a fragment candidate is checked against the
article's own words before the article is answered, so fragments that landed in two different words
are not answered as one. The file is larger for it; the search is not.

**The surfaces.** The crate is re-exported as `librorolala::book_search`. The C ABI exposes a book
handle opened from a path or located beside the programs, a search that answers with a hit list,
and accessors for a hit's name, title, description, score and fragments; every handle and every
string is released with its `free_*`, and `tests/ffi-c/ffi-book` checks the nesting as a C11
program. `modules/rola-sharp` gains `RolaBookSearch`, whose `BookSnippet` splits its text into
ordinary and matched runs, so a renderer draws the highlight without converting the ranges itself.

### 9. [`utils`] [`cli-theme`] [`rendering`] Lay out a Markdown document for reading

`TextRendering::render_document` draws a document rather than a line: a heading is set in two
columns from the left with its `#` marker kept and its title bold on the terminal's reverse-video
ground, one blank line above and below; prose is set in four columns and wrapped at eighty-six
columns of content; a quotation keeps its `|` gutter on every wrapped line; and a table is set in
with the prose, a long cell folding inside its column so the table fits the document instead of
running off the side. The `rola docs` reader draws articles through it, so a book page now reads as
a page rather than as the Markdown the index carries.

`trd!` and `TextRendering::render` still draw a line where it was written, so messages, status
lines and help keep the shape their callers chose.

### 10. [`utils`] [`cli-theme`] [`table`] A full-width listing table for the command line

The command-line theme now carries a `Table` for the listings a `gh issue list`-style table is made
of: columns with titles and rows of cells, drawn across the terminal instead of only as wide as
their content.

A column is as wide as it needs (`Column::auto`), exactly as wide as it is told
(`Column::fixed`), or filled with what the others leave (`Column::fill`), which is what makes a
table reach the terminal's right edge; every line is padded to that whole width. There are no
borders: the header is bold and underlined, the columns are separated by two spaces, and a cell's
`\n` starts another line of the same row. Widths are terminal columns rather than characters, so a
table of Chinese text lines up with one of Latin text, and words wrap inside their column rather
than pushing it out of shape.

A cell holds runs (`Cell`, `Run`, `RunStyle`), so a caller can draw part of one another way, the
red and bold a search puts on a matched word, without handing the table a colour language to
parse. `rola docs --search` is the first user: it draws the article's name in an auto column and
the matched fragments in a filled one.

### 11. [`utils`] [`cli-theme`] [`theme`] Choose the Pretty theme where the terminal can be detected

`ThemeChoice::auto_select` now answers `Pretty` on a terminal that names itself one of the modern
terminals, instead of leaving `Pretty` to an explicit `--theme-choice pretty`. The list is Windows
Terminal, Zed, WezTerm, kitty, Ghostty, iTerm, VS Code's terminal, Hyper, Alacritty and foot; it is
read from `WT_SESSION`, `ZED_TERM`, `TERM_PROGRAM` and the other variables those terminals set about
themselves. A listed terminal is trusted for its 24-bit color as well as its glyphs, so Windows
Terminal and Zed do not have to set `COLORTERM` to be recognized; `COLORTERM` and `TERM` are still
read for a terminal that names itself some other way.

A terminal carries no answer about its font, so this is an approximation: a terminal outside the
list gets `Simple`, and one whose font turns out to have no glyphs is still answerable with
`--theme-choice simple`. A run whose output is not a terminal still gets `Text`, and an explicit
`--theme-choice` still overrides the detection.

## Refactor

### 1. [`utils`] [`cli-theme`] [`style`] Keep the Pretty line prefixes the same as the Simple ones

`err_line`, `warn_line` and `help_line` now write the same `Error:`, `Warning:` and `Help:`
prefixes on every terminal theme. The theme that carries true color used to replace the prefix with
a `NerdFont` mark and a coloured badge, so the same line read as two different shapes depending on
the terminal; it now keeps the name where a reader already knows it and gives it a brighter version
of the level's colour instead, red, amber and green, still apart in hue. The message is still
italic, and an alert, a rule and a table still use the glyphs where the theme has them.

# 0.1.2 (2026-10-29)

## Optimized

### 1. **\[BREAKING!\]** [`modules`] Carry a sync's bytes as bytes all the way down, from the packet to the pack

A sync of a Workspace and a Vault is now about twice as fast for a store of large chunks and some half
again as fast for one of small entries, and it asks the allocator for a third to a quarter of the
memory it used to: measured over the same runs of `dev/sync-harness`, a store of 500 three hundred
kilobyte chunks went from 934 ms to 456 ms, one of 2000 four kilobyte entries from 266 ms to 163 ms,
and the bytes asked for from 1 878 MiB to 447 MiB and from 154 MiB to 67 MiB.

The path a sync takes was bytes the whole way down and serde the whole way, and each layer copied what
the one above it had already copied. It now carries what it is handed:

- **A frame of its own.** A packet of entries, a blob and its pieces, an answer that is one byte per
  key, a confirmation: each of those is bytes already, and each was put through `bincode2` first, a
  copy into an encoded buffer and a visit per element. They cross as a length and their bytes now, in
  as many parts as the caller holds, and a packet's entry headers are built where the entry is added
  rather than when the packet is sent. What a value that really is a number or a struct pays is
  unchanged; it goes through the same frame.
- **Where they arrive.** The side taking a packet reads its entries out of the frame it received
  instead of copying each one out, and writes them into the store from where they lie.
- **Records sealed where they lie.** A record is read into the buffer it will be opened in, opened in
  place, and handed out of that buffer; the plaintext of a record going out is appended straight into
  the buffer that will carry its ciphertext and sealed there. What was four copies and a queue on the
  way in, and several on the way out, is one each way.
- **A packet is one record.** A record carries a megabyte, and a packet is sized to fit one: one
  sealing and one write per packet rather than sixty-four. A content of three hundred kilobyte chunks,
  which is what a cut PSD looks like, can now read its chunks with the window always full, the reads
  for the next packet are begun while this one is being sent.
- **Confirmed by what was written.** The side taking a direction answers "I have it" from the objects
  its batch accepted and the manifests it wrote, rather than reading the store back once the direction
  was over: on a store of many small chunks that pass cost about as much as carrying them did. What it
  gives up is one thing, and it is deliberate: a chunk written and corrupted before it is read again is
  no longer noticed at the end of a sync. Every entry is still checked against the key it arrived under
  as it arrives, and every read checks what it produces, so what is lost is the window between writing
  a pack and reading it in the same run.
- **Read and written through one opened batch.** The chunks of a content are read through one batch:
  each pack is opened once and its entries read where they lie, where a read used to open the pack,
  seek into it and read. The side sending a content no longer hashes each chunk before it goes, the
  side taking it checks every entry against the key it arrived under, which is the boundary that
  decides what a store holds. A payload stored as it is _is_ the content, so it is moved down inside
  the buffer it arrived in rather than copied into another.

**Breaking:** two things on the wire changed, so a Vault and a client have to be of the same version.
What a value's bytes are is stated by the new build for everything that was already bytes, a packet, a
blob and its pieces, a presence answer, a confirmation, and a record's plaintext is a megabyte where it
was sixteen kilobytes, which a reader of the old version refuses. A session also holds about three to
four megabytes now, between the buffer it reads into, the buffer it writes out of and the packet being
built, so the Vault's default of sixteen sessions at once is some tens of megabytes.

`dev/sync-harness` gained `--allocs`, which is where the memory figures above come from: the numbers
this work was measured and ordered by, rather than counted from the code.

## Feature

### 1. [`app`] [`rola`] Read, select and fetch the work by the managed ignore rules

The commands that read the tree now read it by the Workspace's managed ignore rules. `rola status`
and `rola layout tree-diff` leave out a path the rules govern, and `--include-ignored` shows it as
well; what the Layout names is still read, so a recorded file a rule matches appears as the change
it is, and a move the reading found keeps its place whatever the rules say about where it went.

`rola track` and `rola align` refuse a path the rules govern, naming an ignored file or directory,
or a directory selection that is itself ignored, with the argument code the command already has
(201 and 221) and a line pointing at `--include-ignored`, which is the run saying it means it. A
directory named for recording still expands over what it holds silently: a file under it that the
rules govern is not selected, and there is nothing to refuse because it was never named.

`rola fetch` brings the Vault's ignore rules down with its Layout, by default, into
`.rola/info/ignore/vaults/<NAME>/`: replacing whatever was there, so a rule the Vault gave up is
gone here too. `--no-ignore-rules` fetches the Layout alone and leaves the rules here as they are.
The fetch is the one Vault's, named or default, and never another bound Vault's.

What a rule set that cannot be read costs is a word on standard error and no rules for that run,
rather than failing a reading that has an answer: the reading is the thing being answered, and the
rules are a refinement of it.

### 2. [`app`] [`rola`] Speak every action to a Vault behind SSH, one ssh per action

Every command that speaks to a Vault now reaches one written as an scp destination. The client
was already one place, `proc_action`, so what changed is what happens there: instead of a
connection to a host and a port, the address is dialled, and a session becomes a process.

```text
ssh -T -o BatchMode=yes [-p PORT] -l USER -- HOST "rola-daemon serve 'PATH'"
```

The path is quoted the way a POSIX shell reads one back as the single word it was, which is what
makes a Vault in a directory whose name carries a space or a quote reachable at all. The account
travels as an option's value rather than as part of `user@host`, so nothing parses it twice, and
`--` is what keeps a host that starts with a hyphen where a destination is expected.

`BatchMode=yes` is fixed rather than chosen. The caller's standard input is the protocol, so a
password or a passphrase can never be typed into it: a session needs a host key already known and
an agent or a key without a passphrase, and a window that has no terminal at all fails at once
instead of waiting for what can never be typed. What `ssh` says about a refused key or an unknown
host goes where the command's own errors go, the standard error, and is not intercepted.

What the program ends with is part of the answer, so it is watched from the moment it starts
rather than from the moment its output ends: a session that failed before its first write, an
`ssh` that could not reach the host, is exactly the case with no output to read. A leg that cannot
be reached is a failure of its own, reported as `ActionError::Transport` and exit 152, and it says
which leg: no `ssh` on this machine, no `rola-daemon` on that one, a daemon too old to know
`serve`, a path that is not a Vault, a machine that refuses sessions, preferences that will not
read, or an output that carried something the protocol is not.

While a session lives, `SIGPIPE` is set aside: this program asks the kernel to make it fatal so
that `rola | head` dies the way a filter is expected to, and a program that ends before it reads is
the one thing that would then take the run down with no word about why.

One action is one session, and one `rola sync` is several actions, so a run may pay several
handshakes. That is not hidden: `ssh`'s own `ControlMaster` is what turns them into one
connection, and a machine that pays it per action is a machine that has not configured it.

### 3. [`app`] [`ROLALauncher`] Read the scp spelling of a Vault address in the window that creates a Workspace

The address a window is being edited with is read by the launcher before the command line is run,
which is a second reading of the same grammar: what the window accepts has to be what the command
accepts, or a window takes an address the command then refuses. It now knows the scp spelling too,
`user@host:path`, with the SSH port between the host and the path when one is named, and refuses
what the command refuses: no account, no host, no path, a port no session is made to, two colons
after the host, a path the far side would read as a flag.

What a failed check says is unchanged and is what a person needs for this one: the command line's
standard error, which carries what `ssh` said about the host key, the key, or the name that would
not resolve.

### 4. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Hide what a Workspace's ignore rules govern in the browser

The Rorolala plugin now contributes a hide rule to the File System plugin's catalogue, offered as
`rola_ignored` and labelled with the plugin's own key. A directory under the root being read is
looked up for the Workspace holding it, the Workspace's rule set is loaded once per Workspace
through the C ABI (off the thread the rows are drawn on, the way the provider contract asks) and
an entry the rules match is left out of a listing or a tree. Letting go of the answer when the files
may have changed is what makes an edited or freshly fetched rule file seen.

What the provider answers is the rules alone: an entry they match is hidden whether or not the
Layout records it, where the reading `rola status` makes keeps a recorded path out of the rules'
jurisdiction. That is the one place the browser and the reading can disagree, and it is the cost of
answering about a row without walking the tree the reading walks.

### 5. [`modules`] Manage ignore rules in one directory, and let a Vault hand rules down

Rorolala now reads its ignore rules from one managed directory, `.rola/info/ignore/` in a
Workspace, `./info/ignore/` in a Vault, instead of from the tree, and a fetch brings a Vault's
rules down with its Layout. A rule file is held under the name its author gave it and holds
gitignore's own syntax: negation, directory-only rules, anchoring and `**` all read as git reads
them. A file that the rules govern is not the work's gain, so a tree reading leaves it out of what
the tree gained; what a Layout already names is not the rules' to hide, and a move the reading
found is a fact about the work rather than something a rule suppresses.

The order the rules apply in is the managed directory's own answer: a deeper rule file is applied
before a shallower one, and beside its siblings a file whose name sorts sooner (numbers by value)
is applied before one that sorts later, so the last rule that matches a path is the one that
decides. A Vault's rules land under `vaults/<name>/`, deeper than the Workspace's own, which is
what lets a Workspace's `!*.mb` suppress a Vault's `*.mb`.

The rules themselves are matched by ripgrep's `ignore` crate rather than by a second
implementation of gitignore's language, and the set crosses the C ABI as an opaque handle
(`load_rola_ignore_rules`, `rola_ignore_rules_is_ignore`, `free_rola_ignore_rules`) so a program
outside Rust asks the same set the command line does.

`modules/tree-analyze` takes the rule set as part of a reading and filters only what the tree
gained, after the moves are paired. `modules/status` reads with it, so a status made of a Workspace
carries the same answer. `modules/daemon` gains the `fetch-ignore-rules` action (id 18), which
hands a Vault's whole rule directory over and replaces the Workspace's copy of it as one swap.
A rule the Vault deleted is gone from here after the next fetch, without either side keeping a
list of what used to be.

### 6. [`modules`] Reach a Vault over an SSH session, with no port bound at either end

A Vault can now be served to a caller that arrives through `ssh`, which binds no port and needs
nothing of the network beyond the `ssh` program the caller already has. The far side runs
`rola-daemon serve <PATH>`: one connection is carried by that process's own standard input and
output, and the process ends when the connection does. The table of namespaces is not read in that
mode (the path on the command line is the Vault, taken exactly as written) so a machine with
nothing registered can still serve one.

An address says which of the two ways to reach a Vault it means. The SSH spelling is scp's, with
the SSH port between the host and the path when one is named, and no port when one is not:

```text
user@host:path
user@host:port:path
```

Nothing that was written before is read differently: an account is what tells the two apart, and
no daemon address ever carried one. `VaultAddress` gained `link()`, which answers the daemon or
the session the address names, and lost `port()`, `authority()` and the `set_*` methods, which
described the daemon way of reaching one and not the other.

`modules/daemon` reads `rola/daemon/preference.toml` beside the namespace table, two switches,
both defaulting to the shape the feature was designed for, and written down with those defaults the
first time a session asks and finds no file there. A machine that has said nothing is a machine
whose switches a person still has to be able to find: the first session writes them, so turning one
off is editing a file rather than knowing where it would have been. A data directory that cannot be
written does not refuse the session, the defaults are what a machine that says nothing means, and
says on the standard error that the switches could not be kept.

```toml
[security]
ssh-connection = true
auto-register-by-ssh = false
```

`ssh-connection` refuses a session before any Vault is looked at. `auto-register-by-ssh` lets a
connection write the key it proved into the Vault's own keys when the name it uses has none there,
which turns the first connection of somebody the Vault has never seen into a member with no hand
placement of a key. It never writes over a key that is already there, never registers a name in
`[auth] admins`, an administrator may move any file in the Vault, and never registers anything
where the Vault's `key_discovery` does not name its own keys. Turning it on changes what revoking
a member means: a deleted key is written back by the next connection, so revoking is turning the
switch off or closing the SSH access.

The mode has two contracts that a caller depends on. The standard output carries the protocol and
nothing else, so a login script that prints breaks the session; everything the daemon has to say,
including the audit line of a registration, goes to the standard error, which `ssh` forwards to
the caller. And the exit code is the daemon's own, 4 for a path that is not a Vault, 5 for a failed
session, 6 for a machine that refuses sessions, 7 for preferences that will not read, because that
number is all the other end has to tell one failure from another.

Both switches are policy rather than a security boundary: nothing in a process can prove it was
started by `sshd`. What actually decides what a session may do is who may run `rola-daemon` as
that user, which is why pinning the far side's `authorized_keys` entry to `command=` is what the
switches are for.

# 0.1.1 (2026-10-28)

## Bugfix

### 1. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Keep a tree's scroll and chosen step when the files change under it

A tree told that the files changed is now read again in place instead of being built again. The rows are
read from disk, and the steps that were open and the step that was chosen are kept, so what a reader has
scrolled to stays where it was. A tree built again came back with its scroll at the top, and put the choice
back while its rows were still being made, which moved the scroll under the reader: in a tree longer than the
dock, the chosen step appeared to page up or down.

The choice is put back once the rows read again have been laid out, so a step the reader is already looking
at is not scrolled to as though it had just been chosen. A tree re-rooted, or read by other hide rules, is
still built again, since there the rows under the base are different rows.

### 2. [`modules`] [`layout`] Read a shard's snapshot and its log under one lock, and fold a log that has outgrown them

Opening a layout read a shard's snapshot and then its log as two reads, and a compaction between the two
was a change lost: the snapshot read before a compaction and the log read after it are a shard with no
entries, since the compaction had already folded what the log held into a snapshot the open did not see.
A shard is now read whole, its snapshot and the log after it under the log's shared lock, which is the
lock a compaction holds exclusively for the whole of what it does. The open also builds what it answers
from the shards it just read rather than refreshing a second time, which is one read fewer of every
shard.

A compaction passes over a shard whose log holds no bytes: there is nothing to fold, and what it would
spend is a flush of a snapshot that is what is already there.

A Vault also folds its Layout's log into the snapshots when the log has outgrown them, past a
mebibyte, or more than what the snapshots hold, which is what keeps the reading an open does from
growing with the history a Vault has served. A compaction that fails is left to the next action rather
than failing the one that was asked for.

### 3. [`modules`] [`tree-analyze`] [`cache`] Keep a shared analysis cache whole while another reading writes it

The cache a reading of the tree writes down is now written beside itself and moved over the file that is
there, rather than written over it. One work is read by several readers at once, the desktop's Overview and
each listing of it read it on threads of their own, and a reader opens either the cache that was there or
the one being written, and never a file that is part of each.

A reader that caught the old file between the truncation and the new bytes took it for a cache written by
another build and started from no agreements at all. It then wrote the tree as it stands as what the Layout
agrees with, and the changes it was about to report (a file edited without holding it, say) were gone from
every reading after that until the files changed again.

## Optimized

### 1. **\[BREAKING!\]** [`modules`] [`daemon`] Bring the chain under a version from a Vault in one exchange

A retrack may move the pointer to a version the Vault holds and this side never fetched. What it needs for
such a version to be readable here is the chain under it (the version, the variant that produced it, the
words they are named by, and so on down to a version this index already holds), and reading it one object
per exchange was a connection and a handshake per object.

It is one exchange now: the Workspace says the hash it wants the chain of and what it already holds, the
Vault walks down until it meets something the Workspace has, and what it found crosses back together, to be
written here as one pack. The walk stops at the root version rather than failing on the variant a root
version names and does not have.

The action is `bring-remote-index`, id 17. **Breaking:** a daemon and a program have to be built together: a
program that asks for the action against a daemon which does not serve it is refused.

### 2. **\[BREAKING!\]** [`modules`] [`daemon`] Open the Vault's Layout once per action and write each run as one batch

The actions that change the Vault's Layout no longer open it once per entry, and no longer write one
change at a time. An ownership run (`hold`, `giveup`, and the two `rola layout` doors) opens the
Layout once, decides every `Uuid` against one batch, and commits it: one reading of the shards and one
flush per shard, where it used to be sixteen shard reads and a flush for every entry. The `Uuid`s cross
as one value and the outcomes come back as one, so a run of a thousand entries is two values instead of
a thousand round trips.

A write that is made of many entries (`write-remote-entries`, which a sync's push uses) is one batch
as well, and a create is one record rather than a path and an entry that a crash could part.

The batch is committed before the outcomes are answered, and the side that asked is told whether it was
written before it is told what became of each entry, so an outcome is never one the Vault did not keep.
A commit that fails is reported with what it failed with.

**Breaking:** what an ownership run and a many-entry write exchange has changed shape. Both ends run the
same action and have to be built together: a Vault served by an older daemon, or a program built before
this, does not understand the exchange.

### 3. **\[BREAKING!\]** [`modules`] [`daemon`] [`fetch-layout`] Carry the Vault's Layout as the whole it holds, and pass over a fetch whose copy is already it

A fetch no longer carries the Vault's Layout directory as it stands. It carries the layout written out
whole (every shard a snapshot of everything it holds, with an empty log after it) because a directory
read while another action writes or compacts is the two halves of two states, and what a copy is for is
one whole.

A fetch that asks with the state its copy already holds is answered "unchanged" and carries nothing, so
a run whose layout has not changed since the copy was taken pays a round trip rather than a directory.
What a layout is written out as depends on what it holds and not on how it is kept, so a compaction does
not make a copy stale; and because the state is read back from the copy, a copy that was written to
after it was fetched, an ownership change followed into it, answers for what it now holds rather than
for the files it arrived in.

The files of a generation are written without a flush each, and one flush of the generation as a whole
is asked for where the system has one. A machine cut off before the pointer moves loses this fetch, not
the copy that was there.

**Breaking:** what crosses for a fetch has changed shape, so a daemon and a program have to be built
together.

### 4. [`app`] [`rola`] Write a run's ownership changes into the fetched copy once

A run that moved ownership opened the fetched copy again for every entry and wrote one change for each:
opening a copy reads sixteen shards, and writing one change is a read and a flush, so a thousand files
was a thousand of each. The copy is opened once and written once, which is one batch for the whole run.
A copy that cannot be written is still reported, and the change the Vault made is already made. The two
`rola layout` doors that ask for ownership of the entries they name write the copy the same way.

### 5. [`app`] [`rola`] [`retrack`] Read a retrack's chain in one exchange rather than one per object

A retrack that goes to a version the Vault holds and this side never fetched read the chain one object at a
time, each its own connection and handshake. It asks for the whole chain in one exchange now, and what the
Vault brings is written as one pack here, one file and one index for a chain of any length.

What a run is told when the chain cannot be walked is unchanged: an object under the hash that is not a
version is refused as a level that is not a version, and a hash the chain could not go past is named.

### 6. [`app`] [`rola`] [`track`] Pack an index with the objects a recording made, and gather the packs when due

Every recording packed the index, and packing rewrites every object the index has ever held: the cost of
a run grew with the index for a saving that did not. A recording now writes the objects it makes as one
pack, one file and one index for the whole run rather than a file per object, and gathers what has
piled up only when the loose objects it leaves number a few hundred, or when it has left more than a
handful of packs behind. Until then what it wrote is valid where it is, and a later run or `rola pack`
settles it.

### 7. [`modules`] [`daemon`] Resolve a Vault once for as long as its files say the same thing

Every connection read the namespace table, the Vault's configuration and its root's, and walked to the root
Vault again. What a request's namespace resolves to is now kept beside the length and modification time of
the files it was read from, and made again only when one of them has changed: a Vault registered or
reconfigured while the daemon runs is still served without a restart, and a connection that names a Vault
nothing has touched pays a few stats instead of a table and two configurations.

What is kept is bounded, so a peer that names a different Vault every time cannot grow the daemon's memory
with it.

### 8. [`modules`] [`daemon`] Turn off Nagle on both ends of a session's connections

A value crosses as a length record and a payload record, and a request and its answer alternate on one
connection. Left to Nagle, the second record can wait for the first to be acknowledged, which is a round
trip a small action spends on nothing, so both ends now ask for `TCP_NODELAY` on the session's
connections.

### 9. [`modules`] [`daemon`] [`sync-all`] Stop reading the store twice on each side of a sync

A full sync asked each side what it could produce before it moved anything, and then asked the side that
took what arrived whether it could read it back: a reading of every content before any byte moved, and
another reading of everything that arrived before the sync could return.

What a side now lists is every key its store holds, read from the loose directory and the pack indexes,
and the presence the two answers feed is what decides each key. What arrives is checked against the key
it came under as it is taken, and the side that took it confirms what it holds by lookup rather than by
putting every content back together and hashing it, one reading of the store where there were two.

The one thing this makes stricter: a key a store holds but cannot produce, a manifest whose chunks are
gone, is now one both sides are asked for, and neither holds, so the run says so instead of leaving it
out of the sync in silence.

### 10. [`modules`] [`daemon`] [`sync-index`] Carry an index sync as packets and write it as one pack

An index sync carried one object per exchange, and the side taking it wrote one file per object. It now
carries a packet of objects per value, as a store sync does, and the side taking a direction writes the
whole of it as one pack: what was a file created, renamed and indexed for every object is one file and one
index for the run.

What the side taking a direction came to is said back as a status, and the objects it cannot produce are
named, so a direction that failed is not one either side calls done.

### 11. [`modules`] [`protocol`] Write a small value as one record on the session

A value is a length and then its payload, and each was a write of its own. The encrypted channel seals what
a write hands it, so every small value crossed as two records. A value whose length and bytes fit one
record is now written as one buffer, which is one record, one sealing and one write for every outcome, count
and packet a run exchanges.

A value too long for one record is left as the two writes it was: joining it would copy it for a boundary
the channel is going to make anyway.

### 12. [`modules`] [`vcs`] [`index`] Keep a pack's index in memory, and answer presence for a batch from one reading

A lookup that walked a pack read and decoded that pack's index every time it was asked, so asking
whether the index held a thousand keys decoded the same file a thousand times and paid more as the pack
grew. A pack's index is now kept with the length and modification time it was read with, and read again
only when the file it came from changed; the list of packs is kept the same way. Presence for a whole
batch is answered from one reading of the packs' indexes and one walk of the loose tree, so a batch of
fifty thousand keys is a decode and a walk rather than a hundred and fifty thousand looks at the
filesystem.

A listing that filters by kind no longer reads every object to find out what it is: the kind is the
first byte behind an object's frame, so a filtered listing reads that much of each object rather than the
object, its decode and its hash check. A listing that names no kind reads no object at all.

### 13. [`modules`] [`vcs`] [`index`] Write a run of index objects as one pack

A run of index objects (what a sync takes, what a recording makes) is now written through a batch: the
objects are collected and laid down as one pack with one index, rather than a file, a rename and a
directory entry for each of them. What a batch takes is what a transfer takes: an object is decoded and
held to the key it arrived under, and written as its canonical encoding.

A pack number is claimed by creating the pack's file, so two writers never take one number for two packs,
and a repacking leaves its consolidated pack under the number it claimed rather than moving it to zero:
moving one would be renaming a file another writer may be claiming.

## Feature

### 1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`docking`] Replace the dock area's five fixed regions with a recursive layout tree

The main window's docks are no longer five fixed regions. Its arrangement is a tree: a leaf is a group
of tabs, any group may be split on any side, and a group made by splitting may itself be split, without
a depth limit. Every split has its own splitter and keeps the share of its first child as a ratio rather
than a width, so the arrangement follows the window. A split whose room cannot give both children their
least size has its splitter disabled instead of squeezing one out of reach, and the last dock leaving a
group takes the group with it, collapsing the split it was in.

A dragged dock is answered in two steps: carried into a group, the group is approached and five points
are drawn over it, four trapezoids along its edges, one for each way it may be split, and a centre
rectangle for joining its tabs, and the pointer is always on one of them. A drop on the centre joins
the group's tabs at the end of their order; a drop on an edge splits the group.

The group last clicked or focused is the active one, and a dock opened without a place of its own goes
there. The chosen tab of every group is remembered, and a dock moved into a window of its own returns to
the group it came from when that window goes.

The saved layout is version 2: the tree with a ratio for every split, the active group, and each group's
chosen tab. A version 1 file states placements and pixel widths, which cannot be turned into a tree
without inventing a window size; it is not converted, the starting arrangement is used, the log says
so, and the next save writes version 2. The starting arrangement is the old five-region one expressed as
a split of two groups, with the same tab orders and the same band.

**Breaking:** the plugin contract is 0.13.0. `DockPlacement` is now `DockSide`, the intent of a drop
rather than a region a dock sits in; `DockRegistration.DefaultPlacement` is `DefaultSide`; and `Create`
takes no side, because where a dock ends up is the layout tree's answer and is unknown when its view is
made. A plugin must be rebuilt against the new contract; one built against 0.12.0 is not loaded.

Resolves [#2](https://github.com/rorolala-vcs/rorolala-vcs/issues/2).

### 2. [`app`] [`git-rola`] Add git rola, the git support program

`git-rola` is reached by Git as `git rola`, and is laid out beside the other programs so Git finds
it on the same path. It speaks git's manners rather than rola's: quiet on success, one
`git-rola: ...` line on stderr per failure, help on stdout, and `--` separating options from
paths.

- `init` writes `rola.toml` when the project has none, installs the `post-checkout`, `post-merge`
  and `post-rewrite` hooks (leaving a hook a person wrote alone), and puts an existing lock's
  materials in place.
- `check` compares every material with what `rola.lock` names and prints git's short status for
  the ones that differ (` M`) or are gone (` D`), exiting `EC_DIFFERENCES` when anything does.
- `restore` puts named materials back, reading each name as a pathspec; a name that selects
  nothing is refused before anything is written.
- `update` resolves each mapping's pin through the project's Vaults, brings the content into
  `.rola/storage/` and rewrites `rola.lock`; nothing is written unless every mapping resolves.
- `hook` is what the installed hooks run to keep the working tree in step with the lock.
- `checkout`, `switch`, `merge` and `pull` are wrapped: the materials are taken out, git runs, and
  they are put back.

Every command refuses a linked work tree, because a repository keeps one exclude file and reads it
in all of its work trees. Every word is translated from `i18n/` in the language `--lang` names or
the environment provides.

### 3. [`app`] [`rola-daemon-gui`] Add the GTK 4 window over the daemon on Linux

The daemon has a second window on Linux: `rola-daemon-gui`, built from C against GTK 4 and linked to
no Rust. It shows the same four pages as the Windows window, the daemon and its output, the namespace
registry, the user keys, and the Vaults' administrators, and every action behind them is still one
the command-line programs answer.

It reads the user's files where the Rust side does: `$ROLA_DATA_HOME` or `$XDG_DATA_HOME`, falling
back to `~/.local/share`, and then `rola/keys` and `rola/daemon/registry.toml`. `cargo dev export`
builds it on Linux into `build/bin/rola-daemon-gui`, after the programs it drives, so `rola-daemon`
is beside it. Building it needs GTK 4.10 or newer with its development files.

Stopping a daemon the window started asks it to terminate and falls back to killing it, because
`rola-daemon` has no stop command.

### 4. [`dev`] [`rola-build`] [`publish`] Package the Linux hand-off as deb, rpm, Arch and AppImage

`cargo dev publish` on Linux now lays the export out as the packages a distribution installs,
`rorolala-vcs`, `rorolala-desktop` and `rorolala-dev`, a `rorolala-full` meta package that names
all three, an all-in-one `rorolala` package that holds them, and a launcher-only AppImage. The
Desktop program and launcher are published self-contained, so the packages that hold them carry the
.NET runtime; the AppImage carries `rola`, `ROLALauncher` and `RororalaDesktop`, and no other
program.

A build for a musl target makes one package instead, `rorolala-musl`: the same all-in-one, with the
command-line programs built against musl and the Desktop side, .NET, GTK and the C ABI's shared
library, the host's own, since those are glibc wherever they are built.

The packages install the six programs, both desktop entries, the icons and completions, and a user
`rolad.service`. The unit is installed but never enabled or started by the package: whether the
daemon runs is its user's decision. Package metadata is read from the workspace's own `Cargo.toml`,
and nFPM and appimagetool are pinned beside the export.

### 5. [`modules`] [`define-format`] Add rola-define-format, the rola.lock format

`rola.lock` names the materials a project places and the Vaults their content can be fetched
from. It is generated, `rola.toml` is the file a person writes, so the grammar is deliberately
small: a `? FORMAT 1` line, one `? VAULT <name> <url>` line per source, and one
`<path> blake3:<hash>` line per material, with no patterns, conditions, inheritance or quoting.

Reading accepts a carriage return before a newline, because a Windows checkout may put one there,
and refuses everything else the grammar does not name rather than guessing at it. Writing has one
spelling of every lock, so two locks holding the same materials are the same bytes. A lock naming
a format version this build does not know is refused whole.

Paths, Vault names and content hashes are validated types rather than strings, and the crate is
the only place a lock is read or written: it holds no files, no network and no git.

### 6. [`modules`] [`git-support`] Add rola-git-support for project files and the work tree

A project is a directory holding `rola.toml`, the Vaults, the features, and one `[[mapping]]` per
material, with the generated `rola.lock` beside it. This crate reads both, finds the project and
the git work tree it sits in, and answers what the programs ask of it.

It keeps the project's block of `.git/info/exclude` in step with the lock, so a placed material
stays invisible to git, and moves materials between the working tree and `.rola/git/staging/`,
recording what was last placed in `.rola/git/state.toml`. That area is covered by the same exclude
block and can be deleted: what is missing is put back from a source, and what is stale is corrected
on the next command.

Content is written through a `ContentSource` the caller supplies, so the crate holds no store, no
Vault and no network. A linked work tree is refused with `Error::LinkedWorkTree`, because git keeps
one exclude file for the whole repository and reads it in every work tree: one work tree's lock
must not be able to make another's materials visible to git.

# 0.1.0 (2026-10-26)

## Feature

### 1. [`new`] Add the first usable release of the Rorolala VCS suite

This change adds the Rorolala VCS 0.1.0 suite, as follows:

- Added the complete VCS subcommands to the `rola` CLI, including:
    - VCS subcommands track, retrack, checkin, fetch, sync, pack, status, entries, align, etc. (`app/cli/rola/src/`)
    - Commands related to `vcs-index`, `storage`, `layout`, and `ownership` (`app/cli/rola/src/vcs_index/`, `app/cli/rola/src/storage/`, `app/cli/rola/src/layout/`, `app/cli/rola/src/cmd_ownership.rs`)
- Added new Rust modules, including:
    - `modules/vcs` (versions, variants, creators, messages, index, and lookback) (`modules/vcs/`)
    - `modules/status` (status, version graph, merging, and ownership) (`modules/status/`)
    - `modules/tree-analyze` (scanning, fingerprints, tree diffs, and caching) (`modules/tree-analyze/`)
    - `modules/chunking` (chunking strategy registry, including the `blend-basic` and `psd-basic` corpora) (`modules/chunking/`)
- Added VCS-related remote actions to the daemon, including:
    - Creating/writing remote entries, fetching layouts, requesting/abandoning ownership, syncing storage and indexes, etc. (`modules/daemon/src/actions/`)
- Added the desktop-side `RorolalaVCSPlugin`, including:
    - Commands such as checkin/fetch/sync/track (`app/desktop/Plugins/RorolalaVCSPlugin/CheckinCommand.cs`, `Fetch.cs`, `Sync.cs`, `TrackCommand.cs`, etc.)
    - Account and ownership operations (`app/desktop/Plugins/RorolalaVCSPlugin/AccountActions.cs`, `OwnershipActions.cs`)
    - Version graph view, progress panel, and report view (`app/desktop/Plugins/RorolalaVCSPlugin/VersionGraphView.cs`, `ProgressPanel.cs`, `ReportView.cs`)
    - Sync watching and status badge (`app/desktop/Plugins/RorolalaVCSPlugin/SyncWatcher.cs`, `RorolalaStandingBadge.cs`)
- Added accompanying test projects and i18n resources, including:
    - Test cases for checkin/fetch/retrack/variants in the test projects `tests/vcs-index`, `tests/vcs-index-remote`, `tests/vcs-index-sync`, `tests/sync-chain`, and `tests/desktop-host` (`tests/`)
    - i18n resources `cmd_vcs_index*.yml` and `rorolala_vcs/strings.yml` (`app/cli/rola/i18n/`, `app/desktop/Plugins/RorolalaVCSPlugin/i18n/rorolala_vcs/strings.yml`)
