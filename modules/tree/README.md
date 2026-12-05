# rorolala-tree

## Introduction

A directory versioned as one file: the nodes a tree version is made of, the projection that names its paths, and the reading, staging, status and merge a tree needs to produce it.

## Boundary

It owns the node format (`RLTN`), the canonical order inside one directory, the `.rolaignore` files a tree reads, the baseline record that keeps a version, its root key and the recorded structure, its staging area, the scan that turns work into a structure, the path by path merge, and the status between those. It does not own the Layout that names the tree, which is `modules/layout`'s, the index the version is written into, which is `modules/vcs`'s, or the store the nodes are kept in, which is `modules/storage`'s. The digest cache and diff it borrows are `modules/workspace-analyze`'s, and the commands that drive it live in `app/`.
