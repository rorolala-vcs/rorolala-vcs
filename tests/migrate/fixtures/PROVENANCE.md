# Where `old-tree-workspace` came from

It was recorded by the program of the commit before the tree became nodes, `ef8bd4d`, with:

```sh
rola init
mkdir models
printf 'hero\n'    > models/hero.psd
printf 'villain\n' > models/villain.psd
mkdir models/rig
printf 'rig\n'     > models/rig/arm.ma
rola tree init models
rola tree add models
rola track models --message first --no-editor
```

Every file under `old-tree-workspace/` is what that run wrote, copied as it was. `.rola/` holds the
Workspace, `models/` holds the work and the tree's own `.rola-tree`, whose `base/tree` is the flat
`RLTR` structure. The store keeps that structure as an object of its own,
`obj/48/23/4823a18a9a65428f46feae3245719d49331aa7af378c0c84ff942da40ff35f2a`. Nothing was edited
by hand, and nothing was added: a Workspace's work is everything beside `.rola/`, so a note kept
inside it would be work the recorded tree does not hold.

`tests/migrate` pins what the migration has to hold: the Version the entry names, the Version it is
moved to, the root node, and the content each path holds are written down in the suite.
