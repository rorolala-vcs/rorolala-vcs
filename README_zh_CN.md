# **ROLA**

<img src="https://img.shields.io/github/v/release/rorolala-vcs/rorolala-vcs?style=for-the-badge" alt="GitHub release"/><img src="https://img.shields.io/github/actions/workflow/status/rorolala-vcs/rorolala-vcs/ci.yml?style=for-the-badge" alt="CI status"/>

一个用于管理和协作二进制美术资产的版本控制系统。

---

语言: [English](./README.md) | [中文](./README_zh_CN.md)

## 介绍

在 `ROLA` 中，每个目录、文件都被 **单独版本化**，因此它更适合管理相互独立的美术资产，而非需要整体一致的代码仓库。

而在并发控制方面，`ROLA` 使用 **所有权机制** 代替常见的 **租约、锁** 系统，每个条目由持有者长期持有和维护。

## 安装

- `ROLA` 每个版本都提供预构建的安装包，你可以直接[下载](https://github.com/rorolala-vcs/rorolala-vcs/releases/latest)，变更日志请查看 [CHANGELOG.md](./CHANGELOG.md)

- 若你需要更早期的版本，请访问[历史版本](https://github.com/rorolala-vcs/rorolala-vcs/releases)

**安装完成后**，你的计算机应当会多出 `rola` 命令行程序，若安装了桌面端，还会多出 `ROLALauncher` 和 `ROLADaemon` 两个程序

**`rola`**: 命令行程序，用于在终端操作 `rola` 工作区、保险库

**`ROLALauncher`**: 桌面端启动器，管理项目、保险库等，开启项目后如下：

<p align="center">
  <img src="./res/screenshots/rola-desktop-0.4.0.png" style="width: 100%;" alt="ROLADesktop">
</p>

**`ROLADaemon`**: 服务端的图形界面包装，用于启动和关闭服务端

<p align="center">
  <img src="./res/screenshots/gtk-daemon-gui.png" style="width: 80%;" alt="GTK daemon GUI">
</p>

## 设置服务端

**1. 服务端二进制**

要设置自己的服务器，只需要在服务端运行随包携带的 `rola-daemon` 二进制程序即可。

```bash
$ rola daemon
```

**2. 握手和验证**

要让其他人也能连接，需要在当前用户内存储一份与对方同名的公钥至如下路径

```toml
win = "C:\Users\{{USER}}\AppData\Local\rola\release\keys"
linux = "/home/{{USER}}/.local/share/rola/release/keys"
```

**3. 创建并注册保险库**

在权限可达的范围内，用 `rola init` 来创建保险库用于存储内容

```bash
$ mkdir vault && cd vault
$ rola init --vault
$ rola daemon register {{YOUR_NAME_SPACE}}
```

> [!Note]
>
> 在 `{{YOUR_NAME_SPACE}}` 处填写您的命名空间，后续将可以使用 `rola://address/namespace` 来连接至保险库
>
> **注意：**`rola-daemon` 的默认端口是 7717，可通过 `--port` 设置

## 贡献

我们非常欢迎贡献，你可以阅读 [CONTRIBUTING.md](./CONTRIBUTING.md) 详细了解！

## 开源许可

本项目基于 **MIT 许可证** 发布。

任何人都可以自由使用、复制、修改、合并、发布、分发、再许可，乃至销售本软件的副本，唯一的要求是在本软件的所有副本或重要部分中保留原始的版权声明与许可声明。

完整条款请参见 [LICENSE](./LICENSE)
