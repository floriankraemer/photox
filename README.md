# photox

A fast image viewer for Windows, Linux and macOS.

- Opens JPEG, PNG, GIF, WebP, BMP, TIFF, ICO, TGA, QOI, PNM and SVG with built-in decoders; HEIC/HEIF, AVIF, JPEG XR and camera RAW through the operating system's codecs (Windows Imaging Component, macOS ImageIO) and RAW embedded previews.
- Decodes at screen size and prefetches neighbours, so moving through a folder is instant.
- Filmstrip of the folder's images (uses the OS thumbnail cache), can be turned off.
- Rotate (lossless for JPEG) and resize, to a copy or the original.
- Six languages: English, Deutsch, Українська, Español, Français, 简体中文.

Build: `make build-windows` writes `dist/windows/photox.exe`.
