# Plinth

## Introduction

`Plinth` is the Avalonia desktop host framework behind RorolalaDesktop. It owns the shell window, the docking tree and the five layouts, the preferences and the look, the plugin boundary, the single instance and the crash report, and it ships the `PlinthHost` program that runs the shell over an implementation laid beside it.

## Boundary

Plinth does not decide what a product is. The configuration root, the program icon, the dock a called run opens, the plugin directory and the translation directory come from an `IPlinthApplication` under `application/` beside `PlinthHost`; a host with no such assembly runs the same shell with no plugins. File operations, version control and material previews belong to the plugins, and the product that ships them lives in `app/desktop`.
