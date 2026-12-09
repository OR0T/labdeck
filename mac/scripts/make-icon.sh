#!/usr/bin/env bash
set -euo pipefail

# Builds the macOS app icon (.icns + PNGs) from web/public/icon-512.png (full bleed)
# masked onto the standard macOS 1024x1024 rounded-square icon grid.
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
MAC_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_DIR="$(cd "$MAC_DIR/.." && pwd)"
SRC_ICON="$REPO_DIR/web/public/icon-512.png"
OUT_DIR="$MAC_DIR/src-tauri/icons"
mkdir -p "$OUT_DIR"

if [ ! -f "$SRC_ICON" ]; then
    echo "missing source icon: $SRC_ICON" >&2
    exit 1
fi

TMP_DIR="$(mktemp -d /tmp/labdeck-icon.XXXXXX)"
trap 'rm -rf "$TMP_DIR"' EXIT

SWIFT_SRC="$TMP_DIR/render_icon.swift"
cat > "$SWIFT_SRC" << 'EOF'
import AppKit
import Foundation

guard CommandLine.arguments.count == 3 else {
    fputs("usage: render_icon.swift <input-png> <output-png>\n", stderr)
    exit(1)
}
let inPath = CommandLine.arguments[1]
let outPath = CommandLine.arguments[2]

guard let srcImage = NSImage(contentsOfFile: inPath) else {
    fputs("failed to load source image: \(inPath)\n", stderr)
    exit(1)
}

let size = 1024
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: size,
    pixelsHigh: size,
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!

NSGraphicsContext.saveGraphicsState()
let ctx = NSGraphicsContext(bitmapImageRep: rep)!
ctx.imageInterpolation = .high
NSGraphicsContext.current = ctx
let cg = ctx.cgContext

// macOS icon grid: 824x824 rounded square centered inside 1024x1024 with subtle drop shadow.
let inset: CGFloat = 100
let rect = CGRect(x: inset, y: inset, width: CGFloat(size) - inset * 2, height: CGFloat(size) - inset * 2)
let radius: CGFloat = 185
let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)

cg.saveGState()
cg.setShadow(offset: CGSize(width: 0, height: -14), blur: 28, color: NSColor(white: 0, alpha: 0.28).cgColor)
NSColor(red: 0x0f / 255.0, green: 0x6e / 255.0, blue: 0x64 / 255.0, alpha: 1.0).setFill()
path.fill()
cg.restoreGState()

cg.saveGState()
path.addClip()
srcImage.draw(
    in: rect,
    from: CGRect(origin: .zero, size: srcImage.size),
    operation: .sourceOver,
    fraction: 1.0
)

// Subtle rim highlight matching macOS glass icons
NSColor(white: 1.0, alpha: 0.16).setStroke()
let rim = NSBezierPath(roundedRect: rect.insetBy(dx: 2, dy: 2), xRadius: radius - 2, yRadius: radius - 2)
rim.lineWidth = 4
rim.stroke()
cg.restoreGState()

NSGraphicsContext.restoreGraphicsState()

guard let png = rep.representation(using: .png, properties: [:]) else {
    fputs("failed to encode PNG\n", stderr)
    exit(1)
}
try png.write(to: URL(fileURLWithPath: outPath))
EOF

PNG_1024="$TMP_DIR/icon_1024.png"
mkdir -p "$TMP_DIR/modcache"
swift -module-cache-path "$TMP_DIR/modcache" "$SWIFT_SRC" "$SRC_ICON" "$PNG_1024"

cp "$PNG_1024" "$OUT_DIR/icon.png"
sips -z 128 128 "$PNG_1024" --out "$MAC_DIR/ui/icon.png" >/dev/null

if [ -x "$MAC_DIR/node_modules/.bin/tauri" ]; then
    (cd "$MAC_DIR" && ./node_modules/.bin/tauri icon "$OUT_DIR/icon.png")
    rm -rf "$OUT_DIR/android" "$OUT_DIR/ios" "$OUT_DIR"/Square*.png "$OUT_DIR/StoreLogo.png" "$OUT_DIR/icon.ico" "$OUT_DIR/64x64.png"
else
    echo "tauri CLI not installed; run npm install in mac/ and re-run to build icon.icns" >&2
    exit 1
fi

echo "Generated macOS icons in $OUT_DIR from $SRC_ICON"
