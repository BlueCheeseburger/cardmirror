// Draws a file's icon the way macOS shows it (Finder / Dock, tile included)
// into a PNG. Used by make_icons.py: render_icon <app-or-file> <out.png> <size> <light|dark>
import AppKit
// usage: render <app-or-file> <out.png> <size> <light|dark>
let a = CommandLine.arguments
let path = a[1], out = a[2], size = CGFloat(Double(a[3]) ?? 512)
let dark = a.count > 4 && a[4] == "dark"
let app = NSApplication.shared
app.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
NSAppearance.current = app.appearance
let icon = NSWorkspace.shared.icon(forFile: path)
icon.size = NSSize(width: size, height: size)
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
(app.appearance ?? NSAppearance(named: .aqua)!).performAsCurrentDrawingAppearance {
    icon.draw(in: NSRect(x: 0, y: 0, width: size, height: size), from: .zero, operation: .sourceOver, fraction: 1.0)
}
NSGraphicsContext.restoreGraphicsState()
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
print("ok", out)
