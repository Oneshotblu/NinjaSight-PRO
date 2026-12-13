# NinjaSight Pro

Offline Windows photo viewer, annotation editor and batch image resizer.

**Open instantly · View naturally · Annotate precisely · Resize efficiently · Save everything · Continue editing anytime.**

- No accounts, no cloud, no telemetry, no internet connection needed.
- HEIC / HEIF support is built in (pure-Rust decoders); no Microsoft HEIF/HEVC extension is required.

## Features

### Viewer (floating overlay)
- Opens pictures in a borderless, translucent overlay above the desktop; the picture stays the focus.
- Formats: JPG/JPEG, PNG, BMP, GIF, TIFF/TIF, TGA, WEBP, HEIC/HEIF (incl. iPhone grid photos, rotation, colour profiles converted to sRGB, image sequences: Ctrl+←/→), AVIF, JPEG 2000 (.jp2/.j2k/.jpf/.jpx) and camera RAW (DNG, CR2, CR3, CRW, NEF, NRW, ARW, SRF, SR2, ORF, RW2, RAF, PEF, SRW, ERF, KDC, DCR, MRW, 3FR, IIQ, MOS, MEF, RWL, ARI).
- Every format can be viewed, edited and saved. Libraries are all free/open-source (no commercial licences): AVIF = avif-parse (MPL-2.0) + rav1d (BSD-2) to read, rav1e/ravif (BSD) to write; JPEG 2000 = dicom-toolkit-jpeg2000 (MIT/Apache, lossless .jp2 output); RAW = rawler (LGPL-2.1); TGA/GIF/TIFF = image (MIT/Apache). Camera RAW files are never overwritten: edits are saved as DNG (Adobe's open, royalty-free RAW format) beside them, or exported to any other format.
- EXIF orientation applied automatically; HEIF container rotation honoured.
- Mouse-wheel zoom centred on the cursor (smooth), drag to pan, middle-button pan, double-click fullscreen, right-click menu.
- Folder navigation with arrow keys (follows the folder order, HEIC included), prefetching of neighbours for instant display.
- Thumbnail strip, information overlay (name, resolution, format, size, zoom, “5 of 42”), auto-hiding floating toolbar.
- Image browser (B): folder grid with sorting (name, date, size, type), recent files, recent projects, favourites.
- Multiple windows: every launch is an independent viewer; “Open in new window” (Ctrl+N).
- Drag and drop of files and folders.

### Annotate (Greenshot-style, non-destructive)
- Text boxes and callouts (font family, size, bold, italic, alignment, colours, background, border, corner radius, shadow, transparency, optional number badge), freehand pen, highlighter, lines, arrows, double arrows, rectangles, ellipses/circles, numbered markers, area highlight, spotlight, blur, pixelate.
- Select, move, resize (handles), rotate (rotation handle or angle field), multi-select (Shift/rubber band), duplicate, copy/paste, bring forward/send backward, group/ungroup, undo/redo (Ctrl+Z / Ctrl+Y), nudge with arrow keys.
- Objects panel (O): list, rename, show/hide, reorder, groups.
- Annotations always stay separate editable objects; the picture is never modified.

### NinjaSight Project (.pvp)
ZIP container:

| Entry | Content |
|---|---|
| `mimetype` | `application/x-ninjasight-project` |
| `manifest.json` | format name, `format_version`, `min_reader_version`, app version, created/modified timestamps, SHA-256 + size of every entry |
| `original_image/<file>` | the original picture, byte-for-byte (stored, not recompressed) |
| `annotations.json` | `schema_version`, image size, rotation, `next_id`, annotations (tagged JSON objects), groups |
| `metadata.json` | title, source path/name/format/size, original size, EXIF summary, resize history |
| `preview.jpg` | flattened 512 px preview (used for thumbnails) |

- Unknown fields from newer versions are kept when saving again (forward compatibility).
- Safe saving: written to `name.pvp.tmp`, verified (checksums), previous file kept as `.bak` during the swap, then renamed. Interrupted saves are detected and can be recovered (“Open recovered copy”).
- Automatic recovery: unsaved annotations are saved every 30 s (configurable); after a crash the next start offers to recover them.

### Resize (Fast-Image-Resizer-style)
- Single picture: presets (3840×2160 … 640×480, 50 %, 25 %, your own), fit within, fill & crop (with on-picture crop preview), exact size, width/height only, percentage, longest side; don't enlarge; portrait-aware presets.
- Lanczos, bicubic, bilinear, nearest; sharpening after resize.
- Output: same as original, JPEG (quality 1–100), PNG (lossless), WEBP (lossy/lossless), BMP, TIFF, HEIC; keep or strip EXIF; keep colour profile; background colour for transparency.
- Live new size, scale %, original file size and estimated output size.
- Projects: **Resize project** (scales picture and every annotation, stays editable) and **Export resized annotated image** (flattened).
- Batch processor extras: optional **upscaling** before resizing (local processing only), **keep the original files' dates**, watermark with a live **preview** and system fonts, and an **Estimate output size** button (between *Include subfolders* and *Remove selected*) that shows the approximate size after processing next to each file's current size.
- Batch processor (Ctrl+B): files/folders (with sub-folders), drag & drop, queue preview and removal, naming pattern (`{name}{suffix}`, `{width}`, `{height}`, `{percent}`, `{counter}`, `{date}`, `{format}`, `{ext}`), same folder / sub-folder / chosen folder (keeps structure) / replace originals (explicit confirmation), conflict handling (number, skip, overwrite), multi-threaded, progress (total, completed, failed, skipped, remaining, current file), cancel without corrupting finished files, reusable profiles.

### Export
PNG, JPEG, WEBP, PDF; with or without annotations; resolution (percentage or width); quality; PDF page size (A4, A3, A5, Letter, Legal, fit), orientation, margins, 1/2/4/6/9 pictures per page, captions; several files (pictures or projects) in one operation.

### Windows integration
Settings › Windows integration (per user, no admin rights): “Open with” for all picture types, right-click “Open with NinjaSight Pro”, “Resize with NinjaSight Pro”, folder “Batch resize with NinjaSight Pro” and “Find duplicates with NinjaSight Pro” (also on the empty area inside a folder), `.pvp` association, Default-apps registration. Paths with spaces and non-ASCII characters are supported.

### Screenshot
Direct capture: the shortcut, the desktop right-click entries and the in-app buttons start a light native overlay (no NinjaSight window) that freezes the screen at its real resolution on every monitor (per-monitor DPI aware) and draws it 1:1. Drag an area (Shift = square, snaps to photo ratios), Space = whole desktop, M = monitor under the mouse, Esc / right-click = cancel; then a small menu: Save directly, Save as, Copy, Open in NinjaSight Edit, Quick Share. Details: Camera button (top right) or the system-wide shortcut (default Ctrl+Shift+X, configurable in Settings › Screenshot, several keys allowed): whole work area (all monitors), one monitor, or an area drawn on a frozen copy of the screen with live W × H pixels and snapping to 1:1, 3:2, 2:3, 4:3, 16:9… The NinjaSight window, when open, always stays in the capture (it is never hidden). The selection frame is drawn off-screen and only the changed parts are repainted, so it follows the mouse smoothly; the instructions are centred at the top of the monitor under the mouse. Afterwards: Save directly (folder from the settings, default Pictures\Screenshot), Save as (chosen in the image browser), Copy to clipboard, Open in Edit, Send with Quick Share (if installed). Also on the Windows right-click menu of the desktop and of folders (*Screenshot with NinjaSight Pro* › area, whole work area, monitor under the mouse, choose…), selectable during installation; on Windows 11 it is under *Show more options*. Command line: `NinjaSightPro.exe --shot area|whole|monitor|menu`. **Always ready** (asked during installation, switch in Settings › Screenshot): a tiny helper (`--shot-helper`) starts with Windows and waits for the shortcut even when NinjaSight Pro is closed; while a NinjaSight window is open that window handles the shortcut. Uninstalling stops and removes the helper.

### Edit retouch tools
Eyedropper (pick a colour from the photo), clone stamp (Alt+click a source, then paint; zoom and position stay put between strokes), patch in two styles: **Rectangle** (select a damaged area, drag it onto a clean one: seamless blend) or **Brush** (paint the damage in as many passes as needed with a resizable soft brush, Alt or Erase removes parts; press *Replace…* only when the selection is complete, drag onto a clean area, check the preview and *Apply replacement*). Pen strokes can be normalized (smoothed) and vectorized: a vectorized stroke shows its curve points (squares) and direction handles (circles); drag a point to move it, a handle to bend the curve (the opposite handle follows; Alt = corner point), *Remove handles* keeps the curve as it is. Spotlight areas can be rectangular or round; the rest of the picture is darkened only once, however many areas are added.

Arrows and double arrows: tip shapes (triangle, barbed, open, dot, diamond, bar, none) chosen separately for each end, tip size, tapered line, white outline. Every line, arrow, shape, pen stroke and highlight can have a soft, blurred **shadow** (with distance; the same on screen and in saved pictures) and an **Angle** (rotation of boxes and shapes, direction of lines and arrows, turning of pen strokes). Text boxes and the watermark can use **any font installed in Windows**; the 3 fonts you use most are listed first and as quick buttons at the top.

Photo panel (shutter icon): crop, perspective, white balance, levels, curves, **Sharpness** (edge-aware), **HDR fix** slider (for washed-out or too bright captures from HDR monitors; 0 = off, 50 = standard gentle fix, 100 = strong; it changes only levels, mid-tones and saturation, never clips highlights at 50; the automatic correction of captures has its own strength in Settings › Screenshot; also automatic in Settings › Screenshot), **Upscale** 1.5×/2×/3×/4× with detail recovery (computed on this computer), save. The histogram stays in the bottom-left corner, above the thumbnail strip.

### Watermark
Resize panel and batch processor: text or picture watermark, single (9 positions), tiled grid, diagonal repeat or bottom strip; opacity, size, rotation, spacing.

### More in Edit (1.2)
- Font colour of text notes and callout boxes, and number colour of markers and numbered notes (or Auto).
- Ctrl+X, Ctrl+C, Ctrl+V cut, copy and paste the selected objects (text copied from other programs is pasted as a text note).
- **Vignette** (G): darkens or tints everything around an oval, with strength and softness.
- **Magnifier** (M): a round lens showing a chosen spot enlarged; move and resize the lens, drag its small circle to choose the spot, set the zoom.
- Patch, Brush mode: hold **Alt + left button** to paint the area to repair (several passes), then **left click** (or drag) on a clean spot to copy from it; check the preview and press Enter or *Apply replacement*.
- Font picker: type in *Search system fonts…* to filter; the list stays open while typing.
- **Symbols** in the Shapes menu (also Industry, Packaging & handling, Business & office groups): architecture (north arrow, section/detail/level marks, door, window, stairs, column, grid, dimension…), industrial safety (warning, mandatory and prohibition signs), road signs, emergency and fire signs, and general icons, all recolourable (plate, border, symbol).

### Collage
The composition preview shows the pictures themselves, numbered in order. *As arranged on screen* also includes the picture shown in the centre of the viewer (its visible part, behind the slide windows; a tick in the list leaves it out). Settings › Collage: folder (default Pictures\Collage), file name pattern ({date} {time} {counter} {count} {layout}), save directly or ask every time, open the new collage. Except for *As arranged on screen*, drag a picture onto another to swap them, or use ▲ ▼ in the list.

### New in 1.2.2
- **Image browser for every file choice:** opening pictures and projects, adding files and folders (batch, export, slides, duplicates, watermark picture), choosing folders (settings, output) and *Save as* (projects, copies, exports, screenshots, collages) all use the program's own image browser instead of the Windows dialog, with a file-name bar, *New folder…* and confirmation before replacing a file. The start screen has *Image browser*, *Open project*, *Batch resize* and *Find duplicates*, each with its keyboard shortcut written under it.
- **Clone properties** (Edit, property bar): click an object to copy its look (colours, line, fill, font, border, shadow, opacity…), then click another object to give it to it; hold Ctrl to give it to several objects; Esc stops.
- **Ctrl while rotating** (rotation handle, the end of a line or arrow, or the Angle field): 15° steps.
- The thickness and size values in Edit are measured against the monitor, so showing or hiding toolbars, panels or the whole interface never changes them.
- The Shapes and symbols menu has a light grey background (better contrast for the drawings) and shows the shapes as pictures.
- Settings are ordered General › Viewer › Screenshot › Annotation › Collage › Resizer › Shortcuts › Windows integration.
- About: developed privately by Oneshotblu with A.I. tools, not for profit.

### New in 1.2.27
- **Screenshot hint smaller and always on the monitor under the mouse:** the note at the top of the capture screen uses smaller text, wraps onto more lines when it does not fit, and is kept inside the monitor where the mouse pointer is (before, on a narrow monitor it ran onto the next one).

### New in 1.2.26
- **Fixed: the vignette was not saved in the picture.** In Edit, *Overwrite the original* and *Save a copy* left out every drawn object unless "Include annotations in the picture" was ticked (off by default), and the vignette is such an object. Photo effects — **vignette, blur and pixelate** — are now always part of the saved picture (a privacy blur can no longer be lost); notes, arrows and shapes still follow the checkbox.

### New in 1.2.25
- **Fixed: the screenshot shortcut sometimes did nothing while NinjaSight Pro was open.** When the program starts, the background helper still holds the shortcut for a moment, so the program could not take it; it tried again only while redrawing its window — and an idle window does not redraw. Meanwhile the helper had let the shortcut go, so nobody answered it in other windows. The shortcut thread now tries again by itself every second until it holds the shortcut.

### New in 1.2.24
- **Close button with the interface hidden:** after hiding the interface with Space, a close X appears at the top right — in the same place as the normal one — when the mouse comes near that corner.
- **The setup closes by itself after an update:** a 5-second countdown, with *Keep open* to stop it.
- **What's new in the update screen:** the setup always lists the improvements since the version you have installed.
- Project folder tidied (old build cache removed; sources, documentation and build script untouched).

### New in 1.2.23
- **Edit › Crop can turn the frame finely** (straighten a tilted horizon or document): the *Angle* slider and field in the Crop bar and in the Photo panel (−45° … +45°, steps of 0.1°, *0°* resets), or drag the round handle above the frame (Shift = whole degrees). The handles resize and move the frame in its turned direction; the frame shrinks by itself so it never leaves the picture (no empty corners). *Apply crop* straightens the picture and cuts it to the frame; annotations follow; one undo step ("Crop and straighten").

### New in 1.2.22
- **Overlay with transparent background** (Settings › Viewer › Window size): the window stays fixed like the normal overlay (it is no longer resized to each picture); only the dark backdrop is left out, so the screen behind stays visible and a video keeps playing.
- **Drag the thumbnail strip** with a finger or with the left mouse button held down: the pictures slide under it, and on release the one in the centre frame opens. A click on a thumbnail still opens it; wheel and right-click menu are unchanged.

### New in 1.2.21
- **Floating picture** (Settings › Viewer › Window size): no dark backdrop over the screen, so the desktop behind stays visible and a video keeps playing (changed in 1.2.22: the window now stays fixed).
- **Settings window** opens as tall as the screen allows (less scrolling).
- **Less memory:** for photos over 12 megapixels only the next picture is preloaded (not also the previous one: about 100 MB less with 24-MP photos); at most 250 thumbnails are kept in memory (was 600).
- **Project folder cleaned:** old trial builds (about 36 GB), test screenshots, test photos and helper scripts removed; only sources, assets, documentation, the build script and the current packages remain.

### New in 1.2.20 — Colorize fixed
- **Colorize no longer turns everything green.** Foliage was recognised as "more textured than the photo's average", so on a grainy print half the picture qualified. Now foliage must be clearly more textured than the film grain (measured in the smoothest parts of the photo), darker than stone or paving, at the photo's edges and not mostly in its centre (people, hair, patterned clothes), and never more than about a third of the photo. The "lawn along the bottom" rule is gone (in grey it cannot be told from cobbles — a Pen hint colours a lawn).
- **More real colours, less sepia:** skin (compact, very smooth mid-bright areas: faces, necks, arms) gets a skin tone; studio backdrops and walls a quiet neutral; clouds inside the sky white-grey; everything else a restrained natural tone instead of one warm tone everywhere.
- **The Colour slider works after Colorize:** it changes the colours of the colorized photo right away — 0 = back to black and white, 100 = natural, 200 = vivid — in the same undo step (as long as nothing else was edited in between). Before, it was only read when Colorize started.
- Colour hints stay closer to their own area.

### New in 1.2.19 — old photos: Repair and Colorize
In Edit › Photo panel › **Old photos**. Processing starts only when you press a button; meanwhile the same animated loading icon as the duplicate search is shown over the photo, with what it is doing and a progress bar. Each is one step you can undo. Everything runs on this computer (no AI service, nothing uploaded).
- **Repair** removes the yellowing / sepia fading (a black-and-white print becomes neutral grey; a faded colour photo gets its colours back), takes out **dust, spots and fine scratches** (only small isolated specks and thin lines — hair, foliage and patterned cloth are left alone), reduces film grain with an edge-preserving filter, restores contrast and depth, and sharpens gently.
- **Colorize** gives a black-and-white photo natural colours: blue **sky**, green **trees, bushes and lawns** (in outdoor photos), warm natural tones for **skin**, wood, brick and fabric, cream highlights. The colours follow the edges of the picture and are laid on the original brightness, so no detail is lost. *Colour* sets the strength (100 = natural).
- **Colour hints:** before Colorize, draw rough **Pen** strokes in the colours you want on areas (a dress, a car, a door…): each colour spreads up to the edges of its area. The strokes are removed after colouring (Undo brings them back).
- Best result: Repair first, then Colorize. A 24-megapixel photo takes about 1.5 s (Repair) and 0.2 s (Colorize).
- Note: this is image processing, not artificial intelligence — it cannot know the real colour of a dress or a car; use colour hints for those.

### New in 1.2.18 — visual and performance fixes
- **Image browser no longer burns the processor on an unreadable file:** when the selected file could not be previewed, the preview was reloaded on every frame (about 230 times a second, with a spinning icon). It is now tried once per version of the file and shows "No preview for this file".
- **Less memory on folders of large photos:** thumbnails and previews decode at most two large pictures (over 8 megapixels) at the same time. On a folder of twenty 24-MP photos the peak went from about 1.2 GB to about 0.8 GB; small pictures are still made four at a time.
- **Scroll bars are visible** wherever there is more to scroll (before, they appeared only under the mouse, so long panels looked cut off).
- **Batch resize window:** the options column now reaches the bottom bar (an empty band was left and the options below "Sharpen" seemed missing); the progress and buttons are pinned at the bottom.
- **Settings:** one steady width for every tab, with the tab row on one line (the window changed width from tab to tab); the Screenshot tab describes the left / right / middle drags.
- **Image browser toolbar** stays on one line (the folder path box takes the room that is left).
- **Print:** the seven "pictures per page" buttons share one row ("20" wrapped alone).
- **Resize panel:** "Swap for portrait pictures" no longer runs past the panel's edge (full explanation in its tooltip).
- Checked and fine: the program draws nothing while idle (start screen, viewer, Edit, batch, settings, browser, spherical view; 0 frames in 8 quiet seconds), a 24-MP JPEG opens in well under a second.
- Diagnostic for developers: with `NINJASIGHT_IDLE_PROBE=<file>` (and optionally `NINJASIGHT_IDLE_SKIP=<seconds>`), `--screenshot` stays open for 8 more seconds and writes how many frames were drawn while idle and what asked for them.

### New in 1.2.17
- **The old program is closed before an update.** *Install now* (red Update button) starts the installer and closes this window (if there is unsaved work you are asked first). The setup's *Update now* / *Install* first closes every open NinjaSight Pro window — the same as their close button, so a window with unsaved work comes to the front and asks — and waits until none is left before replacing the program. If a window stays open it says so, with *Ask again*, *Close them anyway* (unsaved work is lost; the automatic recovery copy is kept) or *Cancel*.
- **Replacing originals keeps everything about the file.** Batch resize › *Replace the original files* and Edit › *Overwrite the original* now swap the file in place (Windows ReplaceFile): it keeps its **creation, modification and access dates**, its **attributes** (read-only, hidden, archive…) and permissions, its **EXIF** (always, with the picture size tags updated to the new size), its colour profile, and its other metadata (XMP, IPTC, comments; PNG text). When the format changes, the new file gets the original's dates and attributes.
- **Edit › Crop / Perspective: "Zoom to pixel level".** While you drag a crop handle or corner, or a perspective corner, a square window over the right-hand panel shows that spot pixel by pixel (sharp, no smoothing), with a thin crosshair on the exact point, the frame lines and the pixel coordinates.

### New in 1.2.16
- **180° / 360° pictures are recognised** (panorama metadata written by 360° cameras, phones and VR180 cameras; otherwise a large picture exactly twice as wide as high counts as 360°, and a name with "vr180" or "180" as 180°). Their thumbnails in the viewer's strip carry a small **180°** or **360°** label, and only these pictures offer *Spherical view* in the thumbnail's right-click menu (the matching one).
- **Spherical view: a plain left drag looks around** (Ctrl is no longer needed).
- **Update windows no longer scroll:** the setup window takes exactly the height of its content (it scrolls only on a screen too small for it), and the update window shows the release notes shortened to what fits, with a link to read everything on the release page.

### New in 1.2.15
- **Fixed: the program kept asking to be updated although the newest version was installed.** Cause: two copies can be installed side by side — one *for you* (`%LOCALAPPDATA%\Programs\NinjaSight Pro`) and one *for all users* (`Program Files\NinjaSight Pro`). The update always replaced only the copy for you, so the copy for all users (started by its own shortcuts and by the screenshot key) stayed old and kept showing the red Update button. The setup's **Update now** now lists every installed copy and updates **all of them** (the copy for all users after one Windows administrator prompt); if that prompt is refused it says clearly that the copy for all users is still old. The *Change options…* form notes when another copy exists.

### New in 1.2.14
- **Spherical view for 180° and 360° pictures:** right-click a thumbnail in the viewer's strip › *Spherical view 360°* (panoramas that go all the way round, about twice as wide as high) or *Spherical view 180°* (VR180 half-sphere photos; a side-by-side stereo picture shows its left eye). The picture is wrapped around you: **Ctrl + left drag** looks in every direction (in fullscreen or maximized a plain drag works too), the wheel or + / − zoom (field of view 20°–120°), 0 resets, **Esc** goes back to the normal view. A note at the top shows the direction and the field of view; another picture ends the spherical view.
- **Setup and update windows are no longer cut at the bottom:** the setup window now takes the height of its content and never more than the screen above the taskbar (it moves up when needed, and scrolls on very small screens), so its buttons are always visible. The update window scrolls inside the program window when that is small.

### New in 1.2.13
- **Screenshot bar › Keep ratio:** a switch at the start of the bar. It is **on by default** when the area was drawn with the right button (ratios) or the middle button (paper sizes): the grab points then resize the area without changing its shape (a corner pivots on the opposite corner, an edge point grows the area around its centre), and the name (16:9, A4…) stays. After a left-button drag it starts **off** (free resizing), but you can click it on to keep the present shape.

### New in 1.2.12
- **Screenshot area stays adjustable:** once the area is drawn, drag inside it with the left button to **move** it, or drag one of its **8 grab points** (corners and edge middles) to **resize** it; the arrow keys nudge it (Shift = 10 px). Dragging outside it starts a new area.
- The choices (*Save in “folder”*, Save as, Copy, Edit, Quick Share, Select again, Cancel) are now a bar at the **bottom-right corner of the area** that follows it while you move or resize it (inside the area when there is no room below). Enter = save, Ctrl+C = copy, Esc = cancel.

### New in 1.2.11
- **Screenshot area, three mouse buttons:** left drag = free area; right drag = common ratios 1:1, 3:2, 4:3, 16:9, 16:10, 21:9 and now **32:9** (red frame); **middle (wheel) drag = paper sizes** A4 / A3 / A5, Letter, Legal and Tabloid, portrait or landscape (green frame). The note at the top of the capture screen explains all three.
- **Start screen:** the screenshot note is as wide as the row of four tiles and explains the left, right and middle drags; **Recent projects** are shown in two columns (up to 6) lined up with the tiles.
- **Esc on the start screen** always closes the program, also after coming back to it from a picture.

### New in 1.2.10
- **Screenshot:** the quick-save button is now called *Save in “folder”*, with the name of the folder chosen in Settings › Screenshot.
- **Screenshot area:** a normal (left-button) drag draws a free area, without snapping. Drag with the **right** button to snap to the common formats (1:1, 3:2, 4:3, 16:9…): the frame turns red while you do it. The note at the top of the screen explains this. A right-click without dragging still cancels.
- **Find duplicates:** the comparison grid in the middle shows one group at a time and never mixes pictures of different groups; the arrows move to the previous / next group (a group larger than the grid continues on its own next page).
- **Esc on the start screen at launch** closes the program. After you have opened a picture, Esc still brings you back to the start screen without closing.

### New in 1.2.9
- Thumbnail strip: the right-click menu only offers *Open as slide window* and stays open while the mouse moves onto it (it closes on a choice, a click elsewhere or Esc).
- Faster, smoother carousel: it reaches the new picture in about a tenth of a second, follows every wheel notch at once and the 5-second resting effect fades quicker.

### New in 1.2.8
- **Updates:** a red **Update** button appears at the top right (next to the window controls) only when a newer version is published on the project's GitHub page (https://github.com/Oneshotblu/NinjaSight-PRO, releases with a `NinjaSightPro-Setup-<version>.exe` installer; the version is read from that file name, so the release tag can be any name). Press it to see what is new, **Download update** (saved in the Downloads folder, checked complete) and **Install now** (starts the installer: choose *Update now*). The check runs a few seconds after start and every 12 hours; Settings › General › *Check for updates* switches it off, *Check now* checks at once. Only the public release list is read; nothing about you or your pictures is sent.
- **About** shows the update status (up to date / newer version available / not checked or offline) with a disclaimer on how updates work.
- To publish an update: make a release on GitHub and attach the new `NinjaSightPro-Setup-<version>.exe` from `dist`.

### New in 1.2.7
- **Print window with real previews:** the pages are drawn as the chosen printer will print them (its real paper size and printable area), with page thumbnails below. Choose the printer, copies, paper, portrait/landscape and the printer's own Properties right there; 1, 2, 4, 6, 9, 12 or 20 pictures per page, margins, spacing, file names. Drag a picture onto another frame to swap them (or onto a page thumbnail to move it there); click one to turn it, fit or fill its frame, move it earlier/later or remove it; click an empty frame to add pictures.
- **Carousel:** the picture in the centre frame is now 1.5× (+15 %); 5 seconds after the last change all thumbnails go back to the same height, and grow again at the next picture or when the mouse is over the strip. The strip background is more transparent.

### New in 1.2.6
- **Thumbnail carousel:** the blue frame of the thumbnail strip stays still in the middle of the monitor and the pictures slide through it; the picture in the frame is 30 % larger and its neighbours shrink back smoothly. The mouse wheel over the strip goes to the previous / next picture.
- **Steady top bar:** the View · Edit · Resize · Find switch always stays in the middle of the monitor, whatever side panel (Photo, Objects, Resize) is open; the bottom toolbar and the strip do too whenever there is room.
- **Compact file information** (top left): the same two short lines in View, Edit and Resize (name; size · format · file size · zoom · position).
- **Text notes:** alignment buttons drawn like in word processors; a **No background** button (crossed square, next to the background colour) removes the background in one click and gives it back; the number badge of a numbered note can sit in **8 places** (corners and middles of the sides).
- **Find duplicates** now uses the whole window like the Resize panel: folders and search options on the left, the list of duplicates on the right, and a **comparison grid** in the middle showing 2, 4, 6, 8, 10, 12, 14 or 16 pictures at once (up to 4 × 4). The mouse wheel zooms every picture in the grid together (drag to move), so details can be compared; the tick in each picture's caption selects it for removal; click a row on the right to show its group, double-click to open it in the viewer.
- **Print** (Ctrl+Shift+P, printer button on the toolbar, More menu): this picture or every picture in the folder, with or without notes, whole picture or page filled, turned to match the page, margins and file name; then the Windows print window to choose any installed printer, copies, paper and orientation.
- **Screenshot:** the pointer is a blue crosshair like the selection frame (with a thin dark edge, visible on any background); the start screen reminds the screenshot function and its current shortcut.
- **Fixed:** a crash when a new callout or note was still open and the mouse was dragged over the picture (very flat boxes). Unexpected errors are now written to `crash.log` in the settings folder.

### Monitors and small screens
Move the window to another monitor (monitor button, right-click menu, Ctrl+Shift+M): the monitors are drawn as Windows arranges them (Settings › Display), click one to move there; the last monitor is remembered. On low resolutions the interface shrinks automatically (Settings › General).

## Install

- **Installer:** run `NinjaSightPro-Setup-<version>.exe` (from `dist/`, e.g. `NinjaSightPro-Setup-1.2.2.exe`). Choose **Only me** (`%LOCALAPPDATA%\Programs\NinjaSight Pro`, no administrator rights) or **All users** (`Program Files\NinjaSight Pro`, Windows asks for administrator rights). It lets you choose the Explorer integrations and shortcuts, and registers an uninstaller in *Apps & features*. Settings are always stored per user; if that folder is not writable a fallback folder is used and shown in Settings › General.
- **Update:** run the new `NinjaSightPro-Setup-<version>.exe`. When NinjaSight Pro is already installed it offers a one-click **Update now** that keeps the same place (only you / all users), settings, Explorer integration, shortcuts and screenshot key; open NinjaSight windows reopen on the new version by themselves (windows with unsaved work keep running until you close them). The previous program file is removed at the next start.
- **Portable:** unzip `NinjaSightPro-<version>-Portable.zip` anywhere (the program inside is `NinjaSightPro-<version>.exe`). The installed copy is always called `NinjaSightPro.exe`, so file associations and right-click menus survive updates. The `portable.txt` file next to the program keeps settings in `NinjaSight-data\` beside it.
- Command line: `NinjaSightPro.exe --install` (silent per-user install), `--install-all-users` (asks for administrator rights), `--uninstall`, `--uninstall-all-users`, `--register`, `--unregister`.

## Command line

```
NinjaSightPro.exe [file or folder]        open a picture, project or folder
NinjaSightPro.exe --resize <file>         open in the Resize panel
NinjaSightPro.exe --batch <files/folders> open the batch processor with a queue
NinjaSightPro.exe --selftest <folder>     run the built-in end-to-end tests
NinjaSightPro.exe --screenshot <png> [file]  draw ~120 frames, save the window picture, exit
```

## Build

Requirements: Rust (stable, MSVC toolchain) and the Visual Studio C++ build tools (for libwebp).

```
cargo build            # debug build: target\debug\ninjasight-pro.exe
cargo build --release  # optimised build
.\build-dist.ps1       # release build + self-test + dist\NinjaSightPro-Setup-<version>.exe and NinjaSightPro-<version>-Portable.zip
.\target\debug\ninjasight-pro.exe --make-icon assets  # regenerate the application icon (icon.ico / icon.png)
.\target\debug\ninjasight-pro.exe --selftest .\shots\selftest   # end-to-end tests
```

### Architecture

| Module | Purpose |
|---|---|
| `imaging.rs` | decoding (incl. HEIC), EXIF orientation, encoding, metadata, resizing, sharpening, thumbnails |
| `annot.rs` | annotation data model, geometry, hit-testing, transforms |
| `render.rs`, `fonts.rs` | identical raster rendering for screen sprites and exports (tiny-skia + ab_glyph, Windows fonts) |
| `project.rs`, `doc.rs` | .pvp container, integrity, safe save, document + undo history |
| `batch.rs`, `pdf.rs` | batch engine, PDF writer |
| `services.rs` | background loader with prefetch, thumbnail workers + disk cache, folder listing |
| `explorer.rs` | registry integration, installer/uninstaller |
| `app*.rs`, `canvas.rs`, `chrome.rs`, `annot_ui.rs`, `dialogs.rs`, `batch_ui.rs`, `settings_ui.rs` | user interface (egui) |
| `i18n.rs` | localisation: English built in, Italian for the main strings, more languages via `lang/<code>.json` |

See `SHORTCUTS.md` for the keyboard reference.
