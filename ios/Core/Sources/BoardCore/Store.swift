import Foundation

/// The board on disk. The app and its widgets are separate programs that share it, so every
/// change reads it again first, and only one of them changes it at a time.
public final class Store: Sendable {
    public let pictures: Pictures
    private let folder: URL
    private let file: URL

    public init(folder: URL) {
        self.folder = folder
        file = folder.appendingPathComponent("board.json")
        pictures = Pictures(folder: folder.appendingPathComponent("pictures"))
    }

    public func load() throws -> Board {
        do {
            return try JSONDecoder().decode(Board.self, from: Data(contentsOf: file))
        } catch CocoaError.fileReadNoSuchFile {
            return Board()
        }
    }

    /// Nothing changes if this throws.
    @discardableResult
    public func change<T>(_ work: (inout Board) throws -> T) throws -> T {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let lock = open(folder.appendingPathComponent("lock").path, O_CREAT | O_RDWR, 0o600)
        guard lock >= 0 else { throw CocoaError(.fileWriteUnknown) }
        defer { close(lock) }
        guard flock(lock, LOCK_EX) == 0 else { throw CocoaError(.fileLocking) }
        var board = try load()
        let result = try work(&board)
        try JSONEncoder().encode(board).write(to: file, options: .atomic)
        return result
    }

    public func savePicture(gray: [UInt8]) throws -> String {
        try pictures.save(PNG.encode(gray: gray))
    }

    /// Delete the pictures that nothing needs any more.
    public func tidy() {
        _ = try? change { pictures.keep($0.pictureNames) }
    }
}
