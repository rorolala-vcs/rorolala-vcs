# daemon-linux

## Introduction

`daemon-linux` is a small GTK 4 window over the machine's `rola-daemon`, with five tabs: Daemon, Registry, Keys, Admins and Preferences. It starts and stops the daemon, edits the namespace table, lists and imports keys, edits the administrators of the registered Vaults, and reads and changes the machine's preferences.

## Boundary

It owns the drawing, the controls and the log, and finds `rola-daemon` beside itself rather than through a configurable path. The preference page's keys, kinds and comments are compiled in from `preferences.generated.h`, which `cargo dev daemon-gui` writes from the daemon's schema, and every value is read and written through `rola-daemon cfg`. It does not own a rule: every action is a `rola-daemon` or `rola` command, run with `--no-color --no-progress`, and a refusal is shown in the program's own words. It generates no keys, which is `rola key generate`, and imports them itself only because the CLI does not import. It does not serve a Vault, which is `rola-daemon`, and does not keep the registry, whose path and format are `modules/daemon`'s.
