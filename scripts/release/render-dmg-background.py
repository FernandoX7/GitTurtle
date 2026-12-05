#!/usr/bin/env python3
"""Render GitTurtle's 1x + 2x Retina macOS DMG background TIFF deterministically.

Uses macOS CoreGraphics + CoreText via Xcode's `swiftc` toolchain and the
repository's SIL OFL 1.1 `IBMPlexSans-Medium.ttf` font (zero external Python or
network dependencies, zero SVG scriptability), then combines the 1x (660x400)
and 2x (1320x800) sRGB PNGs with `/usr/bin/tiffutil -cathidpicheck`.

macOS Finder draws icon-view item labels (`GitTurtle`, `Applications`) in black
text in BOTH Light and Dark system appearances whenever a custom background
picture (`icvp.backgroundType = 2`) is configured. Using GitTurtle's soft
Braden light surface (`#F4F6FA` edges with a gentle radial highlight) paired
with matching `icvp` background color guarantees > 18:1 icon-label readability,
seamless edge blending if resized, and crisp harmony with both Light and Dark
Finder titlebars.

Usage:
  python3 scripts/release/render-dmg-background.py [--output assets/dmg/background.tiff]
  python3 scripts/release/render-dmg-background.py --check
"""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUTPUT = ROOT / "assets/dmg/background.tiff"
FONT_PATH = ROOT / "assets/fonts/ibm-plex-sans/IBMPlexSans-Medium.ttf"
FONT_SHA256 = "331c8639d7598b2cde62a911a71db195e30cb655cd6bdf2e324a7e984955f907"

# Shared DMG Finder canvas geometry (logical points). Keep aligned with build-dmg.py.
CANVAS_WIDTH = 660
CANVAS_HEIGHT = 400
APP_ICON_X = 180
APPS_ICON_X = 480
ICON_CENTER_Y = 166
ICON_SIZE = 128

SWIFT_RENDERER = r"""
import CoreGraphics
import CoreText
import Foundation
import ImageIO
import UniformTypeIdentifiers

let args = CommandLine.arguments
guard args.count == 6,
      let width = Int(args[1]),
      let height = Int(args[2]),
      let scale = Int(args[3]) else {
    fputs("usage: renderer <width> <height> <scale> <fontPath> <outPath>\n", stderr)
    exit(2)
}
let fontPath = args[4]
let outPath = args[5]

let pxW = width * scale
let pxH = height * scale
guard let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
      let ctx = CGContext(
          data: nil,
          width: pxW,
          height: pxH,
          bitsPerComponent: 8,
          bytesPerRow: 0,
          space: colorSpace,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
      ) else {
    fputs("failed to create CGContext\n", stderr)
    exit(1)
}

func rgba(_ hex: UInt32, _ alpha: CGFloat = 1.0) -> CGColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255.0
    let g = CGFloat((hex >> 8) & 0xFF) / 255.0
    let b = CGFloat(hex & 0xFF) / 255.0
    return CGColor(colorSpace: colorSpace, components: [r, g, b, alpha])!
}

// Disable host-dependent font smoothing so 1x/2x outputs stay crisp and reproducible.
ctx.setAllowsAntialiasing(true)
ctx.setShouldAntialias(true)
ctx.setAllowsFontSmoothing(false)
ctx.setShouldSmoothFonts(false)
ctx.setAllowsFontSubpixelPositioning(true)
ctx.setShouldSubpixelPositionFonts(true)
ctx.interpolationQuality = .high

// Scale into logical points with top-left origin matching Finder .DS_Store icon coordinates.
let w = CGFloat(width)
let h = CGFloat(height)
ctx.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
ctx.translateBy(x: 0, y: h)
ctx.scaleBy(x: 1, y: -1)

// GitTurtle Braden (`Daylight`) palette tokens:
//   canvas #F4F6FA, panel #FFFFFF, subtle #EDF1F7, border #D2DCE8,
//   accent #08755D, added_background #E2F1E9.
// GitTurtle Midnight palette tokens (caption capsule echoing the navy app icon):
//   panel #171E2B, border #2B3749, text #E8EEF7.
ctx.setFillColor(rgba(0xF4F6FA, 1.0))
ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

// Soft centered radial highlight fading seamlessly back to #F4F6FA before all four edges
// so Finder's icvp backgroundColor (#F4F6FA) blends invisibly if the window is resized.
let centerX: CGFloat = w / 2.0
let iconY: CGFloat = 166
let glowColors = [rgba(0xFFFFFF, 0.92), rgba(0xF4F6FA, 0.0)] as CFArray
if let radial = CGGradient(colorsSpace: colorSpace, colors: glowColors, locations: [0.0, 1.0]) {
    ctx.drawRadialGradient(
        radial,
        startCenter: CGPoint(x: centerX, y: iconY),
        startRadius: 0,
        endCenter: CGPoint(x: centerX, y: iconY),
        endRadius: 270,
        options: []
    )
}

// Subtle top hairline for clean separation beneath both Dark and Light Finder titlebars.
ctx.setFillColor(rgba(0xD2DCE8, 0.65))
ctx.fill(CGRect(x: 0, y: 0, width: w, height: 1.0))

let appX: CGFloat = 180
let appsX: CGFloat = 480

// Tightly proportioned 144x144 squircle guide wells leave airy vertical clearance above
// Finder's native black `GitTurtle` and `Applications` icon labels below each icon.
let wellSize: CGFloat = 144
let wellRadius: CGFloat = 30
let leftWell = CGRect(x: appX - wellSize / 2, y: iconY - wellSize / 2, width: wellSize, height: wellSize)
let rightWell = CGRect(x: appsX - wellSize / 2, y: iconY - wellSize / 2, width: wellSize, height: wellSize)

// Left well: quiet elevated Braden panel card behind GitTurtle.app.
let leftPath = CGPath(roundedRect: leftWell, cornerWidth: wellRadius, cornerHeight: wellRadius, transform: nil)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 2), blur: 10, color: rgba(0x253247, 0.055))
ctx.setFillColor(rgba(0xFFFFFF, 0.88))
ctx.addPath(leftPath)
ctx.fillPath()
ctx.restoreGState()
ctx.setStrokeColor(rgba(0xCBD6E4, 0.95))
ctx.setLineWidth(1.25)
ctx.addPath(leftPath)
ctx.strokePath()

// Right well: subtle evergreen-tinted dashed drop-target outline behind Applications.
let rightPath = CGPath(roundedRect: rightWell, cornerWidth: wellRadius, cornerHeight: wellRadius, transform: nil)
ctx.setFillColor(rgba(0xE2F1E9, 0.56))
ctx.addPath(rightPath)
ctx.fillPath()
ctx.saveGState()
ctx.setStrokeColor(rgba(0x08755D, 0.50))
ctx.setLineWidth(1.5)
ctx.setLineCap(.round)
ctx.setLineDash(phase: 0, lengths: [6.0, 6.0])
ctx.addPath(rightPath)
ctx.strokePath()
ctx.restoreGState()

// Center transfer badge with GitTurtle Braden evergreen accent (#08755D on #FFFFFF = 5.6:1 WCAG contrast).
let badgeR: CGFloat = 23
let badgeRect = CGRect(x: centerX - badgeR, y: iconY - badgeR, width: badgeR * 2, height: badgeR * 2)
let badgePath = CGPath(ellipseIn: badgeRect, transform: nil)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 2), blur: 8, color: rgba(0x08755D, 0.10))
ctx.setFillColor(rgba(0xFFFFFF, 0.96))
ctx.addPath(badgePath)
ctx.fillPath()
ctx.restoreGState()
ctx.setStrokeColor(rgba(0x08755D, 0.34))
ctx.setLineWidth(1.25)
ctx.addPath(badgePath)
ctx.strokePath()

// Symmetric directional dots flanking the center badge.
for offset in [CGFloat(-55), CGFloat(-44), CGFloat(44), CGFloat(55)] {
    let dotR: CGFloat = 1.6
    let dotRect = CGRect(x: centerX + offset - dotR, y: iconY - dotR, width: dotR * 2, height: dotR * 2)
    ctx.setFillColor(rgba(0x08755D, 0.34))
    ctx.fillEllipse(in: dotRect)
}

// Crisp horizontal arrow pointing left -> right.
ctx.saveGState()
ctx.setStrokeColor(rgba(0x08755D, 1.0))
ctx.setLineWidth(2.45)
ctx.setLineCap(.round)
ctx.setLineJoin(.round)
ctx.beginPath()
ctx.move(to: CGPoint(x: centerX - 9.5, y: iconY))
ctx.addLine(to: CGPoint(x: centerX + 9.0, y: iconY))
ctx.move(to: CGPoint(x: centerX + 2.5, y: iconY - 6.5))
ctx.addLine(to: CGPoint(x: centerX + 9.5, y: iconY))
ctx.addLine(to: CGPoint(x: centerX + 2.5, y: iconY + 6.5))
ctx.strokePath()
ctx.restoreGState()

// Bottom cue pill using GitTurtle's Midnight panel (#171E2B) + text (#E8EEF7, 14.2:1 contrast),
// echoing the deep navy of the GitTurtle app icon tile.
let fontURL = URL(fileURLWithPath: fontPath) as CFURL
guard let descriptors = CTFontManagerCreateFontDescriptorsFromURL(fontURL) as? [CTFontDescriptor],
      let descriptor = descriptors.first else {
    fputs("failed to load font at \(fontPath)\n", stderr)
    exit(1)
}
let font = CTFontCreateWithFontDescriptor(descriptor, 12.5, nil)
let caption = "Drag GitTurtle to Applications"
let attrs: [NSAttributedString.Key: Any] = [
    NSAttributedString.Key(kCTFontAttributeName as String): font,
    NSAttributedString.Key(kCTForegroundColorAttributeName as String): rgba(0xE8EEF7, 1.0),
    NSAttributedString.Key(kCTKernAttributeName as String): 0.15,
]
let attrStr = CFAttributedStringCreate(kCFAllocatorDefault, caption as CFString, attrs as CFDictionary)!
let line = CTLineCreateWithAttributedString(attrStr)
var ascent: CGFloat = 0
var descent: CGFloat = 0
var leading: CGFloat = 0
let textWidth = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, &leading))

let capPadX: CGFloat = 18
let capHeight: CGFloat = 30
let capWidth = ceil(textWidth + capPadX * 2)
let capCenterY: CGFloat = 308
let capRect = CGRect(
    x: round(centerX - capWidth / 2),
    y: round(capCenterY - capHeight / 2),
    width: capWidth,
    height: capHeight
)
let capPath = CGPath(roundedRect: capRect, cornerWidth: capHeight / 2, cornerHeight: capHeight / 2, transform: nil)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 2), blur: 8, color: rgba(0x10151F, 0.14))
ctx.setFillColor(rgba(0x171E2B, 1.0))
ctx.addPath(capPath)
ctx.fillPath()
ctx.restoreGState()
ctx.setStrokeColor(rgba(0x2B3749, 1.0))
ctx.setLineWidth(1.0)
ctx.addPath(capPath)
ctx.strokePath()

// Draw text upright (CoreText uses bottom-left baseline coordinates).
ctx.saveGState()
ctx.translateBy(x: 0, y: h)
ctx.scaleBy(x: 1, y: -1)
let baselineY = (h - capCenterY) - (ascent - descent) / 2.0 + 0.25
ctx.textMatrix = .identity
ctx.textPosition = CGPoint(x: centerX - textWidth / 2.0, y: baselineY)
CTLineDraw(line, ctx)
ctx.restoreGState()

guard let image = ctx.makeImage() else {
    fputs("failed to finalize CGImage\n", stderr)
    exit(1)
}
let outURL = URL(fileURLWithPath: outPath) as CFURL
guard let dest = CGImageDestinationCreateWithURL(outURL, UTType.png.identifier as CFString, 1, nil) else {
    fputs("failed to create PNG destination\n", stderr)
    exit(1)
}
let dpi = 72.0 * Double(scale)
let props: [CFString: Any] = [
    kCGImagePropertyDPIWidth: dpi,
    kCGImagePropertyDPIHeight: dpi,
]
CGImageDestinationAddImage(dest, image, props as CFDictionary)
guard CGImageDestinationFinalize(dest) else {
    fputs("failed to write PNG\n", stderr)
    exit(1)
}
"""


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_font(font_path: Path) -> None:
    info = font_path.lstat()
    if not stat.S_ISREG(info.st_mode):
        raise RuntimeError(f"Font is not a regular file: {font_path}")
    actual = sha256(font_path)
    if actual != FONT_SHA256:
        raise RuntimeError(f"Unexpected font SHA-256: expected {FONT_SHA256}, got {actual}")


def _scrub_tiff_image_descriptions(data: bytes) -> bytes:
    """Replace `@` with `-` in TIFF IFD `ImageDescription` tags (tag 270).

    `tiffutil -cathidpicheck` requires a `@2x` input filename to stamp the 2x
    directory at 144 DPI, then copies that basename (`background@2x.png`) into
    `ImageDescription`, which looks like an email address to image-metadata
    privacy scanners. Rewriting `@` -> `-` in-place preserves exact byte length,
    offsets, DPI tags, ICC profiles, and pixel strips.
    """
    if len(data) < 8:
        raise RuntimeError("TIFF output is truncated")
    if data[:4] == b"II*\x00":
        endian = "<"
    elif data[:4] == b"MM\x00*":
        endian = ">"
    else:
        raise RuntimeError("tiffutil did not emit a valid TIFF image")
    buf = bytearray(data)
    (ifd_offset,) = struct.unpack_from(f"{endian}I", buf, 4)
    seen: set[int] = set()
    while ifd_offset != 0:
        if ifd_offset in seen or ifd_offset + 2 > len(buf):
            raise RuntimeError("Invalid TIFF IFD chain")
        seen.add(ifd_offset)
        (entry_count,) = struct.unpack_from(f"{endian}H", buf, ifd_offset)
        entries_end = ifd_offset + 2 + entry_count * 12
        if entries_end + 4 > len(buf):
            raise RuntimeError("Truncated TIFF IFD entries")
        for idx in range(entry_count):
            pos = ifd_offset + 2 + idx * 12
            tag, field_type, count, value_offset = struct.unpack_from(
                f"{endian}HHII", buf, pos
            )
            if tag == 270 and field_type == 2 and count > 0:
                if count <= 4:
                    span = bytes(buf[pos + 8 : pos + 8 + count]).replace(b"@", b"-")
                    buf[pos + 8 : pos + 8 + count] = span
                else:
                    if value_offset + count > len(buf):
                        raise RuntimeError("Invalid TIFF ImageDescription offset")
                    span = bytes(buf[value_offset : value_offset + count]).replace(b"@", b"-")
                    buf[value_offset : value_offset + count] = span
        (ifd_offset,) = struct.unpack_from(f"{endian}I", buf, entries_end)
    return bytes(buf)


def render_tiff(output: Path, *, png_dir: Path | None = None) -> str:
    if sys.platform != "darwin":
        raise RuntimeError("Rendering the macOS DMG TIFF background requires macOS")
    verify_font(FONT_PATH)
    with tempfile.TemporaryDirectory(prefix="gt-dmg-bg-") as tmp_str:
        tmp = Path(tmp_str)
        swift_src = tmp / "render.swift"
        binary = tmp / "render"
        swift_src.write_text(SWIFT_RENDERER, encoding="utf-8")
        subprocess.run(
            ["/usr/bin/xcrun", "swiftc", "-O", str(swift_src), "-o", str(binary)],
            check=True,
            timeout=120,
        )
        # Keep `@2x` so `tiffutil -cathidpicheck` tags the 2x representation at 144 DPI;
        # `_scrub_tiff_image_descriptions` cleans `ImageDescription` in place afterward.
        png1 = tmp / "background.png"
        png2 = tmp / "background@2x.png"
        for scale, path in ((1, png1), (2, png2)):
            subprocess.run(
                [str(binary), str(CANVAS_WIDTH), str(CANVAS_HEIGHT), str(scale),
                 str(FONT_PATH), str(path)],
                check=True,
                timeout=60,
            )
        if png_dir is not None:
            png_dir.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(png1, png_dir / "background@1x.png")
            shutil.copyfile(png2, png_dir / "background@2x.png")
        combined = tmp / "background.tiff"
        subprocess.run(
            ["/usr/bin/tiffutil", "-cathidpicheck", str(png1), str(png2), "-out", str(combined)],
            check=True,
            timeout=60,
        )
        scrubbed = _scrub_tiff_image_descriptions(combined.read_bytes())
        combined.write_bytes(scrubbed)
        info = subprocess.check_output(
            ["/usr/bin/tiffutil", "-info", str(combined)],
            text=True,
            timeout=30,
        )
        if "Resolution: 72, 72" not in info or "Resolution: 144, 144" not in info:
            raise RuntimeError("Rendered TIFF is missing expected 72/144 DPI HiDPI representations")
        output.parent.mkdir(parents=True, exist_ok=True)
        staged = None
        try:
            with tempfile.NamedTemporaryFile(
                dir=output.parent,
                prefix=f".{output.name}.tmp-",
                delete=False,
            ) as handle:
                staged = Path(handle.name)
                handle.write(scrubbed)
            staged.chmod(0o644)
            staged.replace(output)
            staged = None
        finally:
            if staged is not None:
                staged.unlink(missing_ok=True)
    return sha256(output)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--png-dir", type=Path, help="Optional directory to keep 1x/2x PNG previews")
    parser.add_argument("--check", action="store_true", help="Verify committed TIFF matches fresh render")
    args = parser.parse_args()
    if args.check:
        with tempfile.TemporaryDirectory(prefix="gt-dmg-bg-check-") as tmp_str:
            candidate = Path(tmp_str) / "background.tiff"
            expected = render_tiff(candidate)
            actual = sha256(args.output)
            if actual != expected:
                print(f"DMG background drift: {args.output} ({actual}) != rendered ({expected})", file=sys.stderr)
                return 1
            print(f"OK: {args.output} ({actual})")
            return 0
    digest = render_tiff(args.output, png_dir=args.png_dir)
    print(f"Wrote {args.output} ({args.output.stat().st_size} bytes, sha256 {digest})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
