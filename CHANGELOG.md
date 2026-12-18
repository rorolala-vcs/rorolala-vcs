# CHANGELOG

This document records all Changelog entries for Rorolala VCS starting from 0.1.0, managed by the `cargo changelog` command built into this project.

# 0.5.0 (Unreleased)

## Bugfix

1. **\[BREAKING!\]** [`utils`] [`location`] [`marker`] Read a directory holding a Workspace as the Workspace wherever a place is found. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-utils-location-marker-read-a-directory-holding-a-workspace-as-the-workspace-wherever-a-place-is-found)
2. [`app`] [`rola`] Preserve leading `..` in path arguments. [See details](dev/CHANGELOG-DETAILS.md#2-app-rola-preserve-leading--in-path-arguments)
3. [`app`] [`rola`] [`bring`] Let a pattern at the top of a Vault's Layout name the directories it holds, so `rola bring '*' .` brings everything. [See details](dev/CHANGELOG-DETAILS.md#3-app-rola-bring-let-a-pattern-at-the-top-of-a-vaults-layout-name-the-directories-it-holds-so-rola-bring---brings-everything)
4. [`app`] [`rola`] [`cut`] Name the new Uuid in cut results. [See details](dev/CHANGELOG-DETAILS.md#4-app-rola-cut-name-the-new-uuid-in-cut-results)
5. [`app`] [`rola`] [`layout`] Show an unbound Layout entry at no path as empty. [See details](dev/CHANGELOG-DETAILS.md#5-app-rola-layout-show-an-unbound-layout-entry-at-no-path-as-empty)
6. [`app`] [`rola`] [`retrack`] Say which way a retrack moved a version. [See details](dev/CHANGELOG-DETAILS.md#6-app-rola-retrack-say-which-way-a-retrack-moved-a-version)
7. [`app`] [`rola`] [`status`] Call a tree an entry in status. [See details](dev/CHANGELOG-DETAILS.md#7-app-rola-status-call-a-tree-an-entry-in-status)
8. [`app`] [`rola`] [`track`] Refuse to open the editor in a run that is not at a terminal. [See details](dev/CHANGELOG-DETAILS.md#8-app-rola-track-refuse-to-open-the-editor-in-a-run-that-is-not-at-a-terminal)
9. [`app`] [`rola`] [`track`] Remove the editing sheet after a record. [See details](dev/CHANGELOG-DETAILS.md#9-app-rola-track-remove-the-editing-sheet-after-a-record)
10. [`app`] [`rola`] [`tree`] Read a tree target path in tree ls-tree and tree cat-desc. [See details](dev/CHANGELOG-DETAILS.md#10-app-rola-tree-read-a-tree-target-path-in-tree-ls-tree-and-tree-cat-desc)
11. [`app`] [`rola`] [`tweak`] Refuse a Workspace root that is not a tree in tweak. [See details](dev/CHANGELOG-DETAILS.md#11-app-rola-tweak-refuse-a-workspace-root-that-is-not-a-tree-in-tweak)
12. [`app`] [`rola`] [`vcs-index`] Name each version hash in ls-versions JSON. [See details](dev/CHANGELOG-DETAILS.md#12-app-rola-vcs-index-name-each-version-hash-in-ls-versions-json)
13. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Keep a branch merged more than once on one lane in the Compat view. [See details](dev/CHANGELOG-DETAILS.md#13-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-keep-a-branch-merged-more-than-once-on-one-lane-in-the-compat-view)
14. [`librorolala`] [`write`] Treat tree positions like Layout entries in hold, giveup, track and retrack. [See details](dev/CHANGELOG-DETAILS.md#14-librorolala-write-treat-tree-positions-like-layout-entries-in-hold-giveup-track-and-retrack)
15. [`modules`] [`layout`] Refuse a backslash in a path component read from disk. [See details](dev/CHANGELOG-DETAILS.md#15-modules-layout-refuse-a-backslash-in-a-path-component-read-from-disk)
16. [`modules`] [`plinth-host`] [`plugins`] Skip a plugin the file names that discovery does not find. [See details](dev/CHANGELOG-DETAILS.md#16-modules-plinth-host-plugins-skip-a-plugin-the-file-names-that-discovery-does-not-find)
17. [`modules`] [`rola-plus-plus`] [`layout`] Read a fetched Vault Layout copy again from the C++ layer. [See details](dev/CHANGELOG-DETAILS.md#17-modules-rola-plus-plus-layout-read-a-fetched-vault-layout-copy-again-from-the-c-layer)
18. [`modules`] [`storage`] [`fsck`] Read tree nodes in a full fsck check. [See details](dev/CHANGELOG-DETAILS.md#18-modules-storage-fsck-read-tree-nodes-in-a-full-fsck-check)
19. [`modules`] [`workspace-analyze`] [`cache`] Tell a changed file by its change time and identity in the digest cache. [See details](dev/CHANGELOG-DETAILS.md#19-modules-workspace-analyze-cache-tell-a-changed-file-by-its-change-time-and-identity-in-the-digest-cache)
20. [`utils`] [`cli-theme`] [`palette`] Draw named colors in the Pretty theme from the terminal palette. [See details](dev/CHANGELOG-DETAILS.md#20-utils-cli-theme-palette-draw-named-colors-in-the-pretty-theme-from-the-terminal-palette)
21. [`utils`] [`cli-theme`] [`theme`] Lower Pretty on an explicit color depth. [See details](dev/CHANGELOG-DETAILS.md#21-utils-cli-theme-theme-lower-pretty-on-an-explicit-color-depth)

## Optimized

1. [`app`] [`rola`] Make the common commands stop repeating scans, hashes and cache writes. [See details](dev/CHANGELOG-DETAILS.md#1-app-rola-make-the-common-commands-stop-repeating-scans-hashes-and-cache-writes)
2. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Write the Tree dock's description when the keyboard leaves it. [See details](dev/CHANGELOG-DETAILS.md#2-app-rorolaladesktop-plugins-rorolala-vcs-write-the-tree-docks-description-when-the-keyboard-leaves-it)
3. [`librorolala`] [`write`] Reuse readings and opened resources in the write flows. [See details](dev/CHANGELOG-DETAILS.md#3-librorolala-write-reuse-readings-and-opened-resources-in-the-write-flows)
4. [`librorolala`] [`write`] [`align`] Skip the files a tree restore already holds. [See details](dev/CHANGELOG-DETAILS.md#4-librorolala-write-align-skip-the-files-a-tree-restore-already-holds)
5. [`modules`] [`chunking`] [`chunk`] Cut content with a table-driven normalized gear hash. [See details](dev/CHANGELOG-DETAILS.md#5-modules-chunking-chunk-cut-content-with-a-table-driven-normalized-gear-hash)
6. [`modules`] [`daemon`] Ask a Vault for presence by key and compare index summaries before exchanging keys. [See details](dev/CHANGELOG-DETAILS.md#6-modules-daemon-ask-a-vault-for-presence-by-key-and-compare-index-summaries-before-exchanging-keys)
7. [`modules`] [`layout`] Open only the shards a Layout holds and compact past the threshold on a write. [See details](dev/CHANGELOG-DETAILS.md#7-modules-layout-open-only-the-shards-a-layout-holds-and-compact-past-the-threshold-on-a-write)
8. [`modules`] [`status`] Read status against one fetched copy and one standing walk. [See details](dev/CHANGELOG-DETAILS.md#8-modules-status-read-status-against-one-fetched-copy-and-one-standing-walk)
9. [`modules`] [`tree`] Read a tree's rules, work and nodes in one pass. [See details](dev/CHANGELOG-DETAILS.md#9-modules-tree-read-a-trees-rules-work-and-nodes-in-one-pass)
10. [`modules`] [`workspace-analyze`] Read only what a tree comparison needs. [See details](dev/CHANGELOG-DETAILS.md#10-modules-workspace-analyze-read-only-what-a-tree-comparison-needs)

## Feature

1. **\[BREAKING!\]** [`app`] [`rola`] Draw query results as tables with short, colored identifiers. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rola-draw-query-results-as-tables-with-short-colored-identifiers)
2. **\[BREAKING!\]** [`app`] [`rola`] Draw version chains as compact lanes with source capsules. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-app-rola-draw-version-chains-as-compact-lanes-with-source-capsules)
3. **\[BREAKING!\]** [`app`] [`rola`] [`fs-ops`] Leave a Workspace's `.rola` data out of fs-ops. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-app-rola-fs-ops-leave-a-workspaces-rola-data-out-of-fs-ops)
4. **\[BREAKING!\]** [`app`] [`rola`] [`layout`] Replace the `truth@VAULT` Layout name with `--remote`, and read a Vault's copy by the Vault. [See details](dev/CHANGELOG-DETAILS.md#4-breaking-app-rola-layout-replace-the-truthvault-layout-name-with---remote-and-read-a-vaults-copy-by-the-vault)
5. **\[BREAKING!\]** [`librorolala`] [`write`] [`sync`] Carry the rewind-all switch across the C ABI and the bindings. [See details](dev/CHANGELOG-DETAILS.md#5-breaking-librorolala-write-sync-carry-the-rewind-all-switch-across-the-c-abi-and-the-bindings)
6. **\[BREAKING!\]** [`modules`] [`protocol`] Negotiate action versions and state the model version of a store and a Layout. [See details](dev/CHANGELOG-DETAILS.md#6-breaking-modules-protocol-negotiate-action-versions-and-state-the-model-version-of-a-store-and-a-layout)
7. [`app`] [`rola`] Adjust the history of a place inside a tree. [See details](dev/CHANGELOG-DETAILS.md#7-app-rola-adjust-the-history-of-a-place-inside-a-tree)
8. [`app`] [`rola`] Make the Workspace root a tree with local refs. [See details](dev/CHANGELOG-DETAILS.md#8-app-rola-make-the-workspace-root-a-tree-with-local-refs)
9. [`app`] [`rola`] Name status rows by version hash and accept them in bring --join. [See details](dev/CHANGELOG-DETAILS.md#9-app-rola-name-status-rows-by-version-hash-and-accept-them-in-bring---join)
10. [`app`] [`rola`] See every place a `Uuid` sits before its ownership moves. [See details](dev/CHANGELOG-DETAILS.md#10-app-rola-see-every-place-a-uuid-sits-before-its-ownership-moves)
11. [`app`] [`rola`] [`align`] Settle tree positions with rola align. [See details](dev/CHANGELOG-DETAILS.md#11-app-rola-align-settle-tree-positions-with-rola-align)
12. [`app`] [`rola`] [`bring`] Bring a place inside a tree with rola bring. [See details](dev/CHANGELOG-DETAILS.md#12-app-rola-bring-bring-a-place-inside-a-tree-with-rola-bring)
13. [`app`] [`rola`] [`fs-ops`] Move and copy places trees hold with rola fs-ops. [See details](dev/CHANGELOG-DETAILS.md#13-app-rola-fs-ops-move-and-copy-places-trees-hold-with-rola-fs-ops)
14. [`app`] [`rola`] [`logging`] Add runtime logs with level colours. [See details](dev/CHANGELOG-DETAILS.md#14-app-rola-logging-add-runtime-logs-with-level-colours)
15. [`app`] [`rola`] [`retrack`] Move a place inside a tree back with rola retrack. [See details](dev/CHANGELOG-DETAILS.md#15-app-rola-retrack-move-a-place-inside-a-tree-back-with-rola-retrack)
16. [`app`] [`rola`] [`skills`] Add `rola skills` to install and remove the bundled skills. [See details](dev/CHANGELOG-DETAILS.md#16-app-rola-skills-add-rola-skills-to-install-and-remove-the-bundled-skills)
17. [`app`] [`rola`] [`status`] Add `--no-cache` to `rola status`. [See details](dev/CHANGELOG-DETAILS.md#17-app-rola-status-add---no-cache-to-rola-status)
18. [`app`] [`rola`] [`status`] Draw `rola status` findings with bright symbols and whole-line merge errors. [See details](dev/CHANGELOG-DETAILS.md#18-app-rola-status-draw-rola-status-findings-with-bright-symbols-and-whole-line-merge-errors)
19. [`app`] [`rola`] [`status`] Present positions as their own changes in tree status. [See details](dev/CHANGELOG-DETAILS.md#19-app-rola-status-present-positions-as-their-own-changes-in-tree-status)
20. [`app`] [`rola`] [`support`] Add `rola support` to print what this build reads and what the place states. [See details](dev/CHANGELOG-DETAILS.md#20-app-rola-support-add-rola-support-to-print-what-this-build-reads-and-what-the-place-states)
21. [`app`] [`rola`] [`sync`] Publish a version behind the Vault's with `rola sync --rewind-path` and `--rewind-all`. [See details](dev/CHANGELOG-DETAILS.md#21-app-rola-sync-publish-a-version-behind-the-vaults-with-rola-sync---rewind-path-and---rewind-all)
22. [`app`] [`rola`] [`sync`] Refresh the trees a Layout names when a sync moves down. [See details](dev/CHANGELOG-DETAILS.md#22-app-rola-sync-refresh-the-trees-a-layout-names-when-a-sync-moves-down)
23. [`app`] [`rola`] [`track`] Record a place inside a tree with rola track. [See details](dev/CHANGELOG-DETAILS.md#23-app-rola-track-record-a-place-inside-a-tree-with-rola-track)
24. [`app`] [`rola`] [`tree`] Draw `rola tree status` with the symbols, counts and hints of `rola status`. [See details](dev/CHANGELOG-DETAILS.md#24-app-rola-tree-draw-rola-tree-status-with-the-symbols-counts-and-hints-of-rola-status)
25. [`app`] [`rola`] [`tree`] Fold what a directory holds into the tree's places. [See details](dev/CHANGELOG-DETAILS.md#25-app-rola-tree-fold-what-a-directory-holds-into-the-trees-places)
26. [`app`] [`rola`] [`tree`] Refresh the entries a tree records with rola tree refresh-entries. [See details](dev/CHANGELOG-DETAILS.md#26-app-rola-tree-refresh-the-entries-a-tree-records-with-rola-tree-refresh-entries)
27. [`app`] [`rola-daemon`] [`cfg`] Add `rola-daemon cfg` to read and change the machine's preferences. [See details](dev/CHANGELOG-DETAILS.md#27-app-rola-daemon-cfg-add-rola-daemon-cfg-to-read-and-change-the-machines-preferences)
28. [`app`] [`rola-daemon`] [`web`] Serve a read-only web view of the registered Vaults. [See details](dev/CHANGELOG-DETAILS.md#28-app-rola-daemon-web-serve-a-read-only-web-view-of-the-registered-vaults)
29. [`app`] [`rola-daemon-gui`] [`preferences`] Add a Preferences page to the window over the daemon. [See details](dev/CHANGELOG-DETAILS.md#29-app-rola-daemon-gui-preferences-add-a-preferences-page-to-the-window-over-the-daemon)
30. [`app`] [`rola-migrate`] Add `rola-migrate`, the program a migration tool ships as. [See details](dev/CHANGELOG-DETAILS.md#30-app-rola-migrate-add-rola-migrate-the-program-a-migration-tool-ships-as)
31. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Mark a tree's positions as entries in the Desktop tree. [See details](dev/CHANGELOG-DETAILS.md#31-app-rorolaladesktop-plugins-rorolala-vcs-mark-a-trees-positions-as-entries-in-the-desktop-tree)
32. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`sync`] Rewind every held entry from the Overview's sync strip with Shift. [See details](dev/CHANGELOG-DETAILS.md#32-app-rorolaladesktop-plugins-rorolala-vcs-sync-rewind-every-held-entry-from-the-overviews-sync-strip-with-shift)
33. [`librorolala`] [`tree`] Carry a tree's positions across the C ABI. [See details](dev/CHANGELOG-DETAILS.md#33-librorolala-tree-carry-a-trees-positions-across-the-c-abi)
34. [`librorolala`] [`write`] [`entry`] Read and write a place inside a tree. [See details](dev/CHANGELOG-DETAILS.md#34-librorolala-write-entry-read-and-write-a-place-inside-a-tree)
35. [`librorolala`] [`write`] [`journal`] Record a tree's staging in the journal so undo puts it back. [See details](dev/CHANGELOG-DETAILS.md#35-librorolala-write-journal-record-a-trees-staging-in-the-journal-so-undo-puts-it-back)
36. [`librorolala`] [`write`] [`sync`] Carry and put back what the positions in a tree pin. [See details](dev/CHANGELOG-DETAILS.md#36-librorolala-write-sync-carry-and-put-back-what-the-positions-in-a-tree-pin)
37. [`librororala`] [`write`] Guard tree positions in tree add, status and sync. [See details](dev/CHANGELOG-DETAILS.md#37-librororala-write-guard-tree-positions-in-tree-add-status-and-sync)
38. [`modules`] [`chunking`] [`chunk`] Cut UTF-16 and UTF-32 text at their line ends. [See details](dev/CHANGELOG-DETAILS.md#38-modules-chunking-chunk-cut-utf-16-and-utf-32-text-at-their-line-ends)
39. [`modules`] [`chunking`] [`policies`] Add the maya-binary-basic chunking policy. [See details](dev/CHANGELOG-DETAILS.md#39-modules-chunking-policies-add-the-maya-binary-basic-chunking-policy)
40. [`modules`] [`chunking`] [`policy`] Recognize a chunking policy by its content signature. [See details](dev/CHANGELOG-DETAILS.md#40-modules-chunking-policy-recognize-a-chunking-policy-by-its-content-signature)
41. [`modules`] [`daemon`] [`preference`] Give the daemon a preference schema, a default localhost Vault and automatic creation. [See details](dev/CHANGELOG-DETAILS.md#41-modules-daemon-preference-give-the-daemon-a-preference-schema-a-default-localhost-vault-and-automatic-creation)
42. [`modules`] [`status`] Let a status reading choose whether it writes the analysis cache. [See details](dev/CHANGELOG-DETAILS.md#42-modules-status-let-a-status-reading-choose-whether-it-writes-the-analysis-cache)
43. [`modules`] [`storage`] [`choice`] Choose the fallback cut from sampled content and size. [See details](dev/CHANGELOG-DETAILS.md#43-modules-storage-choice-choose-the-fallback-cut-from-sampled-content-and-size)
44. [`modules`] [`tree`] Record positions in a tree as a fourth node kind. [See details](dev/CHANGELOG-DETAILS.md#44-modules-tree-record-positions-in-a-tree-as-a-fourth-node-kind)
45. [`modules`] [`tree`] [`status`] Read a moved position as a rename in tree status. [See details](dev/CHANGELOG-DETAILS.md#45-modules-tree-status-read-a-moved-position-as-a-rename-in-tree-status)
46. [`utils`] [`cli-theme`] Add semantic roles and a table drawing to the CLI theme. [See details](dev/CHANGELOG-DETAILS.md#46-utils-cli-theme-add-semantic-roles-and-a-table-drawing-to-the-cli-theme)

## Refactor

1. **\[BREAKING!\]** [`modules`] [`plinth-host`] Extract the desktop host into the Plinth framework. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-modules-plinth-host-extract-the-desktop-host-into-the-plinth-framework)
2. **\[BREAKING!\]** [`modules`] [`tree`] Record a tree as nodes and refuse the flat structure. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-modules-tree-record-a-tree-as-nodes-and-refuse-the-flat-structure)
3. **\[BREAKING!\]** [`utils`] Name the desktop tools under Plinth. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-utils-name-the-desktop-tools-under-plinth)
4. [`app`] [`rola`] Summarise write command results as counts. [See details](dev/CHANGELOG-DETAILS.md#4-app-rola-summarise-write-command-results-as-counts)
5. [`app`] [`rola`] [`help`] Draw rola's command help from usage language documents. [See details](dev/CHANGELOG-DETAILS.md#5-app-rola-help-draw-rolas-command-help-from-usage-language-documents)
6. [`app`] [`rola`] [`track`] Write the track editing sheet as a group line and path lines. [See details](dev/CHANGELOG-DETAILS.md#6-app-rola-track-write-the-track-editing-sheet-as-a-group-line-and-path-lines)
7. [`app`] [`rola-daemon`] [`help`] Draw rola-daemon's command help from usage language documents. [See details](dev/CHANGELOG-DETAILS.md#7-app-rola-daemon-help-draw-rola-daemons-command-help-from-usage-language-documents)
8. [`app`] [`ROLALauncher`] [`interface`] Draw the launcher in the Desktop's dock furniture. [See details](dev/CHANGELOG-DETAILS.md#8-app-rolalauncher-interface-draw-the-launcher-in-the-desktops-dock-furniture)

# 0.4.0 (2026-11-30)

## Bugfix

1. **\[BREAKING!\]** [`app`] [`rola`] [`fs-ops`] Read a directory destination as the place a path is put. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rola-fs-ops-read-a-directory-destination-as-the-place-a-path-is-put)
2. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`contract`] Let the input method reach a field bubble. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-app-rorolaladesktop-contract-let-the-input-method-reach-a-field-bubble)
3. [`app`] [`rola`] [`retrack`] Answer a retrack with no earlier version instead of panicking. [See details](dev/CHANGELOG-DETAILS.md#3-app-rola-retrack-answer-a-retrack-with-no-earlier-version-instead-of-panicking)
4. [`app`] [`rola`] [`tree`] Read a short hash in the tree commands that name a version. [See details](dev/CHANGELOG-DETAILS.md#4-app-rola-tree-read-a-short-hash-in-the-tree-commands-that-name-a-version)
5. [`app`] [`RorolalaDesktop`] [`docking`] Give a dock's header strip back when the dock leaves its group. [See details](dev/CHANGELOG-DETAILS.md#5-app-rorolaladesktop-docking-give-a-docks-header-strip-back-when-the-dock-leaves-its-group)
6. [`app`] [`RorolalaDesktop`] [`hosting`] Ask a question once, after the keys that asked it are up. [See details](dev/CHANGELOG-DETAILS.md#6-app-rorolaladesktop-hosting-ask-a-question-once-after-the-keys-that-asked-it-are-up)
7. [`app`] [`RorolalaDesktop`] [`plugins`] Follow the chosen file across the tree, the listing and the Version Graph. [See details](dev/CHANGELOG-DETAILS.md#7-app-rorolaladesktop-plugins-follow-the-chosen-file-across-the-tree-the-listing-and-the-version-graph)
8. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Ask a row again when the answers behind it were let go of. [See details](dev/CHANGELOG-DETAILS.md#8-app-rorolaladesktop-plugins-file-system-ask-a-row-again-when-the-answers-behind-it-were-let-go-of)
9. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Stand a place's tile on the plate a file's stands on. [See details](dev/CHANGELOG-DETAILS.md#9-app-rorolaladesktop-plugins-file-system-stand-a-places-tile-on-the-plate-a-files-stands-on)
10. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`icons`] Give a tile the room its badges stand in. [See details](dev/CHANGELOG-DETAILS.md#10-app-rorolaladesktop-plugins-file-system-icons-give-a-tile-the-room-its-badges-stand-in)
11. [`app`] [`RorolalaDesktop`] [`theme`] Square the top-level menu's corners. [See details](dev/CHANGELOG-DETAILS.md#11-app-rorolaladesktop-theme-square-the-top-level-menus-corners)
12. [`librorolala`] [`fetch`] Let a bring finish offline from content the store already holds. [See details](dev/CHANGELOG-DETAILS.md#12-librorolala-fetch-let-a-bring-finish-offline-from-content-the-store-already-holds)
13. [`librorolala`] [`write`] [`sync`] Write a tree's work when a sync pulls its version. [See details](dev/CHANGELOG-DETAILS.md#13-librorolala-write-sync-write-a-trees-work-when-a-sync-pulls-its-version)
14. [`librorolala`] [`write`] [`track`] Refuse a tree another account holds, as a file is refused. [See details](dev/CHANGELOG-DETAILS.md#14-librorolala-write-track-refuse-a-tree-another-account-holds-as-a-file-is-refused)
15. [`modules`] [`rola-sharp`] Locate accounts and members without a Vault. [See details](dev/CHANGELOG-DETAILS.md#15-modules-rola-sharp-locate-accounts-and-members-without-a-vault)

## Optimized

1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] Stop reading and drawing every view when a window comes back. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rorolaladesktop-stop-reading-and-drawing-every-view-when-a-window-comes-back)
2. **\[BREAKING!\]** [`modules`] [`daemon`] [`sync_all`] Name the window storage sync-all is to carry with. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-modules-daemon-sync_all-name-the-window-storage-sync-all-is-to-carry-with)
3. [`app`] [`RorolalaDesktop`] Draw a large directory, the Version Graph and the terminal with less work. [See details](dev/CHANGELOG-DETAILS.md#3-app-rorolaladesktop-draw-a-large-directory-the-version-graph-and-the-terminal-with-less-work)
4. [`app`] [`RorolalaDesktop`] Make dock dragging and startup do less work. [See details](dev/CHANGELOG-DETAILS.md#4-app-rorolaladesktop-make-dock-dragging-and-startup-do-less-work)
5. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Redraw a dock once for a change instead of once per event. [See details](dev/CHANGELOG-DETAILS.md#5-app-rorolaladesktop-plugins-file-system-redraw-a-dock-once-for-a-change-instead-of-once-per-event)
6. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Leave the views alone when a background fetch changes nothing. [See details](dev/CHANGELOG-DETAILS.md#6-app-rorolaladesktop-plugins-rorolala-vcs-leave-the-views-alone-when-a-background-fetch-changes-nothing)
7. [`modules`] [`daemon`] [`sync_storage`] Read a content's chunks with the window in flight again. [See details](dev/CHANGELOG-DETAILS.md#7-modules-daemon-sync_storage-read-a-contents-chunks-with-the-window-in-flight-again)
8. [`modules`] [`storage`] [`content`] Publish a content into packs instead of a file apiece. [See details](dev/CHANGELOG-DETAILS.md#8-modules-storage-content-publish-a-content-into-packs-instead-of-a-file-apiece)
9. [`modules`] [`storage`] [`read`] Read content through memory mappings instead of copying it. [See details](dev/CHANGELOG-DETAILS.md#9-modules-storage-read-read-content-through-memory-mappings-instead-of-copying-it)

## Feature

1. **\[BREAKING!\]** [`app`] [`rola`] Write list answers as JSON Lines under --json. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rola-write-list-answers-as-json-lines-under---json)
2. **\[BREAKING!\]** [`app`] [`rola`] [`fs-ops`] Copying a path records the copy in the Layout. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-app-rola-fs-ops-copying-a-path-records-the-copy-in-the-layout)
3. **\[BREAKING!\]** [`modules`] [`daemon`] [`actions`] Carry one direction in a full store or index sync. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-modules-daemon-actions-carry-one-direction-in-a-full-store-or-index-sync)
4. [`app`] [`rola`] Draw the unjoined variants in the chain behind --show-unjoined-variants. [See details](dev/CHANGELOG-DETAILS.md#4-app-rola-draw-the-unjoined-variants-in-the-chain-behind---show-unjoined-variants)
5. [`app`] [`rola`] Draw the version chain as one row per variant. [See details](dev/CHANGELOG-DETAILS.md#5-app-rola-draw-the-version-chain-as-one-row-per-variant)
6. [`app`] [`rola`] Stop a running write with Ctrl+C. [See details](dev/CHANGELOG-DETAILS.md#6-app-rola-stop-a-running-write-with-ctrlc)
7. [`app`] [`rola`] [`collapse`] Add collapse, folding the local versions above the origin into one. [See details](dev/CHANGELOG-DETAILS.md#7-app-rola-collapse-add-collapse-folding-the-local-versions-above-the-origin-into-one)
8. [`app`] [`rola`] [`cut`] Add cut, starting a file's history anew at a kept version. [See details](dev/CHANGELOG-DETAILS.md#8-app-rola-cut-add-cut-starting-a-files-history-anew-at-a-kept-version)
9. [`app`] [`rola`] [`fetch`] Bring the Vault's index with a fetch. [See details](dev/CHANGELOG-DETAILS.md#9-app-rola-fetch-bring-the-vaults-index-with-a-fetch)
10. [`app`] [`rola`] [`fetch`] Fetch the content of entries, variants and versions with rola fetch --with. [See details](dev/CHANGELOG-DETAILS.md#10-app-rola-fetch-fetch-the-content-of-entries-variants-and-versions-with-rola-fetch---with)
11. [`app`] [`rola`] [`fsck`] Add fsck to check that the store holds together. [See details](dev/CHANGELOG-DETAILS.md#11-app-rola-fsck-add-fsck-to-check-that-the-store-holds-together)
12. [`app`] [`rola`] [`layout`] Archive a path under @/removed/ with layout path remove --soft. [See details](dev/CHANGELOG-DETAILS.md#12-app-rola-layout-archive-a-path-under-removed-with-layout-path-remove---soft)
13. [`app`] [`rola`] [`opslog`] Add opslog, listing the operations a Workspace recorded. [See details](dev/CHANGELOG-DETAILS.md#13-app-rola-opslog-add-opslog-listing-the-operations-a-workspace-recorded)
14. [`app`] [`rola`] [`status`] Show how many entries are ahead, behind or apart in status. [See details](dev/CHANGELOG-DETAILS.md#14-app-rola-status-show-how-many-entries-are-ahead-behind-or-apart-in-status)
15. [`app`] [`rola`] [`status`] Tell a change nobody holds from one another account holds. [See details](dev/CHANGELOG-DETAILS.md#15-app-rola-status-tell-a-change-nobody-holds-from-one-another-account-holds)
16. [`app`] [`rola`] [`storage`] Let storage sync-all carry one direction. [See details](dev/CHANGELOG-DETAILS.md#16-app-rola-storage-let-storage-sync-all-carry-one-direction)
17. [`app`] [`rola`] [`tweak`] Add tweak, adjusting a chain's history and rebuilding what follows. [See details](dev/CHANGELOG-DETAILS.md#17-app-rola-tweak-add-tweak-adjusting-a-chains-history-and-rebuilding-what-follows)
18. [`app`] [`rola`] [`undo`] Add undo, putting back what the last operations changed. [See details](dev/CHANGELOG-DETAILS.md#18-app-rola-undo-add-undo-putting-back-what-the-last-operations-changed)
19. [`app`] [`rola`] [`vcs-index`] Let vcs-index sync-all carry one direction. [See details](dev/CHANGELOG-DETAILS.md#19-app-rola-vcs-index-let-vcs-index-sync-all-carry-one-direction)
20. [`app`] [`rola-daemon-gui`] Start the daemon when the window is asked to run. [See details](dev/CHANGELOG-DETAILS.md#20-app-rola-daemon-gui-start-the-daemon-when-the-window-is-asked-to-run)
21. [`app`] [`ROLALauncher`] [`vaults`] Open the daemon's window from an address's menu. [See details](dev/CHANGELOG-DETAILS.md#21-app-rolalauncher-vaults-open-the-daemons-window-from-an-addresss-menu)
22. [`app`] [`RorolalaDesktop`] [`docking`] Dock a panel against the window's own edge. [See details](dev/CHANGELOG-DETAILS.md#22-app-rorolaladesktop-docking-dock-a-panel-against-the-windows-own-edge)
23. [`app`] [`RorolalaDesktop`] [`docking`] Fill the room a closed dock's group leaves with the groups beside it. [See details](dev/CHANGELOG-DETAILS.md#23-app-rorolaladesktop-docking-fill-the-room-a-closed-docks-group-leaves-with-the-groups-beside-it)
24. [`app`] [`RorolalaDesktop`] [`docking`] Keep five layouts and dock switches in the title row. [See details](dev/CHANGELOG-DETAILS.md#24-app-rorolaladesktop-docking-keep-five-layouts-and-dock-switches-in-the-title-row)
25. [`app`] [`RorolalaDesktop`] [`font`] Draw the desktop programs in Noto Sans. [See details](dev/CHANGELOG-DETAILS.md#25-app-rorolaladesktop-font-draw-the-desktop-programs-in-noto-sans)
26. [`app`] [`RorolalaDesktop`] [`menu`] Show the layout presets as tabs in the title row. [See details](dev/CHANGELOG-DETAILS.md#26-app-rorolaladesktop-menu-show-the-layout-presets-as-tabs-in-the-title-row)
27. [`app`] [`RorolalaDesktop`] [`plugins`] Show entries that are not on disk as pending, in progress or lost. [See details](dev/CHANGELOG-DETAILS.md#27-app-rorolaladesktop-plugins-show-entries-that-are-not-on-disk-as-pending-in-progress-or-lost)
28. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Draw file icons on a plate with a row of badges on the corner. [See details](dev/CHANGELOG-DETAILS.md#28-app-rorolaladesktop-plugins-file-system-draw-file-icons-on-a-plate-with-a-row-of-badges-on-the-corner)
29. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Draw the file listing with the Adwaita icon set by default. [See details](dev/CHANGELOG-DETAILS.md#29-app-rorolaladesktop-plugins-file-system-draw-the-file-listing-with-the-adwaita-icon-set-by-default)
30. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Round a thumbnail's corners and keep its type at the corner. [See details](dev/CHANGELOG-DETAILS.md#30-app-rorolaladesktop-plugins-file-system-round-a-thumbnails-corners-and-keep-its-type-at-the-corner)
31. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Type a name in a bubble under its row. [See details](dev/CHANGELOG-DETAILS.md#31-app-rorolaladesktop-plugins-file-system-type-a-name-in-a-bubble-under-its-row)
32. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Wash the rows a colour reaches and tint the icon it is given to. [See details](dev/CHANGELOG-DETAILS.md#32-app-rorolaladesktop-plugins-file-system-wash-the-rows-a-colour-reaches-and-tint-the-icon-it-is-given-to)
33. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Watch the directories on screen and refresh only what a change reached. [See details](dev/CHANGELOG-DETAILS.md#33-app-rorolaladesktop-plugins-file-system-watch-the-directories-on-screen-and-refresh-only-what-a-change-reached)
34. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Wrap a tile's name under it and let its line grow. [See details](dev/CHANGELOG-DETAILS.md#34-app-rorolaladesktop-plugins-file-system-wrap-a-tiles-name-under-it-and-let-its-line-grow)
35. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Archive an upstream entry with Delete in the rola@ view, and remove it for good with Shift+Delete. [See details](dev/CHANGELOG-DETAILS.md#35-app-rorolaladesktop-plugins-rorolala-vcs-archive-an-upstream-entry-with-delete-in-the-rola-view-and-remove-it-for-good-with-shiftdelete)
36. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Go on offline when the Vault cannot be reached. [See details](dev/CHANGELOG-DETAILS.md#36-app-rorolaladesktop-plugins-rorolala-vcs-go-on-offline-when-the-vault-cannot-be-reached)
37. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Read the ignore rules and the operations in the Workspace dock. [See details](dev/CHANGELOG-DETAILS.md#37-app-rorolaladesktop-plugins-rorolala-vcs-read-the-ignore-rules-and-the-operations-in-the-workspace-dock)
38. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Fetch a version's content from the Version Graph's node menu. [See details](dev/CHANGELOG-DETAILS.md#38-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-fetch-a-versions-content-from-the-version-graphs-node-menu)
39. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Read one file's versions as a list in the Version Graph. [See details](dev/CHANGELOG-DETAILS.md#39-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-read-one-files-versions-as-a-list-in-the-version-graph)
40. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Show the whole Version Graph again from its corner. [See details](dev/CHANGELOG-DETAILS.md#40-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-show-the-whole-version-graph-again-from-its-corner)
41. [`app`] [`RorolalaDesktop`] [`plugins`] [`sight`] Add the Sight preview plugin to the Desktop. [See details](dev/CHANGELOG-DETAILS.md#41-app-rorolaladesktop-plugins-sight-add-the-sight-preview-plugin-to-the-desktop)
42. [`app`] [`RorolalaDesktop`] [`ROLALauncher`] [`theme`] Follow the look's file while the other program is open. [See details](dev/CHANGELOG-DETAILS.md#42-app-rorolaladesktop-rolalauncher-theme-follow-the-looks-file-while-the-other-program-is-open)
43. [`app`] [`RorolalaDesktop`] [`theme`] Draw the program's motion at the level the look states. [See details](dev/CHANGELOG-DETAILS.md#43-app-rorolaladesktop-theme-draw-the-programs-motion-at-the-level-the-look-states)
44. [`app`] [`RorolalaDesktop`] [`theme`] State the light look's semantic colours in the bright set. [See details](dev/CHANGELOG-DETAILS.md#44-app-rorolaladesktop-theme-state-the-light-looks-semantic-colours-in-the-bright-set)
45. [`app`] [`RorolalaVCSPlugin`] [`overview`] Narrow the Overview's track to ticked rows. [See details](dev/CHANGELOG-DETAILS.md#45-app-rorolalavcsplugin-overview-narrow-the-overviews-track-to-ticked-rows)
46. [`librorolala`] [`history`] Export the history operations over the C ABI. [See details](dev/CHANGELOG-DETAILS.md#46-librorolala-history-export-the-history-operations-over-the-c-abi)
47. [`librorolala`] [`write`] Export the content fetch as rola_write_fetch_with. [See details](dev/CHANGELOG-DETAILS.md#47-librorolala-write-export-the-content-fetch-as-rola_write_fetch_with)
48. [`librorolala`] [`write`] Move the Layout, storage and index writes into librorolala. [See details](dev/CHANGELOG-DETAILS.md#48-librorolala-write-move-the-layout-storage-and-index-writes-into-librorolala)
49. [`librorolala`] [`write`] [`layout`] Write a fetched Vault copy and fork an entry. [See details](dev/CHANGELOG-DETAILS.md#49-librorolala-write-layout-write-a-fetched-vault-copy-and-fork-an-entry)
50. [`modules`] [`rola-sharp`] Add the C# bindings. [See details](dev/CHANGELOG-DETAILS.md#50-modules-rola-sharp-add-the-c-bindings)
51. [`modules`] [`rola-sharp`] [`history`] Run the history operations from RolaSharp. [See details](dev/CHANGELOG-DETAILS.md#51-modules-rola-sharp-history-run-the-history-operations-from-rolasharp)
52. [`modules`] [`storage`] Bind a Workspace, a Vault or a git-rola project to separate stores. [See details](dev/CHANGELOG-DETAILS.md#52-modules-storage-bind-a-workspace-a-vault-or-a-git-rola-project-to-separate-stores)
53. [`modules`] [`storage`] [`fsck`] Answer whether a store holds together. [See details](dev/CHANGELOG-DETAILS.md#53-modules-storage-fsck-answer-whether-a-store-holds-together)
54. [`utils`] [`constants`] [`abi`] State the ABI version and pin every transparent layout. [See details](dev/CHANGELOG-DETAILS.md#54-utils-constants-abi-state-the-abi-version-and-pin-every-transparent-layout)

## Refactor

1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`contract`] Remove the empty IRola capability interface. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rorolaladesktop-contract-remove-the-empty-irola-capability-interface)
2. **\[BREAKING!\]** [`librororala`] [`ffi`] Stop sending and answering JSON across the C ABI. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-librororala-ffi-stop-sending-and-answering-json-across-the-c-abi)
3. **\[BREAKING!\]** [`modules`] [`daemon`] [`abi`] Type the daemon action requests and answers across the C ABI. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-modules-daemon-abi-type-the-daemon-action-requests-and-answers-across-the-c-abi)
4. **\[BREAKING!\]** [`modules`] [`rola-sharp`] Remove the first-generation C# bindings and keep RolaSharp as the one assembly. [See details](dev/CHANGELOG-DETAILS.md#4-breaking-modules-rola-sharp-remove-the-first-generation-c-bindings-and-keep-rolasharp-as-the-one-assembly)
5. **\[BREAKING!\]** [`utils`] [`location`] [`user-data`] Keep each build's user data under its userdata name. [See details](dev/CHANGELOG-DETAILS.md#5-breaking-utils-location-user-data-keep-each-builds-user-data-under-its-userdata-name)
6. [`app`] [`rola`] Run the write commands through librorolala. [See details](dev/CHANGELOG-DETAILS.md#6-app-rola-run-the-write-commands-through-librorolala)
7. [`app`] [`ROLALauncher`] [`settings`] Center the launcher's setting names and drop their hints. [See details](dev/CHANGELOG-DETAILS.md#7-app-rolalauncher-settings-center-the-launchers-setting-names-and-drop-their-hints)
8. [`app`] [`RorolalaDesktop`] [`icons`] Draw every Desktop picture from Phosphor Icons. [See details](dev/CHANGELOG-DETAILS.md#8-app-rorolaladesktop-icons-draw-every-desktop-picture-from-phosphor-icons)
9. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Stop drawing a word over an empty folder. [See details](dev/CHANGELOG-DETAILS.md#9-app-rorolaladesktop-plugins-file-system-stop-drawing-a-word-over-an-empty-folder)
10. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw the folder tree as a list of places. [See details](dev/CHANGELOG-DETAILS.md#10-app-rorolaladesktop-plugins-file-system-tree-draw-the-folder-tree-as-a-list-of-places)
11. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Draw the Accounts dock in the work's own language. [See details](dev/CHANGELOG-DETAILS.md#11-app-rorolaladesktop-plugins-rorolala-vcs-draw-the-accounts-dock-in-the-works-own-language)
12. [`app`] [`RorolalaDesktop`] [`theme`] Draw a scrollbar as a quiet pill over the content. [See details](dev/CHANGELOG-DETAILS.md#12-app-rorolaladesktop-theme-draw-a-scrollbar-as-a-quiet-pill-over-the-content)
13. [`app`] [`RorolalaVCSPlugin`] Bring and own entries through the C# writers. [See details](dev/CHANGELOG-DETAILS.md#13-app-rorolalavcsplugin-bring-and-own-entries-through-the-c-writers)
14. [`app`] [`RorolalaVCSPlugin`] Read the ignore rules, the Workspace and the account from the C# bindings. [See details](dev/CHANGELOG-DETAILS.md#14-app-rorolalavcsplugin-read-the-ignore-rules-the-workspace-and-the-account-from-the-c-bindings)
15. [`app`] [`RorolalaVCSPlugin`] Run track, align and retrack through the C# writers. [See details](dev/CHANGELOG-DETAILS.md#15-app-rorolalavcsplugin-run-track-align-and-retrack-through-the-c-writers)
16. [`app`] [`RorolalaVCSPlugin`] [`graph`] Read the version graph from the C# bindings. [See details](dev/CHANGELOG-DETAILS.md#16-app-rorolalavcsplugin-graph-read-the-version-graph-from-the-c-bindings)
17. [`app`] [`RorolalaVCSPlugin`] [`layout`] Move a path through the C# Layout writer. [See details](dev/CHANGELOG-DETAILS.md#17-app-rorolalavcsplugin-layout-move-a-path-through-the-c-layout-writer)
18. [`app`] [`RorolalaVCSPlugin`] [`overview`] Read the overview from the C# bindings. [See details](dev/CHANGELOG-DETAILS.md#18-app-rorolalavcsplugin-overview-read-the-overview-from-the-c-bindings)
19. [`app`] [`RorolalaVCSPlugin`] [`sync`] Run sync through the C# writer. [See details](dev/CHANGELOG-DETAILS.md#19-app-rorolalavcsplugin-sync-run-sync-through-the-c-writer)
20. [`app`] [`RorolalaVCSPlugin`] [`tree`] Read a tree from the C# bindings. [See details](dev/CHANGELOG-DETAILS.md#20-app-rorolalavcsplugin-tree-read-a-tree-from-the-c-bindings)
21. [`app`] [`TerminalPlugin`] Run the terminal's pty through the C# bindings. [See details](dev/CHANGELOG-DETAILS.md#21-app-terminalplugin-run-the-terminals-pty-through-the-c-bindings)
22. [`librorolala`] Resolve accounts and Vaults from one implementation. [See details](dev/CHANGELOG-DETAILS.md#22-librorolala-resolve-accounts-and-vaults-from-one-implementation)
23. [`librorolala`] [`vcs`] Drop the chain's terminal drawing. [See details](dev/CHANGELOG-DETAILS.md#23-librorolala-vcs-drop-the-chains-terminal-drawing)
24. [`librororala`] [`abi`] Name every C ABI export after one rule. [See details](dev/CHANGELOG-DETAILS.md#24-librororala-abi-name-every-c-abi-export-after-one-rule)

# 0.3.0 (2026-11-17)

## Bugfix

1. [`app`] [`rola`] [`sync`] [`tree`] Carry a tree's whole chain when a sync uploads or a checkin brings it in. [See details](dev/CHANGELOG-DETAILS.md#1-app-rola-sync-tree-carry-a-trees-whole-chain-when-a-sync-uploads-or-a-checkin-brings-it-in)
2. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`icons`] Draw badge pictures at whole pixels and without a circular clip. [See details](dev/CHANGELOG-DETAILS.md#2-app-rorolaladesktop-plugins-file-system-icons-draw-badge-pictures-at-whole-pixels-and-without-a-circular-clip)
3. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw a chosen tree row once and centre its badges. [See details](dev/CHANGELOG-DETAILS.md#3-app-rorolaladesktop-plugins-file-system-tree-draw-a-chosen-tree-row-once-and-centre-its-badges)
4. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Keep the local pill on the draft while a file is edited. [See details](dev/CHANGELOG-DETAILS.md#4-app-rorolaladesktop-plugins-rorolala-vcs-keep-the-local-pill-on-the-draft-while-a-file-is-edited)
5. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Keep the message field's pointer and row steady. [See details](dev/CHANGELOG-DETAILS.md#5-app-rorolaladesktop-plugins-rorolala-vcs-keep-the-message-fields-pointer-and-row-steady)
6. [`modules`] [`storage`] [`pack`] Forget a pack's listing when its last index goes. [See details](dev/CHANGELOG-DETAILS.md#6-modules-storage-pack-forget-a-packs-listing-when-its-last-index-goes)

## Optimized

1. [`modules`] [`chunking`] [`text`] Stop a text cut at the bound when a line runs past it. [See details](dev/CHANGELOG-DETAILS.md#1-modules-chunking-text-stop-a-text-cut-at-the-bound-when-a-line-runs-past-it)
2. [`modules`] [`inverse-index`] [`table`] Build the inverse index in the buffer it is written from. [See details](dev/CHANGELOG-DETAILS.md#2-modules-inverse-index-table-build-the-inverse-index-in-the-buffer-it-is-written-from)
3. [`modules`] [`protocol`] [`frame`] Read a carried frame into the buffer it is being put together in. [See details](dev/CHANGELOG-DETAILS.md#3-modules-protocol-frame-read-a-carried-frame-into-the-buffer-it-is-being-put-together-in)
4. [`modules`] [`storage`] Cut unclaimed binary content on its content, and write chunks in packs. [See details](dev/CHANGELOG-DETAILS.md#4-modules-storage-cut-unclaimed-binary-content-on-its-content-and-write-chunks-in-packs)
5. [`modules`] [`workspace-analyze`] [`fingerprint`] Stream a binary file through the status reading instead of holding it. [See details](dev/CHANGELOG-DETAILS.md#5-modules-workspace-analyze-fingerprint-stream-a-binary-file-through-the-status-reading-instead-of-holding-it)

## Feature

1. **\[BREAKING!\]** [`app`] [`rola`] [`tree`] Version a directory as one tree. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rola-tree-version-a-directory-as-one-tree)
2. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] Check ownership before opening a file from the Desktop. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-app-rorolaladesktop-check-ownership-before-opening-a-file-from-the-desktop)
3. [`app`] [`cli`] Draw the help page as a heading, a marked usage line and underlined flags. [See details](dev/CHANGELOG-DETAILS.md#3-app-cli-draw-the-help-page-as-a-heading-a-marked-usage-line-and-underlined-flags)
4. [`app`] [`cli`] [`RorolalaDesktop`] [`plugins`] [`tree`] Restore a tree's file to its baseline or its staging area. [See details](dev/CHANGELOG-DETAILS.md#4-app-cli-rorolaladesktop-plugins-tree-restore-a-trees-file-to-its-baseline-or-its-staging-area)
5. [`app`] [`cli`] [`RorolalaDesktop`] [`plugins`] [`tree`] Retrack a tree to a version, an entry, or a fork. [See details](dev/CHANGELOG-DETAILS.md#5-app-cli-rorolaladesktop-plugins-tree-retrack-a-tree-to-a-version-an-entry-or-a-fork)
6. [`app`] [`desktop`] [`launcher`] [`rola`] [`git-rola`] Open a git-rola project's Vaults in a view and record a move in its two files. [See details](dev/CHANGELOG-DETAILS.md#6-app-desktop-launcher-rola-git-rola-open-a-git-rola-projects-vaults-in-a-view-and-record-a-move-in-its-two-files)
7. [`app`] [`git-rola`] List a lock's paths and sign a Vault's in with bring. [See details](dev/CHANGELOG-DETAILS.md#7-app-git-rola-list-a-locks-paths-and-sign-a-vaults-in-with-bring)
8. [`app`] [`git-rola`] Place a tree material as the directory its structure names. [See details](dev/CHANGELOG-DETAILS.md#8-app-git-rola-place-a-tree-material-as-the-directory-its-structure-names)
9. [`app`] [`rola`] [`vcs-index`] Read whether a version's content is here, and ask which Vault holds it. [See details](dev/CHANGELOG-DETAILS.md#9-app-rola-vcs-index-read-whether-a-versions-content-is-here-and-ask-which-vault-holds-it)
10. [`app`] [`RorolalaDesktop`] [`docking`] Switch the arrangement from a layout preset. [See details](dev/CHANGELOG-DETAILS.md#10-app-rorolaladesktop-docking-switch-the-arrangement-from-a-layout-preset)
11. [`app`] [`RorolalaDesktop`] [`menu`] Fold the menu bar into a button. [See details](dev/CHANGELOG-DETAILS.md#11-app-rorolaladesktop-menu-fold-the-menu-bar-into-a-button)
12. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`colour`] Mark folders with a colour from a plugin rule. [See details](dev/CHANGELOG-DETAILS.md#12-app-rorolaladesktop-plugins-file-system-colour-mark-folders-with-a-colour-from-a-plugin-rule)
13. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`hides`] Give each hide rule shown, gray and hidden states. [See details](dev/CHANGELOG-DETAILS.md#13-app-rorolaladesktop-plugins-file-system-hides-give-each-hide-rule-shown-gray-and-hidden-states)
14. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`icons`] Explain every file badge on hover. [See details](dev/CHANGELOG-DETAILS.md#14-app-rorolaladesktop-plugins-file-system-icons-explain-every-file-badge-on-hover)
15. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`rorolala-vcs`] Offer a tree as a kind of folder a listing can make. [See details](dev/CHANGELOG-DETAILS.md#15-app-rorolaladesktop-plugins-file-system-rorolala-vcs-offer-a-tree-as-a-kind-of-folder-a-listing-can-make)
16. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`title`] Name a directory and its address relative to the base. [See details](dev/CHANGELOG-DETAILS.md#16-app-rorolaladesktop-plugins-file-system-title-name-a-directory-and-its-address-relative-to-the-base)
17. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Choose several entries in the file tree. [See details](dev/CHANGELOG-DETAILS.md#17-app-rorolaladesktop-plugins-file-system-tree-choose-several-entries-in-the-file-tree)
18. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw a tree's levels as guides and its status on its row. [See details](dev/CHANGELOG-DETAILS.md#18-app-rorolaladesktop-plugins-file-system-tree-draw-a-trees-levels-as-guides-and-its-status-on-its-row)
19. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Give the folder tree the listing's delete, rename and new-folder keys. [See details](dev/CHANGELOG-DETAILS.md#19-app-rorolaladesktop-plugins-file-system-tree-give-the-folder-tree-the-listings-delete-rename-and-new-folder-keys)
20. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Force a track from the Version Graph with Shift (#7). [See details](dev/CHANGELOG-DETAILS.md#20-app-rorolaladesktop-plugins-rorolala-vcs-force-a-track-from-the-version-graph-with-shift-7)
21. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Manage a tree's staging area and description in a Tree dock. [See details](dev/CHANGELOG-DETAILS.md#21-app-rorolaladesktop-plugins-rorolala-vcs-manage-a-trees-staging-area-and-description-in-a-tree-dock)
22. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Mark a Version Graph node whose content is stored here. [See details](dev/CHANGELOG-DETAILS.md#22-app-rorolaladesktop-plugins-rorolala-vcs-mark-a-version-graph-node-whose-content-is-stored-here)
23. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Show owners and move ownership in the upstream view. [See details](dev/CHANGELOG-DETAILS.md#23-app-rorolaladesktop-plugins-rorolala-vcs-show-owners-and-move-ownership-in-the-upstream-view)
24. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`columns`] Show a tree's status and staging in a directory listing. [See details](dev/CHANGELOG-DETAILS.md#24-app-rorolaladesktop-plugins-rorolala-vcs-columns-show-a-trees-status-and-staging-in-a-directory-listing)
25. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`fetch`] Fetch the Vault's Layout from a loop and show its state under the Overview. [See details](dev/CHANGELOG-DETAILS.md#25-app-rorolaladesktop-plugins-rorolala-vcs-fetch-fetch-the-vaults-layout-from-a-loop-and-show-its-state-under-the-overview)
26. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Focus the chosen file's node with F in the Version Graph. [See details](dev/CHANGELOG-DETAILS.md#26-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-focus-the-chosen-files-node-with-f-in-the-version-graph)
27. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Follow a rola-tree's history in the Version Graph. [See details](dev/CHANGELOG-DETAILS.md#27-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-follow-a-rola-trees-history-in-the-version-graph)
28. [`app`] [`RorolalaDesktop`] [`preview`] Generate file previews in the background. [See details](dev/CHANGELOG-DETAILS.md#28-app-rorolaladesktop-preview-generate-file-previews-in-the-background)
29. [`app`] [`RorolalaDesktop`] [`theme`] State the program's colours in one semantic palette. [See details](dev/CHANGELOG-DETAILS.md#29-app-rorolaladesktop-theme-state-the-programs-colours-in-one-semantic-palette)
30. [`app`] [`RorolalaDesktop`] [`window`] Name the program and workspace in the title row. [See details](dev/CHANGELOG-DETAILS.md#30-app-rorolaladesktop-window-name-the-program-and-workspace-in-the-title-row)
31. [`app`] [`RorolalaDesktop`] [`windows`] Own and restore floating dock windows. [See details](dev/CHANGELOG-DETAILS.md#31-app-rorolaladesktop-windows-own-and-restore-floating-dock-windows)
32. [`app`] [`RorolalaDesktopHost`] Report a Desktop run that ends with a crash. [See details](dev/CHANGELOG-DETAILS.md#32-app-rorolaladesktophost-report-a-desktop-run-that-ends-with-a-crash)
33. [`librorolala`] [`ffi`] Read Layouts, configuration, storage and tree marks across the C ABI. [See details](dev/CHANGELOG-DETAILS.md#33-librorolala-ffi-read-layouts-configuration-storage-and-tree-marks-across-the-c-abi)
34. [`librorolala`] [`tree`] Read a tree's entries and status as JSON across the C ABI. [See details](dev/CHANGELOG-DETAILS.md#34-librorolala-tree-read-a-trees-entries-and-status-as-json-across-the-c-abi)
35. [`modules`] [`rola-sharp`] Read Layouts, configuration, tree marks and identities from C#. [See details](dev/CHANGELOG-DETAILS.md#35-modules-rola-sharp-read-layouts-configuration-tree-marks-and-identities-from-c)
36. [`modules`] [`tree`] Read a directory as one version, with staging, baselines and a three-way merge. [See details](dev/CHANGELOG-DETAILS.md#36-modules-tree-read-a-directory-as-one-version-with-staging-baselines-and-a-three-way-merge)

## Refactor

1. **\[BREAKING!\]** [`app`] [`git-rola`] Speak git's language instead of the program's own. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-git-rola-speak-gits-language-instead-of-the-programs-own)
2. **\[BREAKING!\]** [`app`] [`rola`] [`bring`] Rename the checkin command to bring. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-app-rola-bring-rename-the-checkin-command-to-bring)
3. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`menus`] Reorganise every context menu into categories. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-app-rorolaladesktop-menus-reorganise-every-context-menu-into-categories)
4. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Rename the desktop plugin's check-in flow to bring. [See details](dev/CHANGELOG-DETAILS.md#4-breaking-app-rorolaladesktop-plugins-rorolala-vcs-rename-the-desktop-plugins-check-in-flow-to-bring)
5. **\[BREAKING!\]** [`modules`] [`define-format`] Record a material's kind in rola.lock. [See details](dev/CHANGELOG-DETAILS.md#5-breaking-modules-define-format-record-a-materials-kind-in-rolalock)
6. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Draw a file tree row as a three-column grid. [See details](dev/CHANGELOG-DETAILS.md#6-app-rorolaladesktop-plugins-file-system-tree-draw-a-file-tree-row-as-a-three-column-grid)
7. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] [`version-graph`] Draw the Version Graph in the look's own hues. [See details](dev/CHANGELOG-DETAILS.md#7-app-rorolaladesktop-plugins-rorolala-vcs-version-graph-draw-the-version-graph-in-the-looks-own-hues)
8. [`app`] [`RorolalaDesktop`] [`progress`] Show progress in a host-level stack. [See details](dev/CHANGELOG-DETAILS.md#8-app-rorolaladesktop-progress-show-progress-in-a-host-level-stack)
9. [`app`] [`RorolalaDesktop`] [`theme`] Restate the look and dock chrome. [See details](dev/CHANGELOG-DETAILS.md#9-app-rorolaladesktop-theme-restate-the-look-and-dock-chrome)

# 0.2.0 (2026-11-04)

## Feature

1. **\[BREAKING!\]** [`app`] [`rola`] [`layout`] Remove an entry from a Vault's Layout, by the account that holds it. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rola-layout-remove-an-entry-from-a-vaults-layout-by-the-account-that-holds-it)
2. **\[BREAKING!\]** [`app`] [`rola`] [`retrack`] Record a version, or another entry, for a file. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-app-rola-retrack-record-a-version-or-another-entry-for-a-file)
3. **\[BREAKING!\]** [`app`] [`rola`] [`sync`] Submit a new file under the path the work tracks it at. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-app-rola-sync-submit-a-new-file-under-the-path-the-work-tracks-it-at)
4. **\[BREAKING!\]** [`modules`] [`daemon`] [`move-remote-path`] Move a path in a Vault's Layout without holding the entry. [See details](dev/CHANGELOG-DETAILS.md#4-breaking-modules-daemon-move-remote-path-move-a-path-in-a-vaults-layout-without-holding-the-entry)
5. [`app`] [`rola`] [`inv-idx`] List the variants and versions the inverse index holds. [See details](dev/CHANGELOG-DETAILS.md#5-app-rola-inv-idx-list-the-variants-and-versions-the-inverse-index-holds)
6. [`app`] [`rola`] [`layout`] Change or renew the Uuid a Layout path names. [See details](dev/CHANGELOG-DETAILS.md#6-app-rola-layout-change-or-renew-the-uuid-a-layout-path-names)
7. [`app`] [`rola-daemon-gui`] [`windows`] Give the Windows daemon window the dark theme of Windows 10 and later. [See details](dev/CHANGELOG-DETAILS.md#7-app-rola-daemon-gui-windows-give-the-windows-daemon-window-the-dark-theme-of-windows-10-and-later)
8. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Draw the desktop Version Graph as the work's variant graph. [See details](dev/CHANGELOG-DETAILS.md#8-app-rorolaladesktop-plugins-rorolala-vcs-draw-the-desktop-version-graph-as-the-works-variant-graph)
9. [`modules`] [`inverse-index`] Read the inverse index the other way, and rebuild it incrementally. [See details](dev/CHANGELOG-DETAILS.md#9-modules-inverse-index-read-the-inverse-index-the-other-way-and-rebuild-it-incrementally)
10. [`modules`] [`status`] [`variant-graph`] Read the variant graph of a workspace as one JSON document. [See details](dev/CHANGELOG-DETAILS.md#10-modules-status-variant-graph-read-the-variant-graph-of-a-workspace-as-one-json-document)

## Refactor

1. **\[BREAKING!\]** [`app`] [`rola`] [`layout`] Remove the `.rolayout` file format. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rola-layout-remove-the-rolayout-file-format)
2. **\[BREAKING!\]** [`modules`] [`workspace`] Keep one Layout per Workspace. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-modules-workspace-keep-one-layout-per-workspace)

# 0.1.3 (2026-11-01)

## Bugfix

1. [`app`] [`rola`] [`pager`] Never page a run that is not talking to a terminal. [See details](dev/CHANGELOG-DETAILS.md#1-app-rola-pager-never-page-a-run-that-is-not-talking-to-a-terminal)
2. [`app`] [`ROLALauncher`] Wait for the Desktop window before leaving the launcher. [See details](dev/CHANGELOG-DETAILS.md#2-app-rolalauncher-wait-for-the-desktop-window-before-leaving-the-launcher)
3. [`app`] [`RorolalaDesktop`] [`plugins`] Fix renaming a row in the desktop's upstream view. [See details](dev/CHANGELOG-DETAILS.md#3-app-rorolaladesktop-plugins-fix-renaming-a-row-in-the-desktops-upstream-view)
4. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Squeeze the directory dock's columns instead of cutting them off. [See details](dev/CHANGELOG-DETAILS.md#4-app-rorolaladesktop-plugins-file-system-squeeze-the-directory-docks-columns-instead-of-cutting-them-off)
5. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Fill the Overview's table to the dock rather than to its last row. [See details](dev/CHANGELOG-DETAILS.md#5-app-rorolaladesktop-plugins-rorolala-vcs-fill-the-overviews-table-to-the-dock-rather-than-to-its-last-row)
6. [`utils`] [`cli-theme`] [`rendering`] Draw a three-dash Markdown rule as a rule. [See details](dev/CHANGELOG-DETAILS.md#6-utils-cli-theme-rendering-draw-a-three-dash-markdown-rule-as-a-rule)

## Optimized

1. [`app`] [`ROLALauncher`] Open the launcher before reading what it shows. [See details](dev/CHANGELOG-DETAILS.md#1-app-rolalauncher-open-the-launcher-before-reading-what-it-shows)
2. [`app`] [`RorolalaDesktop`] Show the Desktop window before its plugins are assembled. [See details](dev/CHANGELOG-DETAILS.md#2-app-rorolaladesktop-show-the-desktop-window-before-its-plugins-are-assembled)

## Feature

1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`docking`] Show which dock the user is working in. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rorolaladesktop-docking-show-which-dock-the-user-is-working-in)
2. [`app`] [`rola`] [`desktop`] Ask the Desktop window to say when it is up. [See details](dev/CHANGELOG-DETAILS.md#2-app-rola-desktop-ask-the-desktop-window-to-say-when-it-is-up)
3. [`app`] [`rola`] [`docs`] Read and search the built-in book from the command line. [See details](dev/CHANGELOG-DETAILS.md#3-app-rola-docs-read-and-search-the-built-in-book-from-the-command-line)
4. [`app`] [`RorolalaDesktop`] [`docking`] Mark a dock by its picture in the Window menu and in its tab. [See details](dev/CHANGELOG-DETAILS.md#4-app-rorolaladesktop-docking-mark-a-dock-by-its-picture-in-the-window-menu-and-in-its-tab)
5. [`app`] [`RorolalaDesktop`] [`docking`] Name a dock by the place it is looking at. [See details](dev/CHANGELOG-DETAILS.md#5-app-rorolaladesktop-docking-name-a-dock-by-the-place-it-is-looking-at)
6. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] Copy a cell's words from a directory listing's menu. [See details](dev/CHANGELOG-DETAILS.md#6-app-rorolaladesktop-plugins-file-system-copy-a-cells-words-from-a-directory-listings-menu)
7. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Show a path from an Overview row in its folder, with the version graph following it. [See details](dev/CHANGELOG-DETAILS.md#7-app-rorolaladesktop-plugins-rorolala-vcs-show-a-path-from-an-overview-row-in-its-folder-with-the-version-graph-following-it)
8. [`modules`] [`book-search`] Search the built-in book by word, with the matched fragments. [See details](dev/CHANGELOG-DETAILS.md#8-modules-book-search-search-the-built-in-book-by-word-with-the-matched-fragments)
9. [`utils`] [`cli-theme`] [`rendering`] Lay out a Markdown document for reading. [See details](dev/CHANGELOG-DETAILS.md#9-utils-cli-theme-rendering-lay-out-a-markdown-document-for-reading)
10. [`utils`] [`cli-theme`] [`table`] A full-width listing table for the command line. [See details](dev/CHANGELOG-DETAILS.md#10-utils-cli-theme-table-a-full-width-listing-table-for-the-command-line)
11. [`utils`] [`cli-theme`] [`theme`] Choose the Pretty theme where the terminal can be detected. [See details](dev/CHANGELOG-DETAILS.md#11-utils-cli-theme-theme-choose-the-pretty-theme-where-the-terminal-can-be-detected)

## Refactor

1. [`utils`] [`cli-theme`] [`style`] Keep the Pretty line prefixes the same as the Simple ones. [See details](dev/CHANGELOG-DETAILS.md#1-utils-cli-theme-style-keep-the-pretty-line-prefixes-the-same-as-the-simple-ones)

# 0.1.2 (2026-10-29)

## Optimized

1. **\[BREAKING!\]** [`modules`] Carry a sync's bytes as bytes all the way down, from the packet to the pack. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-modules-carry-a-syncs-bytes-as-bytes-all-the-way-down-from-the-packet-to-the-pack)

## Feature

1. [`app`] [`rola`] Read, select and fetch the work by the managed ignore rules. [See details](dev/CHANGELOG-DETAILS.md#1-app-rola-read-select-and-fetch-the-work-by-the-managed-ignore-rules)
2. [`app`] [`rola`] Speak every action to a Vault behind SSH, one ssh per action. [See details](dev/CHANGELOG-DETAILS.md#2-app-rola-speak-every-action-to-a-vault-behind-ssh-one-ssh-per-action)
3. [`app`] [`ROLALauncher`] Read the scp spelling of a Vault address in the window that creates a Workspace. [See details](dev/CHANGELOG-DETAILS.md#3-app-rolalauncher-read-the-scp-spelling-of-a-vault-address-in-the-window-that-creates-a-workspace)
4. [`app`] [`RorolalaDesktop`] [`plugins`] [`rorolala-vcs`] Hide what a Workspace's ignore rules govern in the browser. [See details](dev/CHANGELOG-DETAILS.md#4-app-rorolaladesktop-plugins-rorolala-vcs-hide-what-a-workspaces-ignore-rules-govern-in-the-browser)
5. [`modules`] Manage ignore rules in one directory, and let a Vault hand rules down. [See details](dev/CHANGELOG-DETAILS.md#5-modules-manage-ignore-rules-in-one-directory-and-let-a-vault-hand-rules-down)
6. [`modules`] Reach a Vault over an SSH session, with no port bound at either end. [See details](dev/CHANGELOG-DETAILS.md#6-modules-reach-a-vault-over-an-ssh-session-with-no-port-bound-at-either-end)

# 0.1.1 (2026-10-28)

## Bugfix

1. [`app`] [`RorolalaDesktop`] [`plugins`] [`file-system`] [`tree`] Keep a tree's scroll and chosen step when the files change under it. [See details](dev/CHANGELOG-DETAILS.md#1-app-rorolaladesktop-plugins-file-system-tree-keep-a-trees-scroll-and-chosen-step-when-the-files-change-under-it)
2. [`modules`] [`layout`] Read a shard's snapshot and its log under one lock, and fold a log that has outgrown them. [See details](dev/CHANGELOG-DETAILS.md#2-modules-layout-read-a-shards-snapshot-and-its-log-under-one-lock-and-fold-a-log-that-has-outgrown-them)
3. [`modules`] [`tree-analyze`] [`cache`] Keep a shared analysis cache whole while another reading writes it. [See details](dev/CHANGELOG-DETAILS.md#3-modules-tree-analyze-cache-keep-a-shared-analysis-cache-whole-while-another-reading-writes-it)

## Optimized

1. **\[BREAKING!\]** [`modules`] [`daemon`] Bring the chain under a version from a Vault in one exchange. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-modules-daemon-bring-the-chain-under-a-version-from-a-vault-in-one-exchange)
2. **\[BREAKING!\]** [`modules`] [`daemon`] Open the Vault's Layout once per action and write each run as one batch. [See details](dev/CHANGELOG-DETAILS.md#2-breaking-modules-daemon-open-the-vaults-layout-once-per-action-and-write-each-run-as-one-batch)
3. **\[BREAKING!\]** [`modules`] [`daemon`] [`fetch-layout`] Carry the Vault's Layout as the whole it holds, and pass over a fetch whose copy is already it. [See details](dev/CHANGELOG-DETAILS.md#3-breaking-modules-daemon-fetch-layout-carry-the-vaults-layout-as-the-whole-it-holds-and-pass-over-a-fetch-whose-copy-is-already-it)
4. [`app`] [`rola`] Write a run's ownership changes into the fetched copy once. [See details](dev/CHANGELOG-DETAILS.md#4-app-rola-write-a-runs-ownership-changes-into-the-fetched-copy-once)
5. [`app`] [`rola`] [`retrack`] Read a retrack's chain in one exchange rather than one per object. [See details](dev/CHANGELOG-DETAILS.md#5-app-rola-retrack-read-a-retracks-chain-in-one-exchange-rather-than-one-per-object)
6. [`app`] [`rola`] [`track`] Pack an index with the objects a recording made, and gather the packs when due. [See details](dev/CHANGELOG-DETAILS.md#6-app-rola-track-pack-an-index-with-the-objects-a-recording-made-and-gather-the-packs-when-due)
7. [`modules`] [`daemon`] Resolve a Vault once for as long as its files say the same thing. [See details](dev/CHANGELOG-DETAILS.md#7-modules-daemon-resolve-a-vault-once-for-as-long-as-its-files-say-the-same-thing)
8. [`modules`] [`daemon`] Turn off Nagle on both ends of a session's connections. [See details](dev/CHANGELOG-DETAILS.md#8-modules-daemon-turn-off-nagle-on-both-ends-of-a-sessions-connections)
9. [`modules`] [`daemon`] [`sync-all`] Stop reading the store twice on each side of a sync. [See details](dev/CHANGELOG-DETAILS.md#9-modules-daemon-sync-all-stop-reading-the-store-twice-on-each-side-of-a-sync)
10. [`modules`] [`daemon`] [`sync-index`] Carry an index sync as packets and write it as one pack. [See details](dev/CHANGELOG-DETAILS.md#10-modules-daemon-sync-index-carry-an-index-sync-as-packets-and-write-it-as-one-pack)
11. [`modules`] [`protocol`] Write a small value as one record on the session. [See details](dev/CHANGELOG-DETAILS.md#11-modules-protocol-write-a-small-value-as-one-record-on-the-session)
12. [`modules`] [`vcs`] [`index`] Keep a pack's index in memory, and answer presence for a batch from one reading. [See details](dev/CHANGELOG-DETAILS.md#12-modules-vcs-index-keep-a-packs-index-in-memory-and-answer-presence-for-a-batch-from-one-reading)
13. [`modules`] [`vcs`] [`index`] Write a run of index objects as one pack. [See details](dev/CHANGELOG-DETAILS.md#13-modules-vcs-index-write-a-run-of-index-objects-as-one-pack)

## Feature

1. **\[BREAKING!\]** [`app`] [`RorolalaDesktop`] [`docking`] Replace the dock area's five fixed regions with a recursive layout tree. [See details](dev/CHANGELOG-DETAILS.md#1-breaking-app-rorolaladesktop-docking-replace-the-dock-areas-five-fixed-regions-with-a-recursive-layout-tree)
2. [`app`] [`git-rola`] Add git rola, the git support program. [See details](dev/CHANGELOG-DETAILS.md#2-app-git-rola-add-git-rola-the-git-support-program)
3. [`app`] [`rola-daemon-gui`] Add the GTK 4 window over the daemon on Linux. [See details](dev/CHANGELOG-DETAILS.md#3-app-rola-daemon-gui-add-the-gtk-4-window-over-the-daemon-on-linux)
4. [`dev`] [`rola-build`] [`publish`] Package the Linux hand-off as deb, rpm, Arch and AppImage. [See details](dev/CHANGELOG-DETAILS.md#4-dev-rola-build-publish-package-the-linux-hand-off-as-deb-rpm-arch-and-appimage)
5. [`modules`] [`define-format`] Add rola-define-format, the rola.lock format. [See details](dev/CHANGELOG-DETAILS.md#5-modules-define-format-add-rola-define-format-the-rolalock-format)
6. [`modules`] [`git-support`] Add rola-git-support for project files and the work tree. [See details](dev/CHANGELOG-DETAILS.md#6-modules-git-support-add-rola-git-support-for-project-files-and-the-work-tree)

# 0.1.0 (2026-10-26)

## Feature

1. [`new`] Add the first usable release of the Rorolala VCS suite. [See details](dev/CHANGELOG-DETAILS.md#1-new-add-the-first-usable-release-of-the-rorolala-vcs-suite)
