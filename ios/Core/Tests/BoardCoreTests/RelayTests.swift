#if canImport(CryptoKit)
import Foundation
import Testing
@testable import BoardCore

private let address = ProcessInfo.processInfo.environment["SCRIBBLE_RELAY"]

/// Two phones and the relay that is in this repository, with the address in SCRIBBLE_RELAY.
@Test(.enabled(if: address != nil)) func tradesNotesThroughTheRealRelay() async throws {
    let relay = try #require(address.flatMap(URL.init(string:)))
    let pairing = Pairing(relay: relay, key: Data((0..<32).map { _ in UInt8.random(in: 0...255) }))
    let stores = (0..<2).map { _ in
        Store(folder: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
    }
    let phones = stores.map { Syncer(store: $0) }
    for store in stores { try store.change { $0.connect(pairing) } }
    await #expect(throws: SyncError.gone) { try await phones[0].sync() }

    // Only a board makes one at the relay.
    var create = URLRequest(url: relay.appendingPathComponent("v1/sync"))
    create.httpMethod = "POST"
    create.setValue("Bearer \(BoardSeal(pairing).token)", forHTTPHeaderField: "Authorization")
    create.httpBody = Data(#"{"since":0,"changes":[],"create":true}"#.utf8)
    _ = try await URLSession.shared.data(for: create)

    var gray = [UInt8](repeating: 255, count: PNG.side * PNG.side)
    for i in gray.indices where i % 7 == 0 { gray[i] = 0 }
    let picture = try stores[0].savePicture(gray: gray)
    let ids = try stores[0].change { board in
        [board.add(.drawn, picture: picture), board.add(.list([Item(text: "Cr\u{e8}me fra\u{ee}che")]))]
    }
    try await phones[0].sync()
    try await phones[1].sync()
    #expect(try stores[1].load()[ids[0]]?.picture == picture)
    try stores[1].change { $0.toggle(ids[1], item: 0) }
    try stores[0].change { board in
        board.change(ids[1]) { $0.note.content = .list($0.note.items + [Item(text: "Tea")]) }
        board.delete(ids[0])
    }
    try await phones[1].sync()
    try await phones[0].sync()
    try await phones[1].sync()
    let boards = try stores.map { try $0.load() }
    #expect(boards[0].all == boards[1].all && boards[0].all.count == 1)
    #expect(boards[1][ids[1]]?.note.items == [Item(text: "Cr\u{e8}me fra\u{ee}che", done: true), Item(text: "Tea")])
    #expect(!boards[0].isGone && boards[0].waiting == 2)

    var delete = URLRequest(url: relay.appendingPathComponent("v1/board"))
    delete.httpMethod = "DELETE"
    delete.setValue("Bearer \(BoardSeal(pairing).token)", forHTTPHeaderField: "Authorization")
    _ = try await URLSession.shared.data(for: delete)
    await #expect(throws: SyncError.gone) { try await phones[0].sync() }
}
#endif
