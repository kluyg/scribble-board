import Foundation

/// The pictures of the drawings, each in a file named after what is in it. So two notes, or
/// two versions of one, never get in each other's way.
public struct Pictures: Sendable {
    public let folder: URL

    public init(folder: URL) {
        self.folder = folder
    }

    public func file(_ name: String) -> URL {
        folder.appendingPathComponent(name).appendingPathExtension("png")
    }

    public func load(_ name: String) throws -> Data {
        try Data(contentsOf: file(name))
    }

    /// Returns its name.
    public func save(_ png: Data) throws -> String {
        let name = Self.name(png)
        let file = file(name)
        if !FileManager.default.fileExists(atPath: file.path) {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try png.write(to: file, options: .atomic)
        }
        return name
    }

    /// Delete all others, except for those that someone may be about to use.
    public func keep(_ names: Set<String>, now: Date = .now) {
        let files = try? FileManager.default.contentsOfDirectory(
            at: folder, includingPropertiesForKeys: [.contentModificationDateKey])
        for file in files ?? [] where !names.contains(file.deletingPathExtension().lastPathComponent) {
            let changed = try? file.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
            if let changed, now.timeIntervalSince(changed) > 3600 {
                try? FileManager.default.removeItem(at: file)
            }
        }
    }

    /// FNV-1a with 128 bits, and the length. It only has to tell a family's drawings apart.
    static func name(_ png: Data) -> String {
        var high: UInt64 = 0x6c62_272e_07bb_0142, low: UInt64 = 0x62b8_2175_6295_c58d
        for byte in png {
            low ^= UInt64(byte)
            // Times 2^88 + 0x13b.
            let product = low.multipliedFullWidth(by: 0x13b)
            high = high &* 0x13b &+ product.high &+ (low << 24)
            low = product.low
        }
        return String(format: "%016lx%016lx-%d", high, low, png.count)
    }
}
