---
title: "About Tree Nodes"
description: "Introduces the nodes a tree version is made of, and what a reading of a tree costs"
keywords: concept, tree, node, structure, directory, RLTN, version
---

# About Tree Nodes

A tree is a directory versioned as one file. What that version is written as is **nodes**: one node
per directory, holding the names directly under it and what each name leads to.

A node entry is one local name, not a path. A file entry holds its mode and the key of its content, a
directory entry holds the key of the child node, and a symbolic link entry holds its target. The root
node alone carries the description of the version.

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
```

The keys of a node are canonical. Names are one path component each, normalized, ordered by name,
and never repeated, and a node that is not canonical is refused rather than read. A reader also
refuses an unknown magic, an unknown version, an entry that is not what its kind is made of, and a
chain of nodes deeper than 1024, which no filesystem this build writes a tree on accepts.

The key of a node is the BLAKE3 hash of its bytes, and the key of the version's root node is what the
variant's `storage_hash` names. Children are written before the root, so a root a store can find is a
tree a store can read.

## Reading a tree

A reader starts at the root key and follows one entry per path component, so reaching one path costs
the nodes on the way to it, not the whole tree. A subtree is read from the node that directory is.

A reader that loads what a tree holds in full asks for the nodes in the same way: a node per
directory, each one a small object, and never a flattened list of paths.

## Where nodes are kept

Nodes live in a store as their own kind of entry, a `tree-index` pack, apart from the objects a file
stands for and the manifests that cut one. A walk of the trees reads one kind, and a collecting run
marks nodes and content in separate sets, so neither is mistaken for the other.

A staged tree is the same shape: the staging area writes the nodes a commit would record, and a
baseline keeps only the version and the root key, so a reading of what was recorded goes to the store
rather than to a second copy beside the work.
