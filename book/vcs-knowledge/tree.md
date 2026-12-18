---
title: "About Tree Nodes"
description: "Introduces the nodes a tree version is made of, the versions a tree records in them, and what a reading of a tree costs"
keywords: concept, tree, node, structure, directory, RLTN, version, position, entry, projection, staging, ownership
---

# About Tree Nodes

A tree is a directory versioned as one file. What that version is written as is **nodes**: one node
per directory, holding the names directly under it and what each name leads to.

A node entry is one local name, not a path. A file entry holds its mode and the key of its content, a
directory entry holds the key of the child node, and a symbolic link entry holds its target. A
**position** holds the record of one version it pins, which is how a tree records a `Uuid` without a
Layout entry of its own. The root node alone carries the description of the version.

Because a directory entry names a child node by key, two directories with the same names and the same
content under them are **one node**: the same key names both, and a store keeps one copy.

## The break from the flat structure

A tree was once one flat structure object listing every path at once. This version writes nodes and
does not read that object: a version recorded by an earlier build is reported as unreadable, and the
work has to be recorded again. There is no migration, and no shape of the old object is accepted.

The objects that held old structures stay in a store until the collecting run's grace window has
passed, and are taken away after it. Nothing reads them.

## The bytes of a node

```text
magic "RLTN" | version u8 | flags u8 | [description key 32] | count u64
entry: kind u8 | name u32+utf8 | file: mode u8 + content key 32
                              | directory: child node key 32
                              | symlink: target u32+utf8
                              | position: target kind u8 | flags u8 | uuid 16 | version 32
                                          | projection key 32 | [pinned description key 32]
                                          | [owner u32+utf8] | description u32+utf8
                                          | [preference u32+utf8]
```

The entry kind is `1` for a file, `2` for a directory, `3` for a symbolic link and `4` for a
position. The format stays at version `1`: the frame and the entry layout did not change, and a reader
that knows only the first three kinds refuses a position as a malformed node rather than reading its
bytes as another kind.

A position's target kind is the Layout's own number, `file` or `tree`, and its projection is what the
pinned version projects to: a file's content key, or the root node key of a tree. The position's
flags name which optional parts follow: bit 0 is the owner, bit 1 is the preference and bit 2 is the
pinned description key. A flag outside those three is refused, and so is a file position that carries
a pinned description key. A position no account holds and one that prefers nothing are the same bytes
as any other of their shape. Its version is never the root version, and its projection is never no
key at all: neither is content a position could stand for.

A pinned tree version's root node names the version's description, which is not in the work. The
position keeps that key so a reading of the work rebuilds the root the version names and compares the
two: a file version's description is not a node, so only a position pinning a tree carries one.

The keys of a node are canonical. Names are one path component each, normalized, ordered by name,
and never repeated, and a node that is not canonical is refused rather than read. A reader also
refuses an unknown magic, an unknown version, an entry that is not what its kind is made of, and a
chain of nodes deeper than 1024, which no filesystem this build writes a tree on accepts.

The key of a node is the BLAKE3 hash of its bytes, and the key of the version's root node is what the
variant's `storage_hash` names. Children are written before the root, so a root a store can find is a
tree a store can read.

## What a position records

A position carries what a Layout entry records, because it has no Layout entry of its own. Its record
holds the `Uuid` the place follows, the target kind (`file` or `tree`), the owner when an account
holds it, the version it pins, its description, the chunking preference when one is set, and the
projection key. The record is part of the tree version: a change to an owner, a description or a
preference changes the bytes of the node and so the key of the tree version the position sits in.

A position is a leaf of its parent, so a path below it is refused, and a path is named once in a
tree. The same `Uuid` may sit at several paths of one tree, each path pinning its own version and
carrying its own record, and a `Uuid` may also sit at a path of the Layout and in any number of trees.
The target kind is the kind the entry's `Uuid` is recorded under.

The projection is what lets a reading reach content without the Layout's index. A file position
projects to a file's content key, and that key counts among the content of the tree. A tree position
projects to the root node key of the pinned tree, which names a node tree and is followed as nodes
rather than counted as content. Both are derived from the version a position pins when the position
is recorded, and both have to name something: the root version has no content, and no key at all is
not a projection.

## Reading a tree

A reader starts at the root key and follows one entry per path component, so reaching one path costs
the nodes on the way to it, not the whole tree. A subtree is read from the node that directory is. A
position pinning a tree reaches its nodes through the projection key, one directory at a time.

A reader that loads what a tree holds in full asks for the nodes in the same way: a node per
directory, each one a small object, and never a flattened list of paths.

A scan compares the work with the positions of the structure it reads. At a file position, a file
whose digest equals the projection is the position it was, and a file with another digest is a plain
file entry, which is how a reading says the position's work changed. At a tree position, the
directory under it is scanned into a structure and the root node of that structure is compared with
the projection; a directory that rebuilds the same root is the position, and one that does not stays
a directory of entries. The scan decides deeper positions first, so a position inside a position is
the one the outer reading sees. The positions of a pinned tree are read at their full paths before
the pinned tree is collapsed, so a tree target whose work still holds the positions it pins reads as
that position and not as a modified directory; staging a tree whose work matches what it records
stages nothing.

A tree status reports a path whose position was changed as a modified position with kind `entry`,
keeping the kind even when the work now reads as a file or a directory. `rola tree status`, and
`rola status` inside a tree, draw each change at a position as a line of its own: the path, the
`Uuid` it follows, the version it pins, what it targets and, when the staging area records a move,
the move. The `Uuid` and version are shown by their heads, eight and seven hexadecimal characters,
and those heads carry the identity and revision roles. A version update reads
`<uuid>@<old> -> <new>`, a `Uuid` update reads `<old> -> <new>@<version>`, and a new position
writes only its new `<uuid>@<version>`. `rola tree diff-stat` adds the same short identity to a
position's line.

A workspace status's structured answer carries `kind: "entry"`, the `uuid` the position follows, the
`version` it pins, the `target_kind` and, when the staging area records a move, an `update` with
`kind` `U` or `V` and the value before and after. The human workspace drawing lists each position
change under its tree's content line as `<path> (entry <uuid>@<version>, <change>)`, with the same
short heads and roles and a mark per change kind: green for a staged change, yellow for an unstaged
one, red for a deleted position and blue for a renamed one. When a position change is unstaged it
hints at `rola track <PATH>`, and `rola tree status` hints at it when the unstaged changes include
a position while still hinting at `rola tree add` only for plain work or untracked files.
`rola tree ls-tree` lists a position as `160000 entry <uuid>@<version>` and its path,
separated by a tab. A path naming a tree target position reads the structure the position pins in
`rola tree ls-tree` and its pinned description in `rola tree cat-desc`, the same as naming that
tree version's hash.

Naming a position in `rola status <PATH>` draws the chain it pins together with who holds it, while
a plain file inside a tree is still not a name of its own. The Desktop tree draws a position as a
leaf with its entry mark.

`rola tree add` skips a path whose work changed at an entry position, warning with the path, the
`Uuid` it follows and the version it pins, and hinting at `rola track <PATH>`; a changed position
inside a directory scope or a lost position under one is skipped the same way, and a position whose
work still matches what it pins is no change and no warning. Recording a new version for the
position is `rola track` on the path, and the tree's root for the version. `--force` stages the
changed position as the plain file or directory the work now reads as, which detaches the position.

## Staging a change to a position

A version command writes a position into the tree's staging area and leaves the tree version for a run
that names the tree's root. Beside the staged structure, the staging area keeps
`.rola-tree/staging/entries`, with one line for each path whose position differs between what the
tree records and what is staged:

```text
U\t<path>\t<old-uuid>\t<new-uuid>
V\t<path>\t<uuid>\t<old-key>\t<new-key>
```

`U` names a path that gained a position or whose `Uuid` changed. The old field is `-` when the path
held no position, and the new field is always a `Uuid`. `V` names a position of the same `Uuid` whose
pinned version moved, with the old and new keys in hex. Paths are tree-root relative, `/` separated,
and a backslash, a tab or a newline in a path is written `\\`, `\t` or `\n`.

The file lists one line per path, sorted by path, and a run that stages a structure against what the
tree records writes the staged structure and the file through one helper, which recomputes the file
from the two structures, so the two cannot come to say different things. A staged structure equal to
what the tree records stages nothing: the structure and its entry changes are removed. A staged
structure written without that recorded base leaves no record beside it. `rola tree reset` on named
paths rewrites the staged structure and recomputes the file from the recorded and the remaining
staged structure, so a partial reset keeps the `U` and `V` records of the paths it did not reset. A path that stopped being a
position writes no line, since the structure difference already says it, and a move to a new path
that held no position writes a `U` line for the new path. A change to only an owner or a description
moves neither the `Uuid` nor the version and writes no line. A missing or unreadable file is read as
naming no change, and a reading then falls back to the structure's own difference. The file is
removed when no position changed and leaves with the rest of the staging area.

## Aligning positions

`rola align` settles a path inside a tree as the position it is, reading the path from the Layout or
from the nearest tree's staged structure, or what that tree records when nothing is staged. A path
inside a position that pins a tree is followed into that tree's structure. The modes that act on one
path use the position's record: `--delete` takes a lost position out of the staging area, `--rename`
stages a move the reading found at its new path, `--break` takes the move back, `--move TO` moves the
position into the tree or Layout `TO` names, and the restore modes put back its move, content or
loss. A plain file inside a tree has neither a `Uuid` nor a version, so align refuses it and leaves
it to `tree add`, `track` or `fs-ops`. A position the ignore rules govern is refused unless
`--include-ignored` is given, and a removal already staged is put back by `--restore-delete` or
`--restore` before the tree version is recorded.

A position moved within its tree, to another tree or between a tree and the Layout keeps its record,
`Uuid` and version. A tree position moved out to the Layout becomes a Layout tree with a `.rola-tree`
mark, baseline and local id; a Layout tree moved into a tree becomes a position and its mark, baseline
and local id come off. A move onto a `Uuid` the destination already names is refused.

A tree reading pairs a lost position with an added path that carries the same record, or with an
added file whose digest is the position's projection, and pairs a lost tree position with an added
directory whose subtree rebuilds the pinned root. A position moved in the work or in the staging area
is therefore a rename, and the children of a moved tree position are not untracked. A position
inside a pinned tree is read and restored by the align modes, and moved with `--move TO`; the tree's
reading reports the pinned tree itself as modified, so `--rename` and `--break` settle positions the
tree holds directly. The tree's version is still committed by a run that names its root.

A run that settles a position writes each tree's staging state to the journal as a `tree_staged`
effect, holding the staged structure, the entry changes and the conflicts before and after the run,
and the files it rewrites under the path it named as file effects. `rola undo` restores that state
beside the Layout entries the run wrote, so a confirmed removal, a move or a rename leaves the
staging area as it was. `track`, `retrack`, `tweak`, `cut`, `collapse` and `fs-ops mv` or `cp` write
the same effect for the staging changes they make on tree entries, and a tree commit that clears the
staging records it too, so undo restores both the tree's Layout version and its staging. A file
whose work was never in the store is reported when undo cannot write it back, and the `.rola-tree`
mark a tree position gains or loses with the Layout is not put back by undo on its own.

## Refreshing positions

A Vault moves the version it holds for a `Uuid` without a tree hearing about it.
`rola tree refresh-entries` reads the head version of each position from the local Layout when the
Layout names a path for its `Uuid`, and from the copy of the Vault's Layout the last fetch left in
the Workspace otherwise. A local entry whose path was removed does not count as a head, so the copy
is read for it; a `Uuid` neither names is reported as unknown. A position whose version moved has the new version's content
written into the work and its record and projection written into the tree's staging area; the tree's
version is still committed by `rola track` on the root. When the local store does not hold the
content the position moves to, a refresh brings it from a bound Vault before writing the work, so an
ordinary `rola fetch` followed by a refresh writes the new content. A position whose work was changed
here is reported as blocked and left as it stands, and a `Uuid` the copy names no version for is
reported as unknown. Work changed at a position inside a pinned tree makes the pinned tree target
read modified, and every position under it is treated as blocked, so a refresh does not overwrite a
change inside a pinned tree. A refresh needs a tracked Vault and a copy fetched here.

A position pinning a tree is refreshed from the inside first: the version it pins is read as a
structure and the positions in that structure are refreshed in turn, even when the Vault's Layout
names no version for the outer position itself. A change there makes a version of the inner
structure and then a version of each structure that pins it, outward, so the operation needs an
account to name as the creator, and those versions say `refresh entries`. When nothing inside moved
and the Vault's Layout names no version for the outer position, the position is reported as unknown.

`rola sync` refreshes every tree the Layout names after a run whose direction includes down, so the
trees follow the versions the Layout moves to. `--skip-tree-entries` leaves the trees at the versions
they pin, and a dry run reports without refreshing. A blocked position is reported and not overwritten, and a tree
that cannot be refreshed is named with its error rather than as a blocked position, without stopping the run.

`rola retrack` on a position follows the Layout path rules: a missing file is restored to the target
version without `--force`, a `Uuid` target that no Layout names may name a position of a tree this
Layout names, a Layout path cannot switch to a target of another kind, and a pending merge for the
position refuses the run unless `--force` is given, with a forced run ending the merge.

## Creating and moving positions

`rola track <PATH>` on a path inside a tree records that path as a position of the tree: a plain file
becomes a new position with a `Uuid` and version of its own, and a path that is already a position
moves to the version the run records. A path inside a position pinning a tree makes a version of the
pinned tree first and moves the position to it. The record goes into the tree's staging area with the
change beside it, and the Layout gains no entry. A path inside a tree is read by that tree's own
`.rolaignore`, so naming an ignored path is refused unless `--include-ignored` is given, as
`tree status` and `align` read it. A plain directory inside a tree does not become a
position of its own in this version.

A path inside a tree that is not on disk is refused the way a missing Layout path is, and is not
folded to the tree above it; an existing plain file or directory keeps standing for the tree. `rola
track` checks the holder of every position it changes and of every position staged on top of a tree
version it commits, the same way it checks a Layout file: another account's holder refuses the run
and names the path, a position the Vault's copy names passes only when the copy says this account
holds it, and `--force` skips the check.

A tree path is split on `/` only: a file name component holding a backslash is refused by `tree add`,
`tree status` and `track` rather than read as a subdirectory, and a Layout path read from a disk
component holding one is refused as an invalid path. `LayoutPath::new` still reads `/` and `\` in a
command word as separators.

`rola bring <REF> <TREE-PATH>` lands a reference inside a tree the same way: the version's content is
written into the work, the record and projection are written into the tree's staging area, and the
Layout is left as it was. The landing is read against the tree's staged structure and the work before
anything is written, and a reference that would pin the tree holding the landing, or a tree above that
one, is refused.

`rola fs-ops mv` keeps a position's `Uuid` and version when it crosses between the Layout and a tree or
between two trees. A Layout tree entry that moves into a tree must have no staged work, and its
`.rola-tree` mark and staging area come off. A position pinning a tree that moves out to the Layout
leaves a `.rola-tree` mark, a baseline and a local id where it lands. A move into a tree is refused
when the source directory holds Layout entries other than the path being moved, and when a Layout tree
entry still has staged work. `rola fs-ops cp` copies the content and the record: the copy takes a new
`Uuid` unless `--keep-uuid` is given, and `--keep-uuid` needs a tree on one side. A kept `Uuid` the
Layout already names is refused where the copy lands at a path of the Layout. A tree copied or moved
into a tree stops being a tree of its own, and a tree position copied out to the Layout leaves a mark.
A position inside a tree that pins another tree is refused by `mv` at either end and by `cp` at the
destination before any work moves; `rola align --move` moves it. A destination a move or copy
involving a tree would overwrite is refused with exit code 111 before any work, staging or Layout
changes: a place of a tree already taken by its staged structure or by a file, directory or link on
disk, and a path of the Layout an entry already names when a tree position is the source.

`rola tree init` folds the Layout entries under a directory into the tree's first staged structure as
positions. An entry with a version becomes a position keeping its `Uuid`, its record and the key it
projects to. A file entry the Layout names no version for has nothing a position could pin: the Layout
stops naming it, and its work stays in the directory as unrecorded work. A directory that was a tree
of its own becomes a position pinning the version its mark stood for, and its `.rola-tree` mark,
baseline and staging area come off; a tree entry with no version stays a tree of its own, and what it
holds stays its own. A tree that still holds staged work is refused with exit code 96 before its mark
is taken. The Layout entries the positions replace are removed, and the staging area names each new
position as a `U` change. Removing a position that pins a tree takes its directory only with
`--recursive`; without it the removal is refused, and with it the work under the position goes with
it.

## Ownership and the Layout

The Layout a Workspace tracks is the record of who holds an entry, and the owner a position carries is
a copy of that answer written when the position was recorded or refreshed. A `Uuid` may sit at a
Layout path and at positions in any number of trees, the positions inside a pinned tree included, and
ownership is about every one of those places. `rola hold` and `rola giveup` resolve a path that names
a position inside a tree to that position, and a directory name brings in every position under it,
each its own `Uuid`.

A claim reads the version of the places the run named. Letting go, without `--force`, requires every
place of the `Uuid` to be at the version the Vault's Layout names and to hold only what the place
records; a place whose work changed refuses the run and is named. A file position's work is clean when
the file's digest is its projection, and a tree position's work is clean when its directory scans to
the structure its projection names. `--force` goes past the version and the work, and never past the
holder.

A `Uuid` that neither the Vault's Layout nor the local Layout names is held only by its tree
positions. Its record's owner is the cache ownership is judged against: the first position ordered by
tree path and then position path answers as the upstream entry, and `rola hold` and `rola giveup`
write the new owner into every occurrence's staging without a Vault exchange. The version gate
compares against that first position's version too. The Vault's Layout keeps Layout entries only, so
no pathless entry is created there for such a `Uuid`. Once either Layout names the `Uuid`, the Layout
entry answers as the upstream entry again.

What the Vault agrees to is written to every place afterwards: the fetched copy of the Layout for a
Layout path, and the staging area for each tree position. The tree's version is still the one a run
that names its root commits. A staged change to an owner alone is not work, so a handover of one's own
leaves a tree that still agrees with what it records. When a reading asks who holds an entry, the local
Layout answers first when it names the same `Uuid`, and the record a position carries answers
otherwise. The structured answer of a moving run lists every place the `Uuid` sat at as `occurrences`.

## Carrying positions

A position names a version and the content that version projects to, so anything that carries a tree
carries the position as well. The keys a chain collects walk each position's version chain, the content
a file position projects to, and the nodes and content of a tree position, with seen sets keeping a
position that points back at what was already walked from being followed for ever. Writing a tree back
writes a tree position's projection as the tree it names, and removes what an old projection named and
the new one does not, keeping work neither projection named. A bring of a structure asks for the
content each position it reaches names.

A collecting run keeps the version each position pins, so its index objects and the content it names
stay live with the tree. An existence check follows the positions as well: a tree whose pinned content
is missing from the store answers as not held.

The Vault validates a tree version before writing it: every position it reaches must have its
version chain in the Vault's index and its content in the Vault's store, and a missing object
refuses the write as ungrounded without changing the Layout. A changed position another account
holds is refused unless the caller administrates the Vault; the Vault's Layout entry for the
position's `Uuid` answers first, then the old position at the same path, then the new record's
owner. `rola sync` checks the same closure locally before publishing, marks a tree whose local
chain or content is incomplete as `ungrounded`, refuses a position another account holds, and
requires a changed pin to descend from the old one at the same path or the Vault's Layout version,
or the tree needs `--force` as `diverged`.

## Where nodes are kept

Nodes live in a store as their own kind of entry, a `tree-index` pack, apart from the objects a file
stands for and the manifests that cut one. A walk of the trees reads one kind, and a collecting run
marks nodes and content in separate sets, so neither is mistaken for the other.

A staged tree is the same shape: the staging area writes the nodes a commit would record, beside the
position changes the staged structure cannot say on its own, and a baseline keeps only the version and
the root key, so a reading of what was recorded goes to the store rather than to a second copy beside
the work.
