// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation
import CoreGraphics
import CoreText
import ImageIO
import UniformTypeIdentifiers

let width = 1264
let height = 1680
let sx: CGFloat = CGFloat(width) / 1200.0
let sy: CGFloat = CGFloat(height) / 1600.0
let s: CGFloat = min(sx, sy)
let outPath = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "cover.png"
let author = CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : ""

let colorSpace = CGColorSpaceCreateDeviceRGB()
guard let ctx = CGContext(
    data: nil,
    width: width,
    height: height,
    bitsPerComponent: 8,
    bytesPerRow: width * 4,
    space: colorSpace,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else {
    fatalError("Failed to create CGContext")
}

// Flip context so y=0 is at top-left (matching SVG coordinates)
ctx.translateBy(x: 0, y: CGFloat(height))
ctx.scaleBy(x: 1, y: -1)

func rgba(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1.0) -> CGColor {
    CGColor(colorSpace: colorSpace, components: [r / 255.0, g / 255.0, b / 255.0, a])!
}

func fillRect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ color: CGColor, radius: CGFloat = 0) {
    let rect = CGRect(x: x * sx, y: y * sy, width: w * sx, height: h * sy)
    let rad = radius * s
    ctx.setFillColor(color)
    if rad > 0 {
        let path = CGPath(roundedRect: rect, cornerWidth: rad, cornerHeight: rad, transform: nil)
        ctx.addPath(path)
        ctx.fillPath()
    } else {
        ctx.fill(rect)
    }
}

func strokeRect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ lineWidth: CGFloat, _ color: CGColor, radius: CGFloat = 0, dash: [CGFloat]? = nil) {
    let rect = CGRect(x: x * sx, y: y * sy, width: w * sx, height: h * sy)
    let rad = radius * s
    ctx.setStrokeColor(color)
    ctx.setLineWidth(lineWidth * s)
    if let d = dash {
        ctx.setLineDash(phase: 0, lengths: d.map { $0 * s })
    } else {
        ctx.setLineDash(phase: 0, lengths: [])
    }
    if rad > 0 {
        let path = CGPath(roundedRect: rect, cornerWidth: rad, cornerHeight: rad, transform: nil)
        ctx.addPath(path)
        ctx.strokePath()
    } else {
        ctx.stroke(rect)
    }
    ctx.setLineDash(phase: 0, lengths: [])
}

func drawLine(_ x1: CGFloat, _ y1: CGFloat, _ x2: CGFloat, _ y2: CGFloat, _ w: CGFloat, _ color: CGColor, dash: [CGFloat]? = nil) {
    ctx.setStrokeColor(color)
    ctx.setLineWidth(w * s)
    ctx.setLineCap(.round)
    if let d = dash {
        ctx.setLineDash(phase: 0, lengths: d.map { $0 * s })
    } else {
        ctx.setLineDash(phase: 0, lengths: [])
    }
    ctx.move(to: CGPoint(x: x1 * sx, y: y1 * sy))
    ctx.addLine(to: CGPoint(x: x2 * sx, y: y2 * sy))
    ctx.strokePath()
    ctx.setLineDash(phase: 0, lengths: [])
}

func drawCircle(_ cx: CGFloat, _ cy: CGFloat, _ r: CGFloat, fill: CGColor? = nil, stroke: CGColor? = nil, lineWidth: CGFloat = 2) {
    let rr = r * s
    let rect = CGRect(x: cx * sx - rr, y: cy * sy - rr, width: rr * 2, height: rr * 2)
    if let f = fill {
        ctx.setFillColor(f)
        ctx.fillEllipse(in: rect)
    }
    if let st = stroke {
        ctx.setStrokeColor(st)
        ctx.setLineWidth(lineWidth * s)
        ctx.strokeEllipse(in: rect)
    }
}

enum TextAlign { case left, center, right }

func drawText(_ text: String, x: CGFloat, y: CGFloat, size: CGFloat, fontName: String, color: CGColor, align: TextAlign = .left) {
    let font = CTFontCreateWithName(fontName as CFString, size * s, nil)
    let attrs: [NSAttributedString.Key: Any] = [
        NSAttributedString.Key(rawValue: kCTFontAttributeName as String): font,
        NSAttributedString.Key(rawValue: kCTForegroundColorAttributeName as String): color
    ]
    let attrStr = NSAttributedString(string: text, attributes: attrs)
    let line = CTLineCreateWithAttributedString(attrStr)
    let bounds = CTLineGetBoundsWithOptions(line, .useOpticalBounds)

    var drawX = x * sx
    if align == .center {
        drawX = x * sx - bounds.width / 2.0
    } else if align == .right {
        drawX = x * sx - bounds.width
    }

    ctx.saveGState()
    // Reset flip locally because CTLineDraw expects +y up text matrix
    ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
    ctx.textPosition = CGPoint(x: drawX, y: y * sy)
    CTLineDraw(line, ctx)
    ctx.restoreGState()
}

// The colours are warm: charcoal, cream and rust orange, after Gruvbox (MIT).

// 1. Background + CAD Grid
fillRect(0, 0, 1200, 1600, rgba(29, 32, 33))
for gx in stride(from: 0, through: 1200, by: 40) {
    let isMajor = gx % 200 == 0
    drawLine(CGFloat(gx), 0, CGFloat(gx), 1600, isMajor ? 1.8 : 1.0,
             isMajor ? rgba(80, 73, 69, 0.7) : rgba(50, 48, 47, 0.6))
}
for gy in stride(from: 0, through: 1600, by: 40) {
    let isMajor = gy % 200 == 0
    drawLine(0, CGFloat(gy), 1200, CGFloat(gy), isMajor ? 1.8 : 1.0,
             isMajor ? rgba(80, 73, 69, 0.7) : rgba(50, 48, 47, 0.6))
}

// 2. Top Accent Bar + Badge
fillRect(80, 88, 1040, 8, rgba(254, 128, 25), radius: 4)

// 3. Main Title & Subtitle
drawText("Foundations of", x: 80, y: 278, size: 78, fontName: "HelveticaNeue-Bold", color: rgba(251, 241, 199))
drawText("2D CAD, Schematic", x: 80, y: 368, size: 78, fontName: "HelveticaNeue-Bold", color: rgba(254, 128, 25))
drawText("Graphics & Rust UI", x: 80, y: 458, size: 78, fontName: "HelveticaNeue-Bold", color: rgba(251, 241, 199))

drawText("The geometry, the drawing and the Rust code", x: 80, y: 526, size: 30, fontName: "HelveticaNeue", color: rgba(213, 196, 161))
drawText("behind a schematic editor", x: 80, y: 568, size: 30, fontName: "HelveticaNeue", color: rgba(213, 196, 161))

// 4. Center Illustration Card
fillRect(80, 634, 1040, 626, rgba(23, 25, 26), radius: 22)
strokeRect(80, 634, 1040, 626, 3, rgba(102, 92, 84), radius: 22)

// Floating Browser Card
fillRect(110, 674, 190, 392, rgba(50, 48, 47), radius: 12)
strokeRect(110, 674, 190, 392, 2, rgba(124, 111, 100), radius: 12)
drawText("PARTS", x: 130, y: 710, size: 18, fontName: "HelveticaNeue-Bold", color: rgba(168, 153, 132))
fillRect(128, 732, 154, 14, rgba(80, 73, 69), radius: 4)
fillRect(128, 762, 120, 14, rgba(254, 128, 25, 0.75), radius: 4)
fillRect(128, 792, 140, 14, rgba(80, 73, 69), radius: 4)
fillRect(128, 822, 110, 14, rgba(80, 73, 69), radius: 4)
fillRect(128, 866, 154, 14, rgba(184, 187, 38, 0.75), radius: 4)
fillRect(128, 896, 130, 14, rgba(80, 73, 69), radius: 4)

// Floating Inspector Card
fillRect(900, 674, 190, 336, rgba(50, 48, 47), radius: 12)
strokeRect(900, 674, 190, 336, 2, rgba(124, 111, 100), radius: 12)
drawText("PROPERTIES", x: 920, y: 710, size: 18, fontName: "HelveticaNeue-Bold", color: rgba(168, 153, 132))
fillRect(918, 732, 154, 24, rgba(29, 32, 33), radius: 6)
strokeRect(918, 732, 154, 24, 1.5, rgba(102, 92, 84), radius: 6)
fillRect(918, 772, 154, 24, rgba(29, 32, 33), radius: 6)
strokeRect(918, 772, 154, 24, 1.5, rgba(102, 92, 84), radius: 6)
fillRect(918, 812, 154, 24, rgba(29, 32, 33), radius: 6)
strokeRect(918, 812, 154, 24, 1.5, rgba(102, 92, 84), radius: 6)

// Unoccluded ViewportRect
strokeRect(330, 680, 540, 440, 2.5, rgba(250, 189, 47), radius: 10, dash: [10, 8])
drawText("free rectangle", x: 348, y: 710, size: 19, fontName: "Menlo-Bold", color: rgba(250, 189, 47))

// World Coordinate Axes
drawLine(390, 876, 806, 876, 2, rgba(124, 111, 100), dash: [5, 5])
drawLine(600, 736, 600, 1076, 2, rgba(124, 111, 100), dash: [5, 5])
drawText("+x", x: 812, y: 882, size: 18, fontName: "Menlo", color: rgba(168, 153, 132))
drawText("+y", x: 612, y: 1068, size: 18, fontName: "Menlo", color: rgba(168, 153, 132))

// BoundingBox
fillRect(412, 787, 376, 176, rgba(254, 128, 25, 0.08))
strokeRect(412, 787, 376, 176, 2, rgba(254, 128, 25), dash: [6, 4])
drawText("bounding box", x: 414, y: 775, size: 17, fontName: "Menlo", color: rgba(254, 128, 25))

// Wires & Op-Amp Symbol
drawLine(420, 830, 510, 830, 6, rgba(131, 165, 152))
drawLine(420, 920, 510, 920, 6, rgba(131, 165, 152))
drawLine(690, 875, 780, 875, 6, rgba(131, 165, 152))

ctx.beginPath()
ctx.move(to: CGPoint(x: 510 * sx, y: 790 * sy))
ctx.addLine(to: CGPoint(x: 510 * sx, y: 960 * sy))
ctx.addLine(to: CGPoint(x: 690 * sx, y: 875 * sy))
ctx.closePath()
ctx.setFillColor(rgba(29, 32, 33))
ctx.fillPath()

ctx.beginPath()
ctx.move(to: CGPoint(x: 510 * sx, y: 790 * sy))
ctx.addLine(to: CGPoint(x: 510 * sx, y: 960 * sy))
ctx.addLine(to: CGPoint(x: 690 * sx, y: 875 * sy))
ctx.closePath()
ctx.setStrokeColor(rgba(254, 128, 25))
ctx.setLineWidth(6 * s)
ctx.setLineJoin(.round)
ctx.strokePath()

drawText("+", x: 530, y: 842, size: 30, fontName: "Menlo-Bold", color: rgba(251, 241, 199))
drawText("-", x: 530, y: 932, size: 30, fontName: "Menlo-Bold", color: rgba(251, 241, 199))

// Pins
fillRect(412, 822, 16, 16, rgba(251, 73, 52))
fillRect(412, 912, 16, 16, rgba(251, 73, 52))
fillRect(772, 867, 16, 16, rgba(251, 73, 52))

// Cursor-Anchored Zoom Reticle
drawCircle(690, 875, 26, stroke: rgba(250, 189, 47), lineWidth: 3)
drawCircle(690, 875, 5, fill: rgba(250, 189, 47))
drawText("zoom here", x: 660, y: 1000, size: 18, fontName: "Menlo", color: rgba(250, 189, 47))

// Bottom Floating Nav Pill + History Scrubber
fillRect(420, 1140, 360, 42, rgba(50, 48, 47), radius: 21)
strokeRect(420, 1140, 360, 42, 2, rgba(124, 111, 100), radius: 21)
drawText("Pan  |  Zoom  |  Fit  |  Grid", x: 600, y: 1168, size: 17, fontName: "Menlo", color: rgba(235, 219, 178), align: .center)

fillRect(110, 1198, 980, 38, rgba(50, 48, 47), radius: 8)
strokeRect(110, 1198, 980, 38, 2, rgba(102, 92, 84), radius: 8)
drawText("HISTORY   |<   <   >   >|", x: 134, y: 1223, size: 17, fontName: "Menlo", color: rgba(168, 153, 132))
drawLine(450, 1217, 690, 1217, 3, rgba(254, 128, 25))
drawCircle(450, 1217, 6, fill: rgba(124, 111, 100))
drawCircle(530, 1217, 6, fill: rgba(124, 111, 100))
drawCircle(610, 1217, 6, fill: rgba(124, 111, 100))
drawCircle(690, 1217, 8, fill: rgba(254, 128, 25))

// 5. Math Formula Ribbon
fillRect(80, 1304, 1040, 136, rgba(50, 48, 47, 0.8), radius: 16)
strokeRect(80, 1304, 1040, 136, 2, rgba(80, 73, 69), radius: 16)
drawText("screen = offset + world × zoom", x: 120, y: 1360, size: 28, fontName: "Menlo-Bold", color: rgba(254, 128, 25))
drawText("placed = origin + turn(flip(point))", x: 120, y: 1412, size: 26, fontName: "Menlo", color: rgba(184, 187, 38))

// 6. Footer
drawText(author, x: 80, y: 1520, size: 34, fontName: "HelveticaNeue-Bold", color: rgba(251, 241, 199))

guard let image = ctx.makeImage() else { fatalError("makeImage failed") }
let url = URL(fileURLWithPath: outPath) as CFURL
guard let dest = CGImageDestinationCreateWithURL(url, UTType.png.identifier as CFString, 1, nil) else {
    fatalError("CGImageDestinationCreateWithURL failed")
}
CGImageDestinationAddImage(dest, image, nil)
if !CGImageDestinationFinalize(dest) {
    fatalError("CGImageDestinationFinalize failed")
}
print("Generated cover PNG:", outPath)
