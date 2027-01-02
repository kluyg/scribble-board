import Foundation

/// Pictures as the board wants them: 1760 by 1760 pixels, black or white, not interlaced.
public enum PNG {
    public static let side = 1760

    /// From one byte for each pixel, where less than half is black.
    public static func encode(gray: [UInt8]) -> Data {
        precondition(gray.count == side * side)
        var rows = Data(capacity: side * (side / 8 + 1))
        for y in 0..<side {
            rows.append(0) // Without a filter.
            for x in stride(from: y * side, to: (y + 1) * side, by: 8) {
                var byte: UInt8 = 0
                for bit in 0..<8 where gray[x + bit] >= 128 {
                    byte |= 0x80 >> UInt8(bit)
                }
                rows.append(byte)
            }
        }
        var png = Data([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
        // 1 bit, gray, and the only ways there are to compress, filter and not interlace.
        append("IHDR", bytes(UInt32(side)) + bytes(UInt32(side)) + Data([1, 0, 0, 0, 0]), to: &png)
        append("IDAT", Data([0x78, 0x01]) + deflate(rows) + bytes(adler32(rows)), to: &png)
        append("IEND", Data(), to: &png)
        return png
    }

    /// Whether the board would take this, by its header.
    static func isDrawing(_ png: Data) -> Bool {
        let start = Data([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]) + Data("IHDR".utf8)
            + bytes(UInt32(side)) + bytes(UInt32(side)) + Data([1, 0])
        return png.prefix(start.count) == start
    }

    private static func append(_ name: String, _ data: Data, to png: inout Data) {
        let chunk = Data(name.utf8) + data
        png += bytes(UInt32(data.count)) + chunk + bytes(crc32(chunk))
    }

    private static func bytes(_ number: UInt32) -> Data {
        withUnsafeBytes(of: number.bigEndian) { Data($0) }
    }

    private static func deflate(_ data: Data) -> Data {
        #if canImport(Darwin)
        // Despite its name this is what goes inside of zlib's format.
        if let small = try? (data as NSData).compressed(using: .zlib) { return small as Data }
        #endif
        // As it is, in blocks.
        var result = Data()
        var start = 0
        while start < data.count {
            let end = min(start + 0xffff, data.count)
            let length = UInt16(end - start)
            result.append(end == data.count ? 1 : 0)
            for part in [length, ~length] {
                result.append(UInt8(part & 0xff))
                result.append(UInt8(part >> 8))
            }
            result += data[start..<end]
            start = end
        }
        return result
    }

    private static func adler32(_ data: Data) -> UInt32 {
        var a: UInt32 = 1, b: UInt32 = 0
        for byte in data {
            a = (a + UInt32(byte)) % 65521
            b = (b + a) % 65521
        }
        return b << 16 | a
    }

    private static let crcTable: [UInt32] = (0..<256).map { n in
        (0..<8).reduce(UInt32(n)) { c, _ in c & 1 == 1 ? 0xedb8_8320 ^ (c >> 1) : c >> 1 }
    }

    private static func crc32(_ data: Data) -> UInt32 {
        ~data.reduce(~0) { crcTable[Int(($0 ^ UInt32($1)) & 0xff)] ^ ($0 >> 8) }
    }
}
