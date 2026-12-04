# CLAUDE.md

photox: performance-first image viewer. Rust 2024 workspace, egui/eframe 0.37. Structure and conventions copied from sibling `../fx-explorer` (read its CLAUDE.md for the original patterns).

## Commands

No Rust toolchain on the Windows host; everything runs in Docker.

```
make test-container   # fmt --check + clippy -D warnings + tests in the Linux image
make build-windows    # dist/windows/photox.exe (mingw cross build)
```

## Architecture (dependencies point down only)

- `px-core`: decoding (`decode/`: jpeg scaled IDCT, raster via `image`, anim, svg via resvg, raw embedded preview, `system/` WIC on Windows + ImageIO on macOS), EXIF orientation, transforms, saving. No UI.
- `px-thumbs`: copy of fx-thumbs (OS thumbnail caches + in-process fallback). Used for the filmstrip.
- `px-app`: UI-agnostic view-model. `Viewer` (folder, current image, worker pool, decoded LRU cache, prefetch, filmstrip thumb scheduler, pending rotations), `Settings` (TOML in `<config>/photox/settings.toml`), `i18n`, `logging`. Background results carry a generation counter; stale ones are dropped. No egui.
- `px-gui`: egui presentation only; renders state and forwards input. Binary `photox`.

## Performance rules

- Never decode, list directories or touch the disk on the UI thread.
- Decode at viewport size (JPEG scaled IDCT); full resolution only when zoomed past it.
- Prefetch neighbours; re-upload a texture only when `ShownImage::key` changes.
- Filmstrip lays out only visible tiles and requests thumbs only for them.

## Code quality

Same as fx-explorer: small functions, max 2 control-flow levels per function, clippy `excessive_nesting` 4, `cognitive_complexity` 15, `too_many_lines` 80, `too_many_arguments` 7 (clippy.toml). Fix by restructuring, never `#[allow]`.

## i18n rules

- No user-facing string literal in px-gui. Use `t("key")`, `tr("key", &[("name", v)])`, `tn("key", n, &[])` from `px_app::i18n`.
- Catalogs `crates/px-app/locales/{en,de,es,fr,uk,zh-CN}.toml`; English is source and fallback. Every key in all six; test `every_catalog_matches_english` enforces it.
