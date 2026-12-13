// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation
import CoreGraphics
import CoreText
import ImageIO
import UniformTypeIdentifiers

// Batch SVG -> high-DPI PNG renderer using CoreGraphics & CoreText.
// Usage: render_svg.swift <scale> <in1.svg> <out1.png> [<in2.svg> <out2.png> ...]

guard CommandLine.arguments.count >= 4,
      let scaleVal = Double(CommandLine.arguments[1]),
      scaleVal > 0,
      (CommandLine.arguments.count - 2) % 2 == 0 else {
    fputs("Usage: render_svg.swift <scale> <in1.svg> <out1.png> [...]\n", stderr)
    exit(1)
}

let renderScale = CGFloat(scaleVal)

struct GroupState {
    var opacity: CGFloat
    var tx: CGFloat
    var ty: CGFloat
    var sx: CGFloat
    var sy: CGFloat
}

struct TextCapture {
    var attrs: [String: String]
    var content: String
}

func parseNumbers(_ raw: String) -> [CGFloat] {
    var result: [CGFloat] = []
    let scanner = Scanner(string: raw)
    let skipChars = CharacterSet(charactersIn: ", \t\r\n")
    scanner.charactersToBeSkipped = skipChars
    while !scanner.isAtEnd {
        if let val = scanner.scanDouble() {
            result.append(CGFloat(val))
        } else {
            // Advance past any unexpected char to avoid infinite loop
            _ = scanner.scanCharacter()
        }
    }
    return result
}

func parsePoints(_ raw: String) -> [CGPoint] {
    let nums = parseNumbers(raw)
    var pts: [CGPoint] = []
    var i = 0
    while i + 1 < nums.count {
        pts.append(CGPoint(x: nums[i], y: nums[i + 1]))
        i += 2
    }
    return pts
}

func parseColor(_ raw: String?, opacity: CGFloat, colorSpace: CGColorSpace) -> CGColor? {
    guard let s = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
          !s.isEmpty,
          s.lowercased() != "none",
          s.lowercased() != "transparent" else {
        return nil
    }
    let lower = s.lowercased()
    if lower == "black" {
        return CGColor(colorSpace: colorSpace, components: [0, 0, 0, opacity])
    }
    if lower == "white" {
        return CGColor(colorSpace: colorSpace, components: [1, 1, 1, opacity])
    }
    if lower.hasPrefix("#") {
        let hex = String(lower.dropFirst())
        if hex.count == 6, let val = UInt32(hex, radix: 16) {
            let r = CGFloat((val >> 16) & 0xFF) / 255.0
            let g = CGFloat((val >> 8) & 0xFF) / 255.0
            let b = CGFloat(val & 0xFF) / 255.0
            return CGColor(colorSpace: colorSpace, components: [r, g, b, opacity])
        } else if hex.count == 3, let val = UInt32(hex, radix: 16) {
            let r = CGFloat(((val >> 8) & 0xF) * 17) / 255.0
            let g = CGFloat(((val >> 4) & 0xF) * 17) / 255.0
            let b = CGFloat((val & 0xF) * 17) / 255.0
            return CGColor(colorSpace: colorSpace, components: [r, g, b, opacity])
        }
    }
    return nil
}

func parseTransform(_ raw: String?) -> (tx: CGFloat, ty: CGFloat, sx: CGFloat, sy: CGFloat) {
    guard let raw = raw, !raw.isEmpty else { return (0, 0, 1, 1) }
    var tx: CGFloat = 0
    var ty: CGFloat = 0
    var sx: CGFloat = 1
    var sy: CGFloat = 1

    if let r = raw.range(of: #"translate\(\s*([^)]+)\)"#, options: .regularExpression) {
        let inner = String(raw[r])
        let nums = parseNumbers(inner.replacingOccurrences(of: "translate(", with: "").replacingOccurrences(of: ")", with: ""))
        if nums.count >= 1 { tx += nums[0] }
        if nums.count >= 2 { ty += nums[1] }
    }
    if let r = raw.range(of: #"scale\(\s*([^)]+)\)"#, options: .regularExpression) {
        let inner = String(raw[r])
        let nums = parseNumbers(inner.replacingOccurrences(of: "scale(", with: "").replacingOccurrences(of: ")", with: ""))
        if nums.count >= 1 {
            sx *= nums[0]
            sy *= (nums.count >= 2 ? nums[1] : nums[0])
        }
    }
    return (tx, ty, sx, sy)
}

enum PathToken {
    case cmd(Character)
    case num(CGFloat)
}

func tokenizePath(_ d: String) -> [PathToken] {
    var tokens: [PathToken] = []
    let chars = Array(d)
    var i = 0
    let n = chars.count
    let commandSet: Set<Character> = Set("MmLlHhVvCcSsQqTtAaZz")

    while i < n {
        let ch = chars[i]
        if ch == "," || ch.isWhitespace {
            i += 1
            continue
        }
        if commandSet.contains(ch) {
            tokens.append(.cmd(ch))
            i += 1
            continue
        }
        // Parse number
        let start = i
        if chars[i] == "+" || chars[i] == "-" {
            i += 1
        }
        var seenDot = false
        var seenExp = false
        while i < n {
            let c = chars[i]
            if c.isNumber {
                i += 1
            } else if c == "." && !seenDot && !seenExp {
                seenDot = true
                i += 1
            } else if (c == "e" || c == "E") && !seenExp {
                seenExp = true
                i += 1
                if i < n && (chars[i] == "+" || chars[i] == "-") {
                    i += 1
                }
            } else {
                break
            }
        }
        let slice = String(chars[start..<i])
        if let val = Double(slice) {
            tokens.append(.num(CGFloat(val)))
        } else {
            // Safeguard against malformed token
            i = max(i, start + 1)
        }
    }
    return tokens
}

// Convert SVG elliptical arc (W3C SVG 1.1 F.6.5) to cubic Beziers on CGMutablePath.
func appendSvgArc(
    to path: CGMutablePath,
    from p1: CGPoint,
    to p2: CGPoint,
    rxIn: CGFloat,
    ryIn: CGFloat,
    phiDeg: CGFloat,
    largeArc: Bool,
    sweep: Bool,
    mapPoint: (CGFloat, CGFloat) -> CGPoint,
    scaleLength: (CGFloat) -> CGFloat
) {
    if p1 == p2 { return }
    var rx = abs(rxIn)
    var ry = abs(ryIn)
    if rx <= 1e-6 || ry <= 1e-6 {
        path.addLine(to: mapPoint(p2.x, p2.y))
        return
    }

    let phi = phiDeg * .pi / 180.0
    let cosPhi = cos(phi)
    let sinPhi = sin(phi)

    let dx2 = (p1.x - p2.x) * 0.5
    let dy2 = (p1.y - p2.y) * 0.5
    let x1p = cosPhi * dx2 + sinPhi * dy2
    let y1p = -sinPhi * dx2 + cosPhi * dy2

    var rxSq = rx * rx
    var rySq = ry * ry
    let x1pSq = x1p * x1p
    let y1pSq = y1p * y1p

    let lambda = x1pSq / rxSq + y1pSq / rySq
    if lambda > 1.0 {
        let s = sqrt(lambda)
        rx *= s
        ry *= s
        rxSq = rx * rx
        rySq = ry * ry
    }

    let den = rxSq * y1pSq + rySq * x1pSq
    if den <= 1e-12 {
        path.addLine(to: mapPoint(p2.x, p2.y))
        return
    }
    let num = max(0.0, rxSq * rySq - rxSq * y1pSq - rySq * x1pSq)
    var coef = sqrt(num / den)
    if largeArc == sweep {
        coef = -coef
    }
    let cxp = coef * (rx * y1p) / ry
    let cyp = coef * -(ry * x1p) / rx

    let cx = cosPhi * cxp - sinPhi * cyp + (p1.x + p2.x) * 0.5
    let cy = sinPhi * cxp + cosPhi * cyp + (p1.y + p2.y) * 0.5

    func vecAngle(_ ux: CGFloat, _ uy: CGFloat, _ vx: CGFloat, _ vy: CGFloat) -> CGFloat {
        let dot = ux * vx + uy * vy
        let len = sqrt((ux * ux + uy * uy) * (vx * vx + vy * vy))
        guard len > 1e-12 else { return 0 }
        let ratio = max(-1.0, min(1.0, dot / len))
        var ang = acos(ratio)
        if ux * vy - uy * vx < 0 {
            ang = -ang
        }
        return ang
    }

    let ux = (x1p - cxp) / rx
    let uy = (y1p - cyp) / ry
    let vx = (-x1p - cxp) / rx
    let vy = (-y1p - cyp) / ry

    let theta1 = vecAngle(1.0, 0.0, ux, uy)
    var dTheta = vecAngle(ux, uy, vx, vy)
    if !sweep && dTheta > 0 {
        dTheta -= 2.0 * .pi
    } else if sweep && dTheta < 0 {
        dTheta += 2.0 * .pi
    }

    let segs = max(1, Int(ceil(abs(dTheta) / (.pi * 0.5))))
    let segTheta = dTheta / CGFloat(segs)
    let alpha = (4.0 / 3.0) * tan(segTheta * 0.25)

    for s in 0..<segs {
        let a1 = theta1 + CGFloat(s) * segTheta
        let a2 = a1 + segTheta

        let cos1 = cos(a1), sin1 = sin(a1)
        let cos2 = cos(a2), sin2 = sin(a2)

        let ep1x = cos1 - alpha * sin1
        let ep1y = sin1 + alpha * cos1
        let ep2x = cos2 + alpha * sin2
        let ep2y = sin2 - alpha * cos2
        let ep3x = cos2
        let ep3y = sin2

        func toUser(_ ex: CGFloat, _ ey: CGFloat) -> CGPoint {
            let sx = ex * rx
            let sy = ey * ry
            let ux = cosPhi * sx - sinPhi * sy + cx
            let uy = sinPhi * sx + cosPhi * sy + cy
            return mapPoint(ux, uy)
        }

        _ = scaleLength(0)
        path.addCurve(to: toUser(ep3x, ep3y), control1: toUser(ep1x, ep1y), control2: toUser(ep2x, ep2y))
    }
}

class SvgRenderer: NSObject, XMLParserDelegate {
    let scale: CGFloat
    let colorSpace = CGColorSpaceCreateDeviceRGB()

    var minX: CGFloat = 0
    var minY: CGFloat = 0
    var vbW: CGFloat = 600
    var vbH: CGFloat = 400
    var ctx: CGContext?
    var groupStack: [GroupState] = [GroupState(opacity: 1.0, tx: 0, ty: 0, sx: 1, sy: 1)]
    var currentText: TextCapture?

    init(scale: CGFloat) {
        self.scale = scale
    }

    func currentGroup() -> GroupState {
        return groupStack.last ?? GroupState(opacity: 1.0, tx: 0, ty: 0, sx: 1, sy: 1)
    }

    func mapX(_ x: CGFloat) -> CGFloat {
        let g = currentGroup()
        return ((x * g.sx + g.tx) - minX) * scale
    }

    func mapY(_ y: CGFloat) -> CGFloat {
        let g = currentGroup()
        return ((y * g.sy + g.ty) - minY) * scale
    }

    func mapPoint(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
        return CGPoint(x: mapX(x), y: mapY(y))
    }

    func mapLen(_ v: CGFloat) -> CGFloat {
        let g = currentGroup()
        return v * ((g.sx + g.sy) * 0.5) * scale
    }

    func applyStrokeStyle(_ attrs: [String: String], to ctx: CGContext) {
        let lw = CGFloat(Double(attrs["stroke-width"] ?? "1") ?? 1.0)
        ctx.setLineWidth(max(0.5, mapLen(lw)))

        switch attrs["stroke-linecap"]?.lowercased() {
        case "round": ctx.setLineCap(.round)
        case "square": ctx.setLineCap(.square)
        default: ctx.setLineCap(.butt)
        }

        switch attrs["stroke-linejoin"]?.lowercased() {
        case "round": ctx.setLineJoin(.round)
        case "bevel": ctx.setLineJoin(.bevel)
        default: ctx.setLineJoin(.miter)
        }

        if let dashStr = attrs["stroke-dasharray"], dashStr != "none" {
            let nums = parseNumbers(dashStr).map { max(0.5, mapLen($0)) }
            if !nums.isEmpty {
                ctx.setLineDash(phase: 0, lengths: nums)
            } else {
                ctx.setLineDash(phase: 0, lengths: [])
            }
        } else {
            ctx.setLineDash(phase: 0, lengths: [])
        }
    }

    func paintPath(_ path: CGPath, attrs: [String: String], defaultFill: String? = "black") {
        guard let ctx = ctx else { return }
        let g = currentGroup()
        let baseOpacity = CGFloat(Double(attrs["opacity"] ?? "1") ?? 1.0) * g.opacity
        let fillOpacity = CGFloat(Double(attrs["fill-opacity"] ?? "1") ?? 1.0) * baseOpacity
        let strokeOpacity = CGFloat(Double(attrs["stroke-opacity"] ?? "1") ?? 1.0) * baseOpacity

        let fillColor = parseColor(attrs["fill"] ?? defaultFill, opacity: fillOpacity, colorSpace: colorSpace)
        let strokeColor = parseColor(attrs["stroke"], opacity: strokeOpacity, colorSpace: colorSpace)

        ctx.saveGState()
        if let fc = fillColor {
            ctx.setFillColor(fc)
            ctx.addPath(path)
            if attrs["fill-rule"]?.lowercased() == "evenodd" {
                ctx.fillPath(using: .evenOdd)
            } else {
                ctx.fillPath()
            }
        }
        if let sc = strokeColor {
            ctx.setStrokeColor(sc)
            applyStrokeStyle(attrs, to: ctx)
            ctx.addPath(path)
            ctx.strokePath()
        }
        ctx.restoreGState()
    }

    func buildPath(fromD d: String) -> CGPath {
        let tokens = tokenizePath(d)
        let path = CGMutablePath()
        var idx = 0
        var cur = CGPoint.zero
        var subpathStart = CGPoint.zero
        var lastCubicCtrl: CGPoint?
        var lastQuadCtrl: CGPoint?
        var currentCmd: Character = " "

        func nextNum() -> CGFloat? {
            guard idx < tokens.count else { return nil }
            if case .num(let v) = tokens[idx] {
                idx += 1
                return v
            }
            return nil
        }

        func hasMoreNumbers() -> Bool {
            guard idx < tokens.count else { return false }
            if case .num = tokens[idx] { return true }
            return false
        }

        while idx < tokens.count {
            if case .cmd(let c) = tokens[idx] {
                currentCmd = c
                idx += 1
            }

            switch currentCmd {
            case "M", "m":
                guard let nx = nextNum(), let ny = nextNum() else { break }
                let target = currentCmd == "m" ? CGPoint(x: cur.x + nx, y: cur.y + ny) : CGPoint(x: nx, y: ny)
                path.move(to: mapPoint(target.x, target.y))
                cur = target
                subpathStart = target
                lastCubicCtrl = nil
                lastQuadCtrl = nil
                currentCmd = (currentCmd == "m") ? "l" : "L"

            case "L", "l":
                while hasMoreNumbers() {
                    guard let nx = nextNum(), let ny = nextNum() else { break }
                    let target = currentCmd == "l" ? CGPoint(x: cur.x + nx, y: cur.y + ny) : CGPoint(x: nx, y: ny)
                    path.addLine(to: mapPoint(target.x, target.y))
                    cur = target
                    lastCubicCtrl = nil
                    lastQuadCtrl = nil
                }

            case "H", "h":
                while hasMoreNumbers() {
                    guard let nx = nextNum() else { break }
                    let targetX = currentCmd == "h" ? cur.x + nx : nx
                    cur = CGPoint(x: targetX, y: cur.y)
                    path.addLine(to: mapPoint(cur.x, cur.y))
                    lastCubicCtrl = nil
                    lastQuadCtrl = nil
                }

            case "V", "v":
                while hasMoreNumbers() {
                    guard let ny = nextNum() else { break }
                    let targetY = currentCmd == "v" ? cur.y + ny : ny
                    cur = CGPoint(x: cur.x, y: targetY)
                    path.addLine(to: mapPoint(cur.x, cur.y))
                    lastCubicCtrl = nil
                    lastQuadCtrl = nil
                }

            case "C", "c":
                while hasMoreNumbers() {
                    guard let x1 = nextNum(), let y1 = nextNum(),
                          let x2 = nextNum(), let y2 = nextNum(),
                          let x = nextNum(), let y = nextNum() else { break }
                    let isRel = currentCmd == "c"
                    let c1 = isRel ? CGPoint(x: cur.x + x1, y: cur.y + y1) : CGPoint(x: x1, y: y1)
                    let c2 = isRel ? CGPoint(x: cur.x + x2, y: cur.y + y2) : CGPoint(x: x2, y: y2)
                    let end = isRel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                    path.addCurve(to: mapPoint(end.x, end.y), control1: mapPoint(c1.x, c1.y), control2: mapPoint(c2.x, c2.y))
                    lastCubicCtrl = c2
                    lastQuadCtrl = nil
                    cur = end
                }

            case "S", "s":
                while hasMoreNumbers() {
                    guard let x2 = nextNum(), let y2 = nextNum(),
                          let x = nextNum(), let y = nextNum() else { break }
                    let isRel = currentCmd == "s"
                    let c1 = lastCubicCtrl.map { CGPoint(x: 2 * cur.x - $0.x, y: 2 * cur.y - $0.y) } ?? cur
                    let c2 = isRel ? CGPoint(x: cur.x + x2, y: cur.y + y2) : CGPoint(x: x2, y: y2)
                    let end = isRel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                    path.addCurve(to: mapPoint(end.x, end.y), control1: mapPoint(c1.x, c1.y), control2: mapPoint(c2.x, c2.y))
                    lastCubicCtrl = c2
                    lastQuadCtrl = nil
                    cur = end
                }

            case "Q", "q":
                while hasMoreNumbers() {
                    guard let x1 = nextNum(), let y1 = nextNum(),
                          let x = nextNum(), let y = nextNum() else { break }
                    let isRel = currentCmd == "q"
                    let c1 = isRel ? CGPoint(x: cur.x + x1, y: cur.y + y1) : CGPoint(x: x1, y: y1)
                    let end = isRel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                    path.addQuadCurve(to: mapPoint(end.x, end.y), control: mapPoint(c1.x, c1.y))
                    lastQuadCtrl = c1
                    lastCubicCtrl = nil
                    cur = end
                }

            case "T", "t":
                while hasMoreNumbers() {
                    guard let x = nextNum(), let y = nextNum() else { break }
                    let isRel = currentCmd == "t"
                    let c1 = lastQuadCtrl.map { CGPoint(x: 2 * cur.x - $0.x, y: 2 * cur.y - $0.y) } ?? cur
                    let end = isRel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                    path.addQuadCurve(to: mapPoint(end.x, end.y), control: mapPoint(c1.x, c1.y))
                    lastQuadCtrl = c1
                    lastCubicCtrl = nil
                    cur = end
                }

            case "A", "a":
                while hasMoreNumbers() {
                    guard let rx = nextNum(), let ry = nextNum(),
                          let xRot = nextNum(),
                          let largeF = nextNum(), let sweepF = nextNum(),
                          let x = nextNum(), let y = nextNum() else { break }
                    let isRel = currentCmd == "a"
                    let end = isRel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                    appendSvgArc(
                        to: path,
                        from: cur,
                        to: end,
                        rxIn: rx,
                        ryIn: ry,
                        phiDeg: xRot,
                        largeArc: largeF != 0,
                        sweep: sweepF != 0,
                        mapPoint: { self.mapPoint($0, $1) },
                        scaleLength: { self.mapLen($0) }
                    )
                    cur = end
                    lastCubicCtrl = nil
                    lastQuadCtrl = nil
                }

            case "Z", "z":
                path.closeSubpath()
                cur = subpathStart
                lastCubicCtrl = nil
                lastQuadCtrl = nil

            default:
                break
            }
        }
        return path
    }

    func resolveFontName(family: String?, weight: String?, style: String?) -> String {
        let fam = (family ?? "sans-serif").lowercased()
        let isMono = fam.contains("courier") || fam.contains("menlo") || fam.contains("mono")
        let isBold = (weight ?? "").lowercased() == "bold" || (Int(weight ?? "") ?? 400) >= 600
        let isItalic = (style ?? "").lowercased() == "italic" || (style ?? "").lowercased() == "oblique"

        if isMono {
            if isBold { return "Menlo-Bold" }
            if isItalic { return "Menlo-Italic" }
            return "Menlo-Regular"
        } else {
            if isBold { return "HelveticaNeue-Bold" }
            if isItalic { return "HelveticaNeue-Italic" }
            return "HelveticaNeue"
        }
    }

    func drawTextElement(_ textStr: String, attrs: [String: String]) {
        guard let ctx = ctx, !textStr.isEmpty else { return }
        let g = currentGroup()
        let baseOpacity = CGFloat(Double(attrs["opacity"] ?? "1") ?? 1.0) * g.opacity
        guard let color = parseColor(attrs["fill"] ?? "#000000", opacity: baseOpacity, colorSpace: colorSpace) else {
            return
        }

        let x = CGFloat(Double(attrs["x"] ?? "0") ?? 0.0)
        let y = CGFloat(Double(attrs["y"] ?? "0") ?? 0.0)
        let size = CGFloat(Double(attrs["font-size"] ?? "14") ?? 14.0)
        let fontName = resolveFontName(family: attrs["font-family"], weight: attrs["font-weight"], style: attrs["font-style"])

        let pxSize = mapLen(size)
        let font = CTFontCreateWithName(fontName as CFString, pxSize, nil)
        let nsAttrs: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(rawValue: kCTFontAttributeName as String): font,
            NSAttributedString.Key(rawValue: kCTForegroundColorAttributeName as String): color
        ]
        let attrStr = NSAttributedString(string: textStr, attributes: nsAttrs)
        let line = CTLineCreateWithAttributedString(attrStr)
        let bounds = CTLineGetBoundsWithOptions(line, .useOpticalBounds)

        var drawX = mapX(x)
        let drawY = mapY(y)
        switch attrs["text-anchor"]?.lowercased() {
        case "middle":
            drawX -= (bounds.origin.x + bounds.width * 0.5)
        case "end":
            drawX -= (bounds.origin.x + bounds.width)
        default:
            break
        }

        ctx.saveGState()
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: drawX, y: drawY)
        CTLineDraw(line, ctx)
        ctx.restoreGState()
    }

    func parser(
        _ parser: XMLParser,
        didStartElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?,
        attributes attrs: [String: String]
    ) {
        let tag = elementName.lowercased()
        if tag == "svg" {
            if let vb = attrs["viewBox"] {
                let nums = parseNumbers(vb)
                if nums.count == 4 {
                    minX = nums[0]; minY = nums[1]; vbW = nums[2]; vbH = nums[3]
                }
            } else if let w = attrs["width"], let h = attrs["height"] {
                vbW = CGFloat(Double(w) ?? 600.0)
                vbH = CGFloat(Double(h) ?? 400.0)
            }
            let pxW = max(1, Int(round(vbW * scale)))
            let pxH = max(1, Int(round(vbH * scale)))
            ctx = CGContext(
                data: nil,
                width: pxW,
                height: pxH,
                bitsPerComponent: 8,
                bytesPerRow: pxW * 4,
                space: colorSpace,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )
            if let c = ctx {
                // Solid pure white background for crisp E-Ink rendering
                c.setFillColor(CGColor(colorSpace: colorSpace, components: [1, 1, 1, 1])!)
                c.fill(CGRect(x: 0, y: 0, width: pxW, height: pxH))
                c.translateBy(x: 0, y: CGFloat(pxH))
                c.scaleBy(x: 1, y: -1)
            }
        } else if tag == "g" {
            let parent = currentGroup()
            let op = CGFloat(Double(attrs["opacity"] ?? "1") ?? 1.0)
            let tf = parseTransform(attrs["transform"])
            groupStack.append(GroupState(
                opacity: parent.opacity * op,
                tx: parent.tx + tf.tx * parent.sx,
                ty: parent.ty + tf.ty * parent.sy,
                sx: parent.sx * tf.sx,
                sy: parent.sy * tf.sy
            ))
        } else if tag == "rect" {
            let x = CGFloat(Double(attrs["x"] ?? "0") ?? 0.0)
            let y = CGFloat(Double(attrs["y"] ?? "0") ?? 0.0)
            let w = CGFloat(Double(attrs["width"] ?? "0") ?? 0.0)
            let h = CGFloat(Double(attrs["height"] ?? "0") ?? 0.0)
            let rx = CGFloat(Double(attrs["rx"] ?? attrs["ry"] ?? "0") ?? 0.0)
            let ry = CGFloat(Double(attrs["ry"] ?? attrs["rx"] ?? "0") ?? 0.0)
            let rect = CGRect(x: mapX(x), y: mapY(y), width: w * currentGroup().sx * scale, height: h * currentGroup().sy * scale)
            let crx = min(rect.width * 0.5, mapLen(rx))
            let cry = min(rect.height * 0.5, mapLen(ry))
            let p = (crx > 0 || cry > 0)
                ? CGPath(roundedRect: rect, cornerWidth: crx, cornerHeight: cry, transform: nil)
                : CGPath(rect: rect, transform: nil)
            paintPath(p, attrs: attrs)
        } else if tag == "line" {
            let x1 = CGFloat(Double(attrs["x1"] ?? "0") ?? 0.0)
            let y1 = CGFloat(Double(attrs["y1"] ?? "0") ?? 0.0)
            let x2 = CGFloat(Double(attrs["x2"] ?? "0") ?? 0.0)
            let y2 = CGFloat(Double(attrs["y2"] ?? "0") ?? 0.0)
            let p = CGMutablePath()
            p.move(to: mapPoint(x1, y1))
            p.addLine(to: mapPoint(x2, y2))
            paintPath(p, attrs: attrs, defaultFill: "none")
        } else if tag == "circle" {
            let cx = CGFloat(Double(attrs["cx"] ?? "0") ?? 0.0)
            let cy = CGFloat(Double(attrs["cy"] ?? "0") ?? 0.0)
            let r = CGFloat(Double(attrs["r"] ?? "0") ?? 0.0)
            let rx = r * currentGroup().sx * scale
            let ry = r * currentGroup().sy * scale
            let center = mapPoint(cx, cy)
            let rect = CGRect(x: center.x - rx, y: center.y - ry, width: rx * 2, height: ry * 2)
            let p = CGPath(ellipseIn: rect, transform: nil)
            paintPath(p, attrs: attrs)
        } else if tag == "polygon" || tag == "polyline" {
            let pts = parsePoints(attrs["points"] ?? "")
            guard !pts.isEmpty else { return }
            let p = CGMutablePath()
            p.move(to: mapPoint(pts[0].x, pts[0].y))
            for pt in pts.dropFirst() {
                p.addLine(to: mapPoint(pt.x, pt.y))
            }
            if tag == "polygon" {
                p.closeSubpath()
                paintPath(p, attrs: attrs)
            } else {
                paintPath(p, attrs: attrs, defaultFill: "none")
            }
        } else if tag == "path" {
            if let d = attrs["d"] {
                let p = buildPath(fromD: d)
                paintPath(p, attrs: attrs)
            }
        } else if tag == "text" {
            currentText = TextCapture(attrs: attrs, content: "")
        }
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        if currentText != nil {
            currentText?.content += string
        }
    }

    func parser(
        _ parser: XMLParser,
        didEndElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?
    ) {
        let tag = elementName.lowercased()
        if tag == "g" && groupStack.count > 1 {
            groupStack.removeLast()
        } else if tag == "text", let tc = currentText {
            let cleaned = tc.content
                .replacingOccurrences(of: "[\r\n\t]+", with: " ", options: .regularExpression)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            drawTextElement(cleaned, attrs: tc.attrs)
            currentText = nil
        }
    }
}

func renderOne(svgPath: String, pngPath: String, scale: CGFloat) throws {
    let data = try Data(contentsOf: URL(fileURLWithPath: svgPath))
    let parser = XMLParser(data: data)
    let delegate = SvgRenderer(scale: scale)
    parser.delegate = delegate
    guard parser.parse() else {
        let errMsg = parser.parserError?.localizedDescription ?? "Unknown XML error"
        throw NSError(domain: "render_svg", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed parsing \(svgPath): \(errMsg)"])
    }
    guard let image = delegate.ctx?.makeImage() else {
        throw NSError(domain: "render_svg", code: 2, userInfo: [NSLocalizedDescriptionKey: "makeImage failed for \(svgPath)"])
    }
    let outUrl = URL(fileURLWithPath: pngPath) as CFURL
    guard let dest = CGImageDestinationCreateWithURL(outUrl, UTType.png.identifier as CFString, 1, nil) else {
        throw NSError(domain: "render_svg", code: 3, userInfo: [NSLocalizedDescriptionKey: "CGImageDestination failed for \(pngPath)"])
    }
    CGImageDestinationAddImage(dest, image, nil)
    guard CGImageDestinationFinalize(dest) else {
        throw NSError(domain: "render_svg", code: 4, userInfo: [NSLocalizedDescriptionKey: "CGImageDestinationFinalize failed for \(pngPath)"])
    }
}

var idx = 2
while idx + 1 < CommandLine.arguments.count {
    let inSvg = CommandLine.arguments[idx]
    let outPng = CommandLine.arguments[idx + 1]
    do {
        try renderOne(svgPath: inSvg, pngPath: outPng, scale: renderScale)
    } catch {
        fputs("Error: \(error.localizedDescription)\n", stderr)
        exit(1)
    }
    idx += 2
}
print("Rendered \((CommandLine.arguments.count - 2) / 2) SVG(s) at \(scaleVal)x scale")
