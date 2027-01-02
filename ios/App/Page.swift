import BoardCore
import CoreGraphics
import ImageIO
import Observation

enum Tool: CaseIterable {
    case pen, marker, eraser

    /// In pixels of the board. Wider than with the board's pen, as fingers are less exact.
    var width: CGFloat {
        switch self {
        case .pen: 22
        case .marker: 74
        case .eraser: 150
        }
    }
}

struct Stroke {
    var tool: Tool
    var points: [CGPoint]

    /// Through the middle between every two points, which makes it round.
    var path: CGPath {
        let path = CGMutablePath()
        guard let first = points.first else { return path }
        path.move(to: first)
        for (a, b) in zip(points.dropFirst(), points.dropFirst(2)) {
            path.addQuadCurve(to: CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2), control: a)
        }
        // A dot for a single point.
        path.addLine(to: points.last ?? first)
        return path
    }
}

/// What is drawn on, in the pixels of the board.
@Observable @MainActor
final class Page {
    /// Everything except for the stroke that is being drawn.
    private(set) var image: CGImage?
    private(set) var current: Stroke?
    private(set) var strokes: [Stroke] = []
    @ObservationIgnored private let before: CGImage?
    @ObservationIgnored private let context: CGContext

    static let side = CGFloat(PNG.side)

    init(before: CGImage? = nil) {
        self.before = before
        context = Self.makeContext()
        redraw()
    }

    private static func makeContext() -> CGContext {
        let side = PNG.side
        let context = CGContext(
            data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
        // From the top, like the screen.
        context.translateBy(x: 0, y: CGFloat(side))
        context.scaleBy(x: 1, y: -1)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        return context
    }

    func draw(to point: CGPoint, with tool: Tool) {
        if current == nil { current = Stroke(tool: tool, points: []) }
        if current?.points.last != point { current?.points.append(point) }
    }

    func lift() {
        guard let stroke = current else { return }
        current = nil
        strokes.append(stroke)
        Self.add(stroke, to: context)
        image = context.makeImage()
    }

    func undo() {
        guard strokes.popLast() != nil else { return }
        redraw()
    }

    private func redraw() {
        let all = CGRect(x: 0, y: 0, width: Self.side, height: Self.side)
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(all)
        if let before {
            context.saveGState()
            context.translateBy(x: 0, y: Self.side)
            context.scaleBy(x: 1, y: -1)
            context.draw(before, in: all)
            context.restoreGState()
        }
        for stroke in strokes { Self.add(stroke, to: context) }
        image = context.makeImage()
    }

    private static func add(_ stroke: Stroke, to context: CGContext) {
        context.setStrokeColor(gray: stroke.tool == .eraser ? 1 : 0, alpha: 1)
        context.setLineWidth(stroke.tool.width)
        context.addPath(stroke.path)
        context.strokePath()
    }

    /// One byte for each pixel, from the top.
    var gray: [UInt8] { Self.gray(context) }

    private static func gray(_ context: CGContext) -> [UInt8] {
        Array(UnsafeRawBufferPointer(start: context.data, count: PNG.side * PNG.side))
    }

    /// As it is, without making it smaller.
    static func load(_ name: String?) -> CGImage? {
        guard let name, let source = CGImageSourceCreateWithURL(Home.store.pictures.file(name) as CFURL, nil)
        else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }

    #if DEBUG
    static func sampleHeart() -> [UInt8] {
        let context = makeContext()
        context.translateBy(x: -120, y: 60)
        context.scaleBy(x: 5.6, y: 5.6)
        context.setLineWidth(6)
        func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: -100, y: -100, width: 1000, height: 1000))
        context.move(to: point(181, 232))
        context.addCurve(to: point(74, 104), control1: point(150, 205), control2: point(78, 160))
        context.addCurve(to: point(128, 51), control1: point(72, 70), control2: point(98, 48))
        context.addCurve(to: point(182, 97), control1: point(154, 54), control2: point(172, 71))
        context.addCurve(to: point(242, 48), control1: point(190, 67), control2: point(212, 47))
        context.addCurve(to: point(289, 110), control1: point(274, 49), control2: point(294, 76))
        context.addCurve(to: point(179, 234), control1: point(281, 164), control2: point(219, 202))
        context.strokePath()
        return gray(context)
    }
    #endif
}
