import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import Testing
@testable import BoardCore

/// Hides nothing, but notices when a record is another than it should be.
struct ClearSeal: Seal {
    let token = String(repeating: "t", count: 43)
    func seal(_ data: Data, id: String) throws -> String { (Data((id + "|").utf8) + data).base64EncodedString() }
    func open(_ data: String, id: String) throws -> Data {
        let start = Data((id + "|").utf8)
        guard let data = Data(base64Encoded: data), data.starts(with: start) else { throw NotSealed() }
        return Data(data.dropFirst(start.count))
    }
}

/// Works like `relay/src/index.js`.
actor FakeRelay {
    var records: [String: (rev: Int, data: String?)] = [:]
    var rev = 0
    var exists = true
    var isOnline = true
    var requests = 0

    func set(exists: Bool) { self.exists = exists }
    func set(isOnline: Bool) { self.isOnline = isOnline }
    func forget() { (records, rev) = ([:], 0) }

    func put(_ id: String, _ json: String?) {
        rev += 1
        records[id] = (rev, json.map { try! ClearSeal().seal(Data($0.utf8), id: id) })
    }

    func text(_ id: String) -> String? {
        records[id]?.data.flatMap { try? ClearSeal().open($0, id: id) }.map { String(decoding: $0, as: UTF8.self) }
    }

    func has(_ id: String, _ part: String) -> Bool { text(id)?.contains(part) == true }

    func answer(_ request: URLRequest) throws -> (Int, Data) {
        guard isOnline else { throw URLError(.notConnectedToInternet) }
        guard exists else { return (404, Data()) }
        requests += 1
        let body = try JSONSerialization.jsonObject(with: request.httpBody!) as! [String: Any]
        let since = body["since"] as! Int
        if since > rev { return (200, Data(#"{"reset":true}"#.utf8)) }
        var accepted: [String: Int] = [:]
        var refused: Set<String> = []
        for change in body["changes"] as! [[String: Any]] {
            let id = change["id"] as! String
            guard records[id]?.rev ?? 0 == change["base"] as! Int else { refused.insert(id); continue }
            rev += 1
            records[id] = (rev, change["data"] as? String)
            accepted[id] = rev
        }
        let news = records.filter { ($0.value.rev > since || refused.contains($0.key)) && accepted[$0.key] == nil }
            .sorted { $0.value.rev < $1.value.rev }
            .map { ["id": $0.key, "rev": $0.value.rev, "data": $0.value.data ?? NSNull()] as [String: Any] }
        let answer: [String: Any] = ["rev": rev, "accepted": accepted, "records": news, "more": false]
        return (200, try JSONSerialization.data(withJSONObject: answer))
    }
}

/// A phone with a folder of its own.
final class Phone {
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let store: Store
    let syncer: Syncer

    init(_ relay: FakeRelay) throws {
        store = Store(folder: folder)
        syncer = Syncer(store: store, makeSeal: { _ in ClearSeal() }, send: { try await relay.answer($0) })
        try store.change { $0.connect(Pairing(relay: URL(string: "https://relay.example")!, key: Data(count: 32))) }
    }
    deinit { try? FileManager.default.removeItem(at: folder) }

    var board: Board { try! store.load() }
}

private func list(_ id: String, _ items: String, updated: Int, from: String = "board") -> String {
    #"{"id":"\#(id)","created":5,"updated":\#(updated),"done":false,"kind":"list","items":[\#(items)],"from":"\#(from)"}"#
}

private func status(through: Int, big: String? = nil, at: Int = 1) -> String {
    #"{"at":\#(at),"next":9,"through":\#(through),"battery":43,"big":\#(big.map { "\"\($0)\"" } ?? "null"),"every":60}"#
}

@Test func sharesNotesAndShowsWhatTheBoardDoesNotHave() async throws {
    let relay = FakeRelay()
    await relay.put("7", list("7", #"{"text":"Milk","done":false},{"text":"Eggs","done":false}"#, updated: 5))
    await relay.put("status", status(through: 1, big: "7"))
    let phone = try Phone(relay), other = try Phone(relay)
    try await phone.syncer.sync()
    #expect(phone.board.big?.note.id == "7")
    #expect(phone.board.waiting == 0 && phone.board.every == 60)

    await relay.set(isOnline: false)
    let typed = try phone.store.change { board in
        board.toggle("7", item: 0)
        board.change("7") { $0.note.content = .list([$0.note.items[0], Item(text: "Tea")]) }
        let id = board.add(.typed("Back at 6:30"))
        board.makeBig(id)
        board.look(every: 15)
        return id
    }
    await #expect(throws: SyncError.offline) { try await phone.syncer.sync() }
    for _ in 0..<2 {
        #expect(phone.board.waiting == 2)
        #expect(phone.board.waitingItems("7") == [true, true] && phone.board.removedItems("7") == 1)
        #expect(phone.board.big?.note.id == typed && phone.board.every == 15)
        await relay.set(isOnline: true)
        // Sent, but the board still hasn't looked.
        try await phone.syncer.sync()
    }
    #expect(await relay.has(typed, #""from":"phone""#))
    #expect(await relay.has("wishes", typed))

    try await other.syncer.sync()
    #expect(other.board[typed]?.note.content == .typed("Back at 6:30"))
    #expect(other.board.waiting == 2 && other.board.big?.note.id == typed)
    #expect(other.board.waitingItems("7") == [true, true])

    await relay.put("status", status(through: await relay.rev, big: typed, at: Date.now.milliseconds + 1))
    try await phone.syncer.sync()
    #expect(phone.board.waiting == 0 && phone.board.waitingItems("7") == [false, false])
    #expect(phone.board.every == 60)

    // Deleted on the phone, and then there too.
    try phone.store.change { $0.delete(typed) }
    #expect(phone.board.waiting == 1)
    try await phone.syncer.sync()
    try await other.syncer.sync()
    #expect(other.board[typed] == nil && phone.board.waiting == 1)
    await relay.put("status", status(through: await relay.rev))
    try await phone.syncer.sync()
    #expect(phone.board.waiting == 0 && phone.board.all.count == 1)
}

@Test func mergesWhatBothChanged() async throws {
    let relay = FakeRelay()
    let (milk, eggs) = (#"{"text":"Milk","done":false}"#, #"{"text":"Eggs","done":false}"#)
    await relay.put("7", list("7", milk, updated: 5))
    let phone = try Phone(relay)
    try await phone.syncer.sync()
    try phone.store.change { $0.toggle("7", item: 0) }
    await relay.put("7", list("7", "\(milk),\(eggs)", updated: 6))
    try await phone.syncer.sync()
    #expect(phone.board["7"]?.note.items == [Item(text: "Milk", done: true), Item(text: "Eggs")])
    #expect(await relay.has("7", "Eggs"))
    #expect(await relay.has("7", #""from":"phone""#))

    // Changed here and deleted there: it stays.
    try phone.store.change { $0.toggle("7", item: 1) }
    await relay.put("7", nil)
    try await phone.syncer.sync()
    #expect(phone.board["7"] != nil)
    #expect(await relay.text("7") != nil)
    // Unchanged here and deleted there.
    await relay.put("7", nil)
    try await phone.syncer.sync()
    #expect(phone.board["7"] == nil && phone.board.waiting == 0)
}

@Test func drawingsArriveWhole() async throws {
    let relay = FakeRelay()
    let phone = try Phone(relay), other = try Phone(relay)
    var gray = [UInt8](repeating: 255, count: PNG.side * PNG.side)
    for i in 0..<PNG.side { gray[i * PNG.side + i] = 0 }
    let name = try phone.store.savePicture(gray: gray)
    let id = try phone.store.change { $0.add(.drawn, picture: name) }
    // Without its picture, which doesn't hold up the others.
    let broken = try phone.store.change { $0.add(.drawn, picture: "gone") }
    try await phone.syncer.sync()
    try await other.syncer.sync()
    #expect(other.board[id]?.picture == name && other.board[broken] == nil)
    let png = try other.store.pictures.load(name)
    #expect(png == PNG.encode(gray: gray) && PNG.isDrawing(png))
    if let path = ProcessInfo.processInfo.environment["SAVE_PNG"] { try png.write(to: URL(fileURLWithPath: path)) }

    let old = try other.store.savePicture(gray: [UInt8](repeating: 255, count: PNG.side * PNG.side))
    other.store.pictures.keep(other.board.pictureNames)
    #expect(throws: Never.self) { try other.store.pictures.load(old) }
    other.store.pictures.keep(other.board.pictureNames, now: .now + 7200)
    #expect(throws: (any Error).self) { try other.store.pictures.load(old) }
    #expect(throws: Never.self) { try other.store.pictures.load(name) }
}

@Test func survivesLosingTheBoard() async throws {
    let relay = FakeRelay()
    let phone = try Phone(relay)
    try phone.store.change { $0.add(.typed("Dentist")) }
    try await phone.syncer.sync()
    await relay.put("status", status(through: await relay.rev))
    try await phone.syncer.sync()
    #expect(phone.board.waiting == 0)
    // The relay starts over.
    await relay.forget()
    try await phone.syncer.sync()
    #expect(await relay.records.count == 1)

    await relay.set(exists: false)
    await #expect(throws: SyncError.gone) { try await phone.syncer.sync() }
    #expect(phone.board.isGone && phone.board.all.count == 1)
    await relay.put("status", status(through: await relay.rev))
    try phone.store.change { board in
        board.add(.typed("Waiting"))
        board.connect(Pairing(relay: URL(string: "https://relay.example")!, key: Data(repeating: 1, count: 32)))
    }
    #expect(!phone.board.isGone)
    #expect(phone.board.all.contains { $0.note.content == .typed("Waiting") })
    try phone.store.change { $0.disconnect() }
    #expect(phone.board.pairing == nil && phone.board.all.isEmpty)
    try await phone.syncer.sync()
}

/// Whatever they do, and in whatever order, all phones end up with the same.
@Test func phonesAgreeInTheEnd() async throws {
    var random = SystemRandomNumberGenerator()
    for _ in 0..<15 {
        let relay = FakeRelay()
        let phones = [try Phone(relay), try Phone(relay), try Phone(relay)]
        for step in 1...25 {
            let phone = phones.randomElement(using: &random)!
            let id = phone.board.all.randomElement(using: &random)?.note.id ?? ""
            try phone.store.change { board in
                switch Int.random(in: 0..<7, using: &random) {
                case 0: board.add(.list([Item(text: "Milk"), Item(text: "\(step)")]))
                case 1: board.delete(id)
                case 2: board.change(id) { $0.note.done.toggle() }
                case 3: board.change(id) { $0.note.content = .list($0.note.items.dropLast()) }
                case 4: board.change(id) { $0.note.content = .list($0.note.items + [Item(text: "\(step)")]) }
                case 5: board.makeBig(id)
                default: board.toggle(id, item: 0)
                }
            }
            if Bool.random(using: &random) { try await phone.syncer.sync() }
        }
        for phone in phones + phones { try await phone.syncer.sync() }
        #expect(phones[0].board.all == phones[1].board.all && phones[1].board.all == phones[2].board.all)
        #expect(phones.allSatisfy { !$0.board.hasChanges })
        #expect(phones[0].board.big == phones[2].board.big)
    }
}

@Test func aFullListLeavesOutCheckedItemsFirst() {
    let list = (0..<7).map { Item(text: "\($0)", done: [0, 2, 3].contains($0)) }
    #expect(list.shown(atMost: 7).map(\.index) == Array(0..<7))
    #expect(list.shown(atMost: 6).map(\.index) == [0, 1, 4, 5, 6])
    #expect(list.shown(atMost: 4).map(\.index) == [1, 4, 5])
}
