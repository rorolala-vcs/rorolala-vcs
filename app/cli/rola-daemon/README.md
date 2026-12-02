# rola-daemon

## Introduction

`rola-daemon` serves the Vaults registered for this user, either as a daemon on a port for the machine or as one session over standard input and output for an `ssh` caller. A run that names nothing starts the daemon, and `list`, `check`, `register`, `remove`, `cfg` and `serve` maintain and inspect what it serves. The table always names `localhost`, and the daemon makes that Vault when the machine allows it and it is not there.

`--web` adds a read-only HTTP view of the same Vaults on `127.0.0.1`, `--no-web` keeps it off for one run, and `--css <FILE>` loads a stylesheet after the embedded one. The `[web]` preferences hold the port, the embedded style and a standing override.

## Boundary

It owns the commands that read and change the namespace table and the machine's preferences, the port the daemon listens on, and the words and output shapes those commands answer with. It does not own the registry's path or format, nor the preference schema, nor the protocol and the content exchange, which are `rorolala-daemon` in `modules/daemon`, nor a Vault's layout and store, which are `librorolala`. The web view reads those same layout and index paths: it binds to loopback only, sends no content bytes and accepts no writing form. It has no stop subcommand, so a caller ends it with the platform's own signal, which is what the `daemon-linux` and `daemon-win` windows do. The actions it hands to a Vault are described in `book/app/daemon/actions`; a change to what an action does updates that article in the same change.
