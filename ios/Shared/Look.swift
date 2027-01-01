import BoardCore
import ImageIO
import SwiftUI

/// Black on white like the board, and blue for what the board doesn't have yet.
extension Color {
    static let ink = Color(white: 0.067)
    static let paper = Color(red: 0.953, green: 0.953, blue: 0.945)
    static let quiet = Color(red: 0.333, green: 0.333, blue: 0.31)
    static let waiting = Color(red: 0.122, green: 0.31, blue: 0.847)
}

struct Checkbox: View {
    var isOn: Bool
    var color = Color.ink
    var size: CGFloat = 22

    var body: some View {
        RoundedRectangle(cornerRadius: size / 5)
            .fill(isOn ? color : .white)
            .overlay {
                RoundedRectangle(cornerRadius: size / 5).strokeBorder(color, lineWidth: 1.75)
            }
            .overlay {
                if isOn {
                    Image(systemName: "checkmark").font(.system(size: size * 0.6, weight: .bold)).foregroundStyle(.white)
                }
            }
            .frame(width: size, height: size)
    }
}

/// A drawing, no larger than needed.
struct Picture: View {
    var name: String?
    /// Of its longer side on the screen.
    var points: CGFloat
    @Environment(\.displayScale) private var scale

    var body: some View {
        if let name, let image = Self.load(name, pixels: Int(points * scale)) {
            Image(decorative: image, scale: scale).resizable().scaledToFit()
        } else {
            Image(systemName: "scribble").foregroundStyle(Color.quiet)
        }
    }

    private static let cache = NSCache<NSString, CGImage>()

    static func load(_ name: String, pixels: Int) -> CGImage? {
        let key = "\(name) \(pixels)" as NSString
        if let image = cache.object(forKey: key) { return image }
        let options = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: pixels,
        ] as [CFString: Any]
        guard let source = CGImageSourceCreateWithURL(Home.store.pictures.file(name) as CFURL, nil),
            let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        cache.setObject(image, forKey: key)
        return image
    }
}

extension Version {
    /// For VoiceOver.
    var label: String {
        switch note.content {
        case .typed(let text): text
        case .drawn: "Drawing"
        case .list: note.items.isEmpty ? "Empty list" : "List: " + note.items.map(\.text).joined(separator: ", ")
        }
    }
}

extension [Item] {
    var left: Int { filter { !$0.done }.count }

    var summary: String {
        isEmpty ? "Empty list" : left == 0 ? "All done" : "\(left) left to get"
    }
}
