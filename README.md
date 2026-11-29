# **ROLA**

<img src="https://img.shields.io/github/v/release/rorolala-vcs/rorolala-vcs?style=for-the-badge" alt="GitHub release"/><img src="https://img.shields.io/github/actions/workflow/status/rorolala-vcs/rorolala-vcs/ci.yml?style=for-the-badge" alt="CI status"/>

A version control system for managing and collaborating on binary art assets.

---

Languages: [English](./README.md) | [中文](./README_zh_CN.md)

## Introduction

In `ROLA`, every directory and file is **versioned individually**, which makes it better suited for managing mutually independent art assets rather than code repositories that need to stay consistent as a whole.

For concurrency control, `ROLA` uses an **ownership mechanism** instead of the common **lease/lock** systems — each entry is held and maintained long-term by its owner.

## Installation

- Prebuilt packages are available for every `ROLA` release. You can [download them directly](https://github.com/rorolala-vcs/rorolala-vcs/releases/latest); see [CHANGELOG.md](./CHANGELOG.md) for the changelog.

- If you need an earlier version, visit the [previous releases](https://github.com/rorolala-vcs/rorolala-vcs/releases).

**After installation**, your computer should have the `rola` command-line program, and if you installed the desktop client, the `ROLALauncher` and `ROLADaemon` programs as well.

**`rola`**: Command-line program for operating `rola` workspaces and vaults from the terminal.

**`ROLALauncher`**: Desktop launcher for managing projects, vaults, and more. After opening a project, it looks like this:

<p align="center">
  <img src="./res/screenshots/rola-desktop-0.4.0.png" style="width: 100%;" alt="ROLADesktop">
</p>

**`ROLADaemon`**: A graphical wrapper around the server, used to start and stop the server.

<p align="center">
  <img src="./res/screenshots/gtk-daemon-gui.png" style="width: 80%;" alt="GTK daemon GUI">
</p>

## Setup Server

**1. Server binary**

To set up your own server, simply run the bundled `rola-daemon` binary on the server.

```bash
$ rola daemon
```

**2. Handshake and verification**

To let others connect as well, store a copy of their public key (with the same name) under the current user's directory at the following path:

```toml
win = "C:\Users\{{USER}}\AppData\Local\rola\release\keys"
linux = "/home/{{USER}}/.local/share/rola/release/keys"
```

**3. Create and register a vault**

Within a location where you have sufficient permissions, use `rola init` to create a vault for storing content.

```bash
$ mkdir vault && cd vault
$ rola init --vault
$ rola daemon register {{YOUR_NAME_SPACE}}
```

> [!Note]
>
> Replace `{{YOUR_NAME_SPACE}}` with your namespace; afterwards you can connect to the vault using `rola://address/namespace`.
>
> **Note:** The default port of `rola-daemon` is 7717, which can be changed with `--port`.

## Contributing

We very much welcome contributions — read [CONTRIBUTING.md](./CONTRIBUTING.md) for details!

## License

This project is released under the **MIT License**.

Anyone is free to use, copy, modify, merge, publish, distribute, sublicense, and even sell copies of this software; the only requirement is to retain the original copyright notice and permission notice in all copies or substantial portions of the software.

See [LICENSE](./LICENSE) for the full terms.
