# macOS DMG installer background artwork

Original programmatic raster artwork generated exclusively for GitTurtle's Apple Silicon macOS `.dmg` drag-to-Applications installer. Contains no third-party icons, screenshots, SVG scripts, or third-party Git client branding.

## Provenance and determinism

- **File:** `assets/dmg/background.tiff` — combined multi-resolution sRGB LZW TIFF (`660 × 400` @ 72 DPI 1× + `1320 × 800` @ 144 DPI 2× Retina), `492,582` bytes, SHA-256 `1f725d0feab768fa14d22263235b102d73b2b763b283ea0eeae4aaf09276ee64`.
- **Generator:** [`scripts/release/render-dmg-background.py`](../../scripts/release/render-dmg-background.py) using macOS CoreGraphics + CoreText via Xcode's `swiftc` toolchain and `/usr/bin/tiffutil -cathidpicheck` (zero external Python/network dependencies, zero SVG). Font smoothing is disabled so 1× and 2× rasters reproduce deterministically, and TIFF IFD tag `270` (`ImageDescription`) replaces `@` with `-` in place (`background-2x.png`) after `tiffutil` stamps the `144` DPI HiDPI representation so tracked image-metadata scanners do not misclassify `@2x.png` as an email address.
- **Typography:** Renders static raster glyphs from [`assets/fonts/ibm-plex-sans/IBMPlexSans-Medium.ttf`](../fonts/ibm-plex-sans/IBMPlexSans-Medium.ttf) (IBM Plex Sans 3.005, SIL Open Font License 1.1; SHA-256 `331c8639d7598b2cde62a911a71db195e30cb655cd6bdf2e324a7e984955f907`, license preserved in [`docs/licenses/assets/ibm-plex-sans-LICENSE.txt`](../../docs/licenses/assets/ibm-plex-sans-LICENSE.txt)). The font file itself is not embedded in the TIFF or DMG.
- **Volume icon:** `.VolumeIcon.icns` inside the DMG is copied at build time directly from the bundle's `actool`-compiled `GitTurtle.app/Contents/Resources/AppIcon.icns` (derived from [`assets/AppIcon.icon`](../AppIcon.icon/icon.json)).

## Light and Dark Finder readability

macOS Finder draws icon-view item labels (`GitTurtle`, `Applications`) in black text in **both** Light and Dark system appearances whenever a custom background picture (`icvp.backgroundType = 2`) is configured. Empirical Retina inspection on macOS `27.2.1` confirmed dark background TIFFs render black labels unreadable in both appearances.

The artwork therefore pairs GitTurtle's **Braden** (`Daylight`) light surface tokens with a **Midnight** cue capsule (echoing the navy app icon tile):

| Element | Token / Hex | Contrast |
| --- | --- | --- |
| Canvas edges & `icvp` fill | Braden `canvas` `#F4F6FA` (soft radial `#FFFFFF` center highlight) | `> 18:1` vs Finder black icon labels |
| Left app well (`144 × 144`, `r = 30`) | `#FFFFFF` (88%) fill, `#CBD6E4` border | Subtle elevated card framing `GitTurtle.app` |
| Right drop well (`144 × 144`, `r = 30`) | Braden `added_background` `#E2F1E9` (56%), dashed `#08755D` border | Clear drop-target affordance framing `Applications` |
| Center transfer arrow (`r = 23` badge) | Braden `accent` `#08755D` on `#FFFFFF` | `5.6:1` (exceeds WCAG `3:1` graphic floor) |
| Bottom cue capsule (`"Drag GitTurtle to Applications"`) | Midnight `text` `#E8EEF7` on `panel` `#171E2B` (`border` `#2B3749`) | `14.2:1` (exceeds WCAG AAA `7:1` floor) |

## Geometry (`660 × 400` logical pt; `660 × 428` window rect incl. 28 pt titlebar)

- `GitTurtle.app` icon (`128 px`; no `com.apple.FinderInfo` xattr so `codesign --verify --deep --strict` passes): `(180, 166)`
- `Applications` symlink (`128 px`, target `/Applications`): `(480, 166)`
- Transfer arrow badge center: `(330, 166)`
- Bottom cue capsule center: `(330, 308)` (`30 pt` height, `12.5 pt` text)
- Finder text size: `13 pt`; toolbar, sidebar, statusbar, pathbar, and tab view hidden in `.DS_Store` `bwsp`.

## Regenerate and verify

```sh
python3 scripts/release/render-dmg-background.py --output assets/dmg/background.tiff
python3 scripts/release/render-dmg-background.py --check --output assets/dmg/background.tiff
```
