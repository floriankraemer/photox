<p align="center"><img src="assets/icon.png" alt="photox logo" width="128"></p>

# photox

[![CI](https://github.com/floriankraemer/photox/actions/workflows/test.yml/badge.svg?branch=master)](https://github.com/floriankraemer/photox/actions/workflows/test.yml)
[![Tests](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/floriankraemer/photox/badges/tests.json)](https://github.com/floriankraemer/photox/actions/workflows/quality.yml)
[![Coverage](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/floriankraemer/photox/badges/coverage.json)](https://github.com/floriankraemer/photox/actions/workflows/quality.yml)
[![codecov](https://codecov.io/gh/floriankraemer/photox/graph/badge.svg)](https://codecov.io/gh/floriankraemer/photox)
[![Quality Gate](https://sonarcloud.io/api/project_badges/measure?project=floriankraemer_photox&metric=alert_status)](https://sonarcloud.io/summary/new_code?id=floriankraemer_photox)
[![Maintainability](https://sonarcloud.io/api/project_badges/measure?project=floriankraemer_photox&metric=sqale_rating)](https://sonarcloud.io/summary/new_code?id=floriankraemer_photox)
[![Reliability](https://sonarcloud.io/api/project_badges/measure?project=floriankraemer_photox&metric=reliability_rating)](https://sonarcloud.io/summary/new_code?id=floriankraemer_photox)
[![Security](https://sonarcloud.io/api/project_badges/measure?project=floriankraemer_photox&metric=security_rating)](https://sonarcloud.io/summary/new_code?id=floriankraemer_photox)
[![CodeQL](https://github.com/floriankraemer/photox/actions/workflows/codeql.yml/badge.svg?branch=master)](https://github.com/floriankraemer/photox/actions/workflows/codeql.yml)
[![License](https://img.shields.io/github/license/floriankraemer/photox)](LICENSE)

A fast image viewer for Windows, Linux and macOS.

![photox showing a folder of images with the filmstrip](docs/screenshot.png)

- Opens JPEG, PNG, GIF, WebP, BMP, TIFF, ICO, TGA, QOI, PNM and SVG with built-in decoders; HEIC/HEIF, AVIF, JPEG XR and camera RAW through the operating system's codecs (Windows Imaging Component, macOS ImageIO) and RAW embedded previews.
- Decodes at screen size and prefetches neighbours, so moving through a folder is instant.
- Filmstrip of the folder's images (uses the OS thumbnail cache), can be resized by dragging its handle or turned off.
- Rotate (lossless for JPEG) and resize, to a copy or the original.
- Six languages: English, Deutsch, Українська, Español, Français, 简体中文.

## Install

Download from the [releases page](https://github.com/floriankraemer/photox/releases):

- Windows: `photox-v<version>-windows-x86_64.msi` (installer) or the `.zip` (portable).
- Debian, Ubuntu and derivatives: `sudo apt install ./photox-v<version>-linux-x86_64.deb` (`linux-arm64` for ARM).
- Any Linux distribution: the `.flatpak` bundle (`flatpak install --user photox-v<version>-linux-x86_64.flatpak`), the `.AppImage` (x86_64) or the `.tar.gz`.
- macOS (Apple Silicon): the `.dmg`, or the `.tar.gz`. The app is not notarized: on first start use right-click → Open.

The `latest` pre-release tracks the head of `master`.

## Build

- `make build-windows` writes `dist/windows/photox.exe`; `make msi` turns it into `dist/windows/photox.msi`.
- `make deb` writes `dist/linux/photox_*.deb`.
- The Flatpak bundle is built in CI from `packaging/flatpak/`.

## Contributing

Commits and pull request titles follow [Conventional Commits](https://www.conventionalcommits.org/): `fix` bumps the patch version, `feat` the minor version.
Releases are cut by pushing a `vX.Y.Z` tag; the workflow builds every package and creates a draft release.

## License

Copyright © 2026 Florian Krämer.

photox is free software: you can redistribute it and modify it under the terms of the [GNU General Public License](LICENSE), version 3.
It comes with no warranty.
