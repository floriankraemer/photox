# photox

A fast image viewer for Windows, Linux and macOS.

- Opens JPEG, PNG, GIF, WebP, BMP, TIFF, ICO, TGA, QOI, PNM and SVG with built-in decoders; HEIC/HEIF, AVIF, JPEG XR and camera RAW through the operating system's codecs (Windows Imaging Component, macOS ImageIO) and RAW embedded previews.
- Decodes at screen size and prefetches neighbours, so moving through a folder is instant.
- Filmstrip of the folder's images (uses the OS thumbnail cache), can be turned off.
- Rotate (lossless for JPEG) and resize, to a copy or the original.
- Six languages: English, Deutsch, Українська, Español, Français, 简体中文.

## Install

Download from the [releases page](https://github.com/floriankraemer/photox/releases):

- Windows: `photox_<version>_windows-x86_64.msi` (installer) or the `.zip` (portable).
- Debian, Ubuntu and derivatives: `sudo apt install ./photox_<version>_linux-x86_64.deb` (`linux-arm64` for ARM).
- Any Linux distribution: the `.flatpak` bundle (`flatpak install --user photox_<version>_linux-x86_64.flatpak`) or the `.tar.gz`.
- macOS (Apple Silicon): the `.dmg`, or the `.tar.gz`. The app is not notarized: on first start use right-click → Open.

The `latest` pre-release tracks the head of `master`.

## Build

- `make build-windows` writes `dist/windows/photox.exe`; `make msi` turns it into `dist/windows/photox.msi`.
- `make deb` writes `dist/linux/photox_*.deb`.
- The Flatpak bundle is built in CI from `packaging/flatpak/`.

## Contributing

Commits and pull request titles follow [Conventional Commits](https://www.conventionalcommits.org/): `fix` bumps the patch version, `feat` the minor version.
Releases are cut by pushing a `vX.Y.Z` tag; the workflow builds every package and creates a draft release.

