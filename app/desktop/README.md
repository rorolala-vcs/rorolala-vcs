# RorolalaDesktop

## Introduction

`RorolalaDesktop` is the product built on Plinth. It supplies the answers the framework cannot know, the configuration root under the product's own user data, the window's picture and the dock a called run opens, and it ships the File System, Git, Rorolala, Terminal and Sight plugins.

## Boundary

`Core` is the implementation assembly, not a program: the shell, the `PlinthHost` program and the plugin contract live in `plinth-host`, which the build clones into `THIRD_PARTY/PlinthHost` at the commit it pins, and a host built without this assembly runs the same shell with no plugins. `Plugins` holds the plugins that ship with the product. The command line reaches the product through `rola desktop`, which runs `PlinthHost`, and the product's own launcher is `app/launcher`.
