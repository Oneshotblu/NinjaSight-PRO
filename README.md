<p align="center"><img src="assets/icon.png" width="112" alt="NinjaSight Pro"></p>

<h1 align="center">NinjaSight Pro</h1>

<p align="center">Offline photo viewer, annotation editor and batch image resizer for Windows 10/11.</p>

<p align="center">
  <a href="https://github.com/Oneshotblu/NinjaSight-PRO/releases/latest"><img src="https://img.shields.io/github/v/release/Oneshotblu/NinjaSight-PRO?include_prereleases" alt="Latest release"></a>
  <img src="https://img.shields.io/github/downloads/Oneshotblu/NinjaSight-PRO/total" alt="Total downloads">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6" alt="Windows 10 | 11">
  <img src="https://img.shields.io/badge/Rust-000000" alt="Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-yellow" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Offline-100%25-brightgreen" alt="Offline: 100%">
</p>

## Download

Grab the latest package from the **[Releases](https://github.com/Oneshotblu/NinjaSight-PRO/releases)** page.

| Package | What it is |
|---|---|
| `NinjaSightPro-Setup-<version>.exe` | Installer: for you (no administrator rights) or for all users. When NinjaSight Pro is already installed it offers a one-click update that keeps your settings, your shortcuts and the Explorer integration. |
| `NinjaSightPro-<version>-Portable.zip` | No installation: unzip it anywhere and keep your settings next to the program, in `NinjaSight-data\`. |

No account, no cloud, nothing to sign up for.

### Installing

The setup asks **Install for**:

- **All users of this PC**: the program goes to `C:\Program Files\NinjaSight Pro` (the Program Files folder of your Windows) and every Windows account on this PC gets it. Installing and updating asks for administrator permission: Windows shows its prompt.
- **Only me**: the program goes to your own folder (`%LOCALAPPDATA%\Programs\NinjaSight Pro`) and only this Windows account gets it. It never asks for permission.

The setup starts on *All users* when this account is an administrator, and on *Only me* otherwise (it says so). If the Windows prompt is refused, a button installs the program only for you instead. When you install for all users, a copy that was installed only for you is removed (your settings are kept); the other way round, a copy for all users stays until you remove it from the setup's last page or from *Apps & features*. Starting the setup again on an installed copy offers a one-click update of the same place.

## Screenshots

| Viewer | Edit and annotate |
|---|---|
| <img src="docs/screenshots/viewer.png" width="100%" alt="Viewer with thumbnail strip"> | <img src="docs/screenshots/edit.png" width="100%" alt="Edit and annotate"> |

| Batch resize | Start screen |
|---|---|
| <img src="docs/screenshots/batch.png" width="100%" alt="Batch resize"> | <img src="docs/screenshots/start.png" width="100%" alt="Start screen"> |

## Features

### Viewer
- Pictures open instantly in a borderless, translucent overlay above the desktop.
- Mouse-wheel zoom centred on the cursor, drag or middle-button pan, double-click fullscreen, right-click menu.
- Draggable thumbnail strip, information overlay (name, resolution, format, size, zoom, "5 of 42"), auto-hiding toolbar.
- Folder navigation with the arrow keys, neighbour prefetching, drag and drop of files and folders.
- 180° / 360° photos are recognised and get a **Spherical view** (drag to look around, wheel to zoom).
- Transparent-background overlay: only the picture, the desktop behind keeps working and a video keeps playing.
- Slide windows, carousel and collage: several pictures on screen at once, then saved as one picture.
- Image browser for folders, recent files, recent projects and favourites; independent windows (Ctrl+N).

### Edit and annotate
- Arrows and lines (tip shapes for each end, tapered, white outline, rotation), text boxes and callouts, rectangles, ellipses, numbered markers, area highlight, spotlight, pen, highlighter.
- Blur, pixelate and vignette stay part of the saved picture, so a privacy blur can never be lost.
- Shapes and symbols menu: architecture, industrial safety, road, emergency and office symbols, all recolourable.
- Crop with fine rotation (straighten a tilted horizon), perspective correction, zoom to pixel level, white balance, levels, curves, sharpness, HDR fix, upscale.
- Repair and Colorize for old photos: removes yellowing, dust, scratches and grain; adds natural colours — all computed on your computer.
- Clone stamp, eyedropper, patch (rectangle or brush), shadow and angle on every object, any installed Windows font.
- Everything stays a separate, editable object: move, resize, rotate, group, copy/paste, undo/redo, objects panel. Ctrl+click selects several (Ctrl+drag = rubber band), Shift = 15° angles, square/circle, keep proportions.
- Projects (`.pvp`) keep the original picture plus every annotation, so a file can be reopened and changed later; safe saving with checksums and automatic recovery every 30 s.

### Resize and batch
- Presets (3840×2160 … 640×480, 50 %, 25 %, your own), fit within, fill and crop, exact size, width/height only, percentage, longest side, don't enlarge.
- Lanczos, bicubic, bilinear, nearest, sharpening after resize.
- Output: same as original, JPEG, PNG, WEBP, BMP, TIFF, HEIC; keep or strip EXIF; keep the colour profile.
- Batch processor (Ctrl+B): files and folders with sub-folders, queue preview, naming patterns, conflict handling, multi-threaded, cancel without corrupting finished files.
- Replacing or overwriting keeps the file's creation, modification and access dates, attributes, EXIF and other metadata.
- Keep the original dates when copying, optional upscaling before resizing, estimate of the output size.
- Watermark: text or picture, 9 positions, tiled, diagonal or bottom strip, with opacity, size, rotation and spacing.
- Reusable profiles for repeat jobs.

### Screenshot
- System-wide shortcut (default Ctrl+Shift+X) works even when NinjaSight Pro is closed, thanks to a tiny background helper.
- Native overlay that freezes the screen 1:1 on every monitor: whole work area, one monitor, or a drawn area.
- Left drag = free area, right drag = common ratios (1:1, 3:2, 4:3, 16:9, 16:10, 21:9, 32:9), middle drag = paper sizes (A4, A3, A5, Letter, Legal, Tabloid).
- The area can still be moved, resized, nudged and kept at its ratio after it is drawn.
- Action bar right below the area: save in the chosen folder, save as, copy, open in Edit, Quick Share.
- Also on the desktop and folder right-click menus.
- **Burst mode** (off by default, Settings › Screenshot › Burst mode; Ctrl+Shift+B or the camera menu): choose an area as above, but on the live screen, so a video keeps playing. A thin frame marks the area (outside it, so it is never in the pictures) and a small bar shows the shot counter, with *Change area* and *Stop*. Every left click inside the area saves a picture of it in the burst folder (default: the screenshot folder) as `Burst <date> <time> 001.png`, 002… Clicks inside the area are taken by burst mode; clicks outside go to the other programs. Esc, Stop or the shortcut again ends it.

### Find duplicates
- Folder scan on the left, duplicate groups on the right, comparison grid in the middle (2 to 16 pictures at once).
- The grid zooms every picture together so details can be compared; each group is shown on its own.
- Tick the pictures to remove, then delete them in one go; opened from the folder right-click menu too.

### Print and export
- Print window with real page previews of the chosen printer, 1 to 20 pictures per page, margins, spacing, captions, rotation, drag to swap.
- Export to PNG, JPEG, WEBP or PDF, with or without annotations, at a chosen resolution and quality.
- PDF page size (A4, A3, A5, Letter, Legal, fit), orientation, margins and several pictures per page, in one operation.

### Supported formats
- Pictures: JPG/JPEG, PNG, BMP, GIF, TIFF/TIF, TGA, WEBP, HEIC/HEIF, AVIF, JPEG 2000 (.jp2/.j2k/.jpf/.jpx) and camera RAW (DNG, CR2, CR3, CRW, NEF, NRW, ARW, SRF, SR2, ORF, RW2, RAF, PEF, SRW, ERF, KDC, DCR, MRW, 3FR, IIQ, MOS, MEF, RWL, ARI).
- Every format can be viewed, edited and saved; HEIC/HEIF works without the Microsoft extension.
- Camera RAW files are never overwritten: edits are saved as DNG beside them, or exported to any other format.
- EXIF orientation and HEIF rotation are applied automatically; image sequences can be stepped through.
- All codecs are free and open-source libraries, no commercial licences.

### Windows integration
- "Open with NinjaSight Pro" for every picture type, "Resize with" and "Find duplicates with" on folders.
- `.pvp` association, Default-apps registration, optional screenshot entries in the desktop and folder menus.
- Installed for you (no administrator permission) or for all users (Program Files, administrator permission); the uninstaller is listed in Apps & features.
- Settings are stored per user with a fallback folder that is shown when the usual one is not writable.

## Keyboard shortcuts

The full list is in **[SHORTCUTS.md](SHORTCUTS.md)**; every shortcut can be changed in Settings › Shortcuts.

| Key | Action |
|---|---|
| → / ← | Next / previous picture |
| F / F11 | Fullscreen |
| E | Annotate (enter / leave) |
| Ctrl+B | Batch processor |
| Ctrl+E | Export |
| Ctrl+Shift+P | Print |
| Ctrl+F | Find duplicates |
| Ctrl+Shift+X | Screenshot (also system-wide) |
| Ctrl+S | Save project |

## Privacy

NinjaSight Pro works offline. The only connection it ever makes is the update check: it reads the public list of releases from GitHub and nothing else — no telemetry, no analytics, nothing about you or your pictures is sent. You can switch the check off in Settings › General.

## Build from source

Requirements:

- Windows 10/11 64-bit
- Rust stable, version 1.85 or newer, with the MSVC toolchain (`x86_64-pc-windows-msvc`)
- Visual Studio Build Tools with the "Desktop development with C++" workload

```
git clone https://github.com/Oneshotblu/NinjaSight-PRO.git
cd NinjaSight-PRO
cargo build --release        # target\release\ninjasight-pro.exe
```

The distribution packages are built by the script:

```
powershell -ExecutionPolicy Bypass -File .\build-dist.ps1
```

It compiles the release, runs the tests and writes `NinjaSightPro-Setup-<version>.exe` and `NinjaSightPro-<version>-Portable.zip` into `dist\`.

### Publishing a release

Set the version in `Cargo.toml` and add a `### New in X.Y.Z` section to `CHANGELOG.md`, then run `.\publish-release.ps1`:
it builds the packages, commits and pushes, creates the GitHub release with the next name of the tag sequence and uploads
both packages. `-DryRun` prints the version, the tag and the release notes without building, committing or writing anything on GitHub.

Tests: `ninjasight-pro.exe --selftest <folder>` for the end-to-end tests and `ninjasight-pro.exe --uitest <folder>` for the interface tests.

The application icon (`assets/icon.ico`) is embedded at compile time by `build.rs`.

## Project layout

| Module | Purpose |
|---|---|
| `app*`, `canvas`, `chrome` | windows, overlay viewer, zoom and pan, toolbars |
| `edit` | photo panel: crop, perspective, colour and tone, repair and colorize |
| `annot`, `annot_ui` | annotation model, hit-testing and the annotation tools |
| `render`, `fonts` | one renderer for screen and export, Windows fonts |
| `batch`, `batch_ui` | batch resize engine and its window |
| `screenshot`, `shotnative` | capture overlay, the system-wide shortcut and the background helper |
| `burst` | burst screenshot mode (live area, one picture per click) |
| `duplicates`, `dup_ui` | duplicate scan and the comparison grid |
| `print`, `pdf` | print preview and the PDF writer |
| `project`, `doc` | the `.pvp` container, safe saving and undo history |
| `updates` | update check and what's new |
| `explorer` | Explorer integration, installer and uninstaller |
| `imaging`, `services` | decoding, encoding, thumbnails, prefetching |

## Changelog

Version history is in **[CHANGELOG.md](CHANGELOG.md)**.

## Support the project

NinjaSight Pro is free. If it saves you time, you can support its development:

| PayPal | Satispay |
|---|---|
| <img src="assets/paypal-qr.png" width="180" alt="PayPal"> | <img src="assets/satispay-qr.png" width="180" alt="Satispay"> |

## License

MIT — see **[LICENSE](LICENSE)**. Copyright (c) 2026 Oneshotblu.

Third-party crates keep their own licences (MIT/Apache-2.0, BSD, MPL-2.0, LGPL-2.1 for `rawler`); see `Cargo.lock` for the full list.
