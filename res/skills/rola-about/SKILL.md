---
name: rola-about
description: Load this SKILL when the user mentions `rola`, `rorolala`, or RorolalaVCS, or when the workspace holds `.rola`, `rola.toml`, `rola.lock`, or `.rola-tree`. It explains the three workspace shapes, trees and positions, and how to inspect, record, retrack, align, own, fetch, bring, sync, and move assets.
---

# Check the program first

Run `rola --version`. If the command is missing, tell the user to install RorolalaVCS. No other step applies without the program.

RorolalaVCS is a centralized version control system for art assets such as PSD and PPT files. A **Vault** is the shared remote that holds entries. A **Layout** is the record that maps paths to entries. `rola` is the command line.

# Identify the workspace shape

Read the workspace root before choosing a command. Its root is in one of three shapes.

| What the root holds | Shape |
| --- | --- |
| `.git/` and `rola.toml` | Git-managed project |
| `.rola/` and `.rola-tree/` | Root-tree workspace |
| `.rola/` without `rola.toml` or a root `.rola-tree/` | Per-file workspace |

A Git-managed project may also hold `rola.lock` and `.rola/`. When `.rola/` is missing or the Git hooks do not carry the `git-rola hook` marker, run `git rola init`; it writes `rola.toml` if needed, installs the hooks, and attaches any `rola.lock` materials.

You can make a Workspace with `rola create <PATH>`, or with `rola init` in the directory itself. Add `--vault` to make a Vault instead, or `--storage` to make a store.

Any directory inside a Workspace that holds `.rola-tree` is a tree. Make one with `rola tree init <DIR>` and operate it with `rola tree ...`. The Trees section below explains staging and recording a tree.

# Git-managed project

`rola.toml` declares the assets, like `Cargo.toml`. `rola.lock` is the generated manifest that reproduces them, like `Cargo.lock`. `git-rola` keeps the declaration, the lock, and the working tree in step through `git rola ...` and the hooks it installs.

A typical project:

```text
.git/
.rola/
rola.toml
rola.lock
```

Use Git normally for the project's own files. The hooks keep the working tree in step after Git changes it. `git rola --help` lists the project commands. The common ones are `git rola update` to resolve `rola.toml` through the Vaults and rewrite `rola.lock`, `git rola refresh` to apply the lock to the work tree, `git rola restore <PATH>...` to put named materials back, `git rola check` to report differences, `git rola bind` to bind Vaults or stores, and `git rola bring` to sign a Vault entry into the project.

The per-file and root-tree commands below describe the other two shapes.

# Per-file workspace

This is the classic shape. A top-level file is a Layout entry with its own UUID, version chain, and upstream owner. A tree is one entry too; a UUID recorded inside a tree is a position with its own chain, while a plain file inside a tree is versioned with that tree and has no UUID of its own. The Workspace itself is not one versioned object.

## Inspect the tree

- `rola status` shows the working tree against the Layout and upstream, like `git status`.
- `rola status <TARGET>` looks back from one item, like `git log` for one entry. `TARGET` may be a path the Layout or a tree records, a UUID or its prefix, or a version or variant hash.
- `rola entries [--remote]` lists the paths a Layout names, with each entry's UUID, version, and owner. `--remote` reads the Vault's own Layout.
- `rola tree status [TREE]` shows one tree's staged, changed, untracked, and conflict work.
- `rola status` and the version chain draw short identifiers by default; use `--json` or `--format` for full values.

For a content change, use `rola track`. For a lost or moved Layout entry or tree position, use `rola align`. For a plain file inside a tree, use `rola tree add`, `rola tree rm`, or `rola fs-ops`.

## Record versions

- `rola track <PATH>... --message "MESSAGE"` records files into the current Layout, like `git commit -m`; a directory is taken recursively. Top-level file entries need no staging step; record a tree with `rola track <TREE>` after its staging area is prepared with `rola tree add`, `rola tree rm`, or `rola align`.
- Use `--file-message <MESSAGE>` to give each subject its own message. A run that is not at a terminal does not open an editor, so pass `--message` or `--file-message` in scripts; `--no-editor` records without opening one. `--replace` redoes the version the path records, like `git commit --amend`.
- `rola track` refuses to run while the Layout names a path the working tree does not hold. Run `rola align <PATH>` first to settle a lost or moved Layout entry. A file the reading found moved and edited is recorded at its new path; a pure move is confirmed with `rola align`.
- `rola align <PATH>` settles Layout entries and tree positions:
  - `--delete` confirms a lost entry or position is gone.
  - `--rename` confirms a move the reading found; `--break` splits a non-deterministic move into a lost entry and an untracked entry; `--move <TO>` asserts a move the reading missed.
  - `--restore` restores what the path needs; use `--restore-move`, `--restore-modify`, `--restore-staged`, or `--restore-delete` to choose one. `--completely` applies when restoring a move.
  - `--include-ignored` aligns a path the ignore rules govern; `--offline` finds restore content only locally.
  - A directory, including `.`, acts on every path under it for `--restore`.
  - `rola align` refuses a plain file inside a tree. Use `rola tree add`, `rola tree rm`, `rola track`, or `rola fs-ops` for that file.
- `rola retrack <PATH> [TARGET]` records another version or entry for one path, and writes the version's content over the file unless `--only-index` is given. Without `TARGET` it moves back one version. A target may be `~N`, a version number, a hash, a UUID, or a path of the Vault's Layout. `--fork` gives the path a fresh UUID with what it records now; `--force` discards unrecorded changes or ends a merge; `--offline` refuses to fetch content from a Vault.
- `rola undo [COUNT]` reverses the newest operations recorded in the operation log. `rola undo --soft` moves only the record and leaves the work on disk; `rola opslog` lists the recorded operations. `rola tweak` adjusts a version and rebuilds later versions; `rola cut` cuts a chain's old history away and starts a new entry at a kept version; `rola collapse` folds local versions above the Vault's version into one; see each command's `--help`.

## Bring, join, and merge

`rola bring <REF>... [TO]` brings entries the Vault's Layout names into this Layout. A reference is a path in the Vault's Layout, a glob over those paths, or a UUID; naming a folder brings what stands under it. With no destination each lands at its Vault path; an existing directory is a prefix, `--by-name` keeps only each reference's own name, and any other destination takes one reference. A reference this Layout already holds, a taken landing, and duplicate landings are refused before anything is written.

`--offline` uses only content already stored locally. `--force` goes ahead over work at the Workspace root, and skips the shared-history check for a variant bring.

To bring a variant, give its variant or version hash and the file to merge it into:

```sh
rola bring <HASH> --join <FILE>
```

Record a waiting merge with `rola track <FILE>`, or cancel it with `rola align --delete`. `rola status` reports a merge that is waiting beside a file. A reference landing inside a tree becomes a position of that tree. To make a Vault tree the Workspace root, see the Root-tree workspace section.

## Ownership

- `rola hold <PATH>...` claims entries for this account.
- `rola giveup <PATH>...` releases entries this account holds.

A path that names a position inside a tree acts on that position, and a directory includes every position under it. Both commands judge every place a UUID sits, including positions inside pinned trees. They fetch the Vault's Layout and exchange ownership with the Vault, so they need the network. A batch that cannot be done whole is refused unless `--allow-partial` is given; `--force` skips version and work checks but never moves past another holder.

`rola track` refuses a file another account holds unless you pass `--force`. Do not use `--force` to record over another account's hold. `rola status` and `rola entries` show the current holder.

## Fetch

`rola fetch [VAULT]` writes a read-only copy of a Vault's Layout here and brings its whole index down. It replaces the copy. `--with <TARGET>...` also brings content for paths, UUIDs, or hashes read in the fetched copy, or in the current Layout when no copy is here; a tree target brings its nodes and the content of every position it reaches. `--recursive` follows each version back to its root, while `--shallow` is the default. `--no-index` leaves the index as it is, and `--with` then refuses a version the index does not hold; `--no-ignore-rules` skips the Vault's ignore rules. Fetch needs the network and does not run with `--offline`. `rola layout fetch` is the same command.

## Sync

The Layout tracks one Vault. Bind a Vault with `rola bind <ADDRESS> [NAME]`; the default name is `origin`, and the Layout tracks it when it tracks nothing yet. Use `rola layout set-track <VAULT>` to name the Vault the Layout tracks.

`rola sync` fetches the Vault's Layout, then brings down versions the Vault is ahead on and sends up versions this account holds that the Vault is behind on. Entries only the Vault holds are not created here; use `rola bring`.

- `--up-only` and `--down-only` restrict the direction; `--both` is the default.
- `--dry-run` prints the plan and changes nothing.
- `--force` sends a version up when the chains have moved apart.
- `--rewind-path <PATH>` and `--rewind-all` move the Vault's entry back to this side's version when it is below the Vault's. Only the holder may, and the local version must be provably below the Vault's. A sync without a rewind never moves the Vault's version back.
- `--skip-tree-entries` leaves the entries trees record as they are. Without it, a down sync refreshes those positions to the Vault's versions.
- `--no-index` and `--no-storage` leave that part out; `--no-layout` exchanges the index both ways and uploads storage without a plan.

A file changed locally while the Vault is ahead on it is refused before anything is written. `rola sync` does not merge. Record a waiting merge with `rola track <FILE>`, or cancel it with `rola align --delete`. To bring a specific variant from the Vault, use `rola bring <HASH> --join <FILE>` first.

## Move, copy, and remove

For local moves, copies, and removals, use `rola fs-ops`. It updates the files together with the Layout and any tree staging, so `rola align` is not needed afterwards.

```sh
rola fs-ops mv <FROM> <TO>
rola fs-ops cp <FROM> <TO>
rola fs-ops rm <PATH>
```

`rola fs-ops` leaves a Workspace's `.rola/` data where it is; `--allow-destroy-workspace` takes the data with the operation. A copy of a tracked entry is by default a separate entry with a new UUID at the source's version, so content and history match and later versions are its own. `--keep-uuid` keeps the source's UUID and needs a tree on one side; copying between two Layout paths refuses it. Moves and copies keep a tree's staging area in step when an entry moves between the Layout and a tree position.

For direct edits to Layout paths, use `rola layout path`. `move` and `remove` change the Layout being worked in unless `--remote` is given; `--remote` asks the Vault to change its own Layout. The Workspace's own Layout is named `main`; `--layout` can name it but cannot be combined with `--remote`, and a name written `NAME@VAULT` is not accepted. Use `rola entries --remote` to read the Vault's own Layout.

```sh
rola layout path move <FROM> <TO> --remote
rola layout path remove <PATH> --remote
rola layout path remove <PATH> --soft --remote
```

`--soft` moves the path under `@/removed/<date>/` in UTC, so the entry stays and reads as deprecated rather than gone. `rola layout path move` and `remove` without `--remote` change the local Layout only.

# Trees

A tree is a directory versioned as one object. A recorded tree is either a Layout entry of kind Tree, at any path or at the Workspace root, or a tree position inside another tree. A directory holding `.rola-tree` is a tree; `rola tree init <DIR>` makes one. Making a tree of a directory that holds recorded Layout entries turns those entries into positions of the new tree; the entries leave the Layout, and the operation cannot be undone. When it would fold recorded entries or clear the root, `rola tree init` asks for confirmation unless `--force` is given.

Stage work inside a tree and record it:

```sh
rola tree add <PATH>...
rola tree rm <PATH>...
rola tree reset [<PATH>...]
rola track <TREE> --message "MESSAGE"
```

`rola tree status [TREE]` shows the tree's staged, not staged, untracked, and conflict work. `rola tree ls-tree [TARGET]` and `rola tree ls-staging-tree [TREE]` list recorded and would-be-recorded entries; `rola tree diff-stat [A] [B]` compares structures. `rola tree desc [TREE]` and `rola tree write-desc [TEXT]` write the next version's description; `rola tree cat-desc [TARGET]` prints one. `rola tree refresh-entries [TREE]` brings the entries the tree records to the versions the Vault holds.

A tree version holds plain files, directories, symlinks, and positions. A position is a UUID recorded inside a tree with its own version chain and owner. A file position pins a file version; a tree position pins another tree version. A plain file inside a tree has no UUID of its own and is versioned as part of the tree. `rola tree init` on a directory with recorded entries, `rola bring` into a tree, and `rola fs-ops` moving an entry into a tree create positions. Settle positions with `rola align <PATH>`; record the tree afterwards with `rola track <TREE>`.

# Root-tree workspace

When `.rola/` and `.rola-tree/` sit at the workspace root, the whole root is one tree. The workspace has one tree entry, named `.`.

At the Workspace root, `rola tree init . --set-name <NAME>` makes an empty root tree: it deletes everything under the root except `.rola` and `.rola-tree`, clears the local Layout, and cannot be undone. `rola bring <TREE> . [--set-name <NAME>]` takes a tree the Vault holds over the root the same way, clearing the work and Layout. Both ask for confirmation before removing work; `--force` answers yes.

The root tree's only path is the reserved `.`; it has no ordinary path, so it is named with local refs: `rola tree refs` lists them, `rola tree set-refs <NAME> <UUID|REMOTE_PATH>` creates or moves one, and `rola tree rm-refs <NAME>` removes one. `rola tree init . --set-name <NAME>` supplies the name the first sync uses; `rola retrack . <REF>` switches through a ref. `rola status .` draws the current name and the refs beside the root entry.

| ROLA | Git |
| --- | --- |
| `rola tree add <PATH>` | `git add <PATH>` |
| `rola tree rm <PATH>` | `git rm <PATH>` |
| `rola tree reset` | `git reset` |
| `rola status` | `git status` |
| `rola status .` | `git log` |
| `rola track . --message "MESSAGE"` | `git commit -m "MESSAGE"` |
| `rola tree write-desc <TEXT>` | the body of a commit message after its first line |
| `rola retrack . <VERSION>` | `git reset --hard <REF>` |
| `rola retrack . <VERSION> --only-index` | `git reset --soft <REF>` |
| `rola retrack . <UUID or REF>` | `git checkout <BRANCH>` |
| `rola retrack . --fork --set-name <NAME>` | `git checkout -b <BRANCH>` |
| `rola hold .` or `rola giveup .` | ROLA only |
| `rola sync --up-only` or `rola sync --down-only` | `git push` or `git pull` |

`rola tree desc` writes the description in an editor; `rola tree write-desc` writes it without one. `rola tree cat-desc` prints it. The description is the body of the version message, after the summary line.

# Rules that apply in every shape

1. Use `rola fs-ops` for local moves, copies, and removals. It updates files together with the Layout and tree staging, and leaves `.rola/` data in place unless `--allow-destroy-workspace` is given.
2. A UUID is the identity of an entry and of a position. A move keeps it. A plain file inside a tree has no UUID of its own.
3. Every entry and every position has its own version history. Variants can branch and merge, so a history is a DAG. In a per-file workspace, the Vault holds one history per entry, like one branch per entry in Git. A plain file inside a tree is versioned with that tree.
4. `rola track` accepts at most 256 bytes of message. A Chinese message uses several bytes per character, so keep it short.
5. When the filesystem and the Layout disagree, `rola status` reports structural changes. Run `rola align <PATH>` for a lost or moved Layout entry or position before `rola track`; for a plain file inside a tree, use `rola tree add`, `rola tree rm`, `rola track`, or `rola fs-ops`.
6. When the machine has no network, pass `--offline`. Commands that can work from the local copy do so; commands that need the Vault exit with an error. `rola sync` and `rola fetch` need the Vault.
7. Run `rola fetch` to refresh the read-only copy of the Vault's Layout and its index before reading upstream state; add `--with` to bring named content. An entry only the Vault holds is not added by fetch or sync; use `rola bring`.
8. Ownership follows every place a UUID sits, including tree positions. Ownership stays with this account unless you change it from another machine or an administrator intervenes. Trust the ownership that `rola status` and `rola entries` report locally.
9. Scripts read `--json` or `--format`. The default output is for people, may change, and shortens UUIDs and hashes.

# Learn more

`rola docs --search <TEXT>` searches the built-in book. The book is in English. When only one article matches, the command prints it. Add `--no-pager` when you capture the output:

```sh
rola docs --search --no-pager <TEXT>
```

`rola docs <ARTICLE>` prints a named article. Use it for concepts this skill does not cover. `rola <COMMAND> --help` lists the exact flags of one command.
