# Lanterna

A fast, beautiful desktop video player for Windows and macOS, built in Rust on [libmpv](https://mpv.io/). Named after the *lanterna magica*, the projector that put moving pictures on the wall long before cinema.

**Website:** https://lanternaplayer.com

**Download:** the latest installers (Windows `.exe`, macOS `.dmg`) are on the [Releases page](https://github.com/Franz-89/lanterna-player/releases/latest).

## Requirements

### Windows

- Windows 10 (version 1809 or later) or Windows 11, 64-bit.
- No administrator rights: the installer installs for the current user only.

The installer is not code-signed yet, so Windows SmartScreen may warn on first run: choose **More info**, then **Run anyway**.

### macOS

- macOS 14 Sonoma or later, on Apple Silicon or Intel (universal app).
- Open the `.dmg` and drag Lanterna to Applications.

The app is not notarized by Apple yet, so macOS blocks it on first launch: open **System Settings > Privacy & Security**, scroll down and choose **Open Anyway**.

## This repository

This repository hosts the website (`site/`, published with GitHub Pages) and the release downloads. The player's source code lives in a separate repository.
