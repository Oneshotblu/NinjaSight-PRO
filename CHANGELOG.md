# Changelog

Version history of NinjaSight Pro, newest first; the setup and the update window read the "### New in X.Y.Z" sections below.

### New in 1.3.11
- **Fixed:** Canon CR2 (camera RAW) pictures looked green and dark in the viewer.
- **Fixed:** some Canon CR2 files could not be opened ("caught a panic"); they now open using the picture stored inside the file.

### New in 1.3.10
- **Burst mode, fixed:** when the area covers (almost) the whole screen, the bar with the counter, *Change area* and *Stop* used to end up inside the area, and clicking its buttons took a shot. The bar now goes next to the area when there is room (below, above, right, left); if there is none it sits in a corner of the area and stays clickable: a click on the bar never takes a picture.
- **Burst mode remembers the area:** the last area is saved, and the next time burst mode starts it begins on it at once, with no selection step (if that monitor and area are still there). *Change area* still lets you choose a new one.
- **Move or resize the area after you chose it:** drag any edge or corner of the frame to resize it (Shift keeps the proportions), drag the frame elsewhere, or the small grip on the bar, to move it. The area stays on its monitor and at least 40 pixels wide and high; the next shots use the new area. When a side touches the screen edge its handle sits just inside the area.

### New in 1.3.9
- **Edit buttons renamed:** "Save a copy" and "Overwrite original" (now with a red border); new "Save to clipboard" copies the edited picture without creating a file.

### New in 1.3.8
- **Collage, Row and Column:** zoom and move each picture inside its cell here too (wheel to zoom, drag to move, double-click to reset, Ctrl+drag to swap).
- **Faster browsing:** the next picture is prepared at once, and when you stop for 2 seconds the 3 pictures before and after are prepared too, within a memory limit.
- **Quick browsing keeps up:** the picture you just left stays ready (going back is instant), the next two pictures are prepared side by side, and a picture you reach while it is still being prepared is no longer decoded twice.

### New in 1.3.7
- Pictures sent to Batch resize (from Explorer or from the viewer's selection) are already selected in the list.
- **Two watermarks at the same time:** Batch resize and the single Resize panel now have *Watermark 1* and *Watermark 2*, each with its own *Enabled* box and its own settings (text or picture, font, colour, size, position, opacity, rotation, shadow); the preview shows both and they are stamped one after the other. Saved settings and batch profiles keep working: the old watermark becomes Watermark 1, Watermark 2 starts off.
- **Fixed:** the text watermark shadow now follows the letters (a soft drop shadow) instead of drawing a box behind the text.

### New in 1.3.6
- **Burst screenshot mode:** switch it on in Settings › Screenshot › Burst mode (Ctrl+Shift+B, or *Burst screenshot* in the camera menu). Choose an area as for a normal screenshot, but on the live screen, so a video keeps playing; then every click inside the area saves a picture of it in the burst folder (the screenshot folder unless you pick another), numbered in click order. A thin frame outside the area and a small bar with the shot counter, *Change area* and *Stop* stay on screen; Esc, Stop or the shortcut again ends it.
- **Fixed:** a video behind NinjaSight Pro without background froze — the transparent window no longer counts as covering for the browser (also while panning the picture), and the start-up flicker is gone.

### New in 1.3.5
- **Version shown, check on demand:** the start screen shows the version in use, and Settings › Updates shows the installed version and the last check result, with a “Check for updates now” button that looks for a newer version at once (the installer is only downloaded and run if you ask).

### New in 1.3.4
- **Fixed: a video behind the program froze** when NinjaSight Pro was open without background (transparent or Floating picture): the window now leaves the browser one pixel visible, so the browser keeps playing.
- **Faster screenshots:** the shortcut starts the capture at once even when NinjaSight Pro is minimised or not in focus, and a second screenshot can be taken as soon as the first capture screen closes.
- **Instance number:** every open NinjaSight Pro window shows its number (1, 2, 3…) at the top right, next to the window buttons.

### New in 1.3.3
- **Crop rotates up to 90°:** the straighten angle in Crop now goes from -90° to +90° (slider, number field or dragging; Shift = whole degrees); at ±90° the picture turns exactly, with no black edges.
- **Fixed: Batch resize took the whole folder.** Starting it from the viewer's menu or the Resize panel now queues only the pictures selected in the image browser; the whole folder is added only when nothing is selected or a folder is chosen.
- **Several pictures from Explorer:** selecting several pictures and choosing *Resize with NinjaSight Pro* opens one Batch resize window with only those pictures.

### New in 1.3.2
- **Folders open sorted by name (A to Z)** in the viewer by default; you can still change the order and it is kept.
- **Notices on the left:** messages about finished actions appear at the bottom-left, level with the bottom toolbar, stacking upward.
- **"Include annotations in the picture" is on by default** in Edit (Overwrite the original / Save a copy).

### New in 1.3.1
- **Thumbnails for projects in Explorer:** .pvp projects show their picture with a small PVP patch in Windows Explorer.
- **Install for all users or only for you:** the setup asks "Install for": *All users* puts the program in Program Files (Windows asks for administrator permission, and if you refuse you can install only for you instead), *Only me* needs no permission. Moving to all users removes the copy that was installed only for you (settings are kept), and uninstalling a copy for all users asks for permission by itself.
- **Edit selection and angles:** hold Ctrl to select several objects (Ctrl+click or Ctrl+rubber band, also in the Objects list) and Shift for 15° steps (rotation handle, end of a line or arrow, Angle field); square / circle, axis lock and keep proportions stay on Shift.
- **Exports and saves go to the configured screenshot folder:** a capture edited from the screenshot overlay no longer proposes the program's data folder for Export, Save a copy, Save as or Overwrite the original.
- **Collages follow the screenshot folder:** unless another folder is chosen in Settings › Collage, new collages are saved where screenshots go (the old default folder is migrated).
- **Thumbnail cache limit:** Settings › General sets the maximum size of the thumbnail cache (default 500 MB, 50–20000 MB); the oldest cached thumbnails are deleted first when it is exceeded.
### New in 1.3.0
- **Collage, Fill (crop): place each picture inside its cell.** Drag a picture to recenter it, turn the mouse wheel to zoom in or out around the pointer, double-click to reset it; Ctrl+drag swaps two cells. The saved collage uses exactly the crop shown in the preview.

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

