import Foundation

/// Everything that this phone knows about the board. What is sent and what comes back is
/// described in `protocol/README.md`.
public struct Board: Codable, Sendable {
    /// Without one, the phone isn't connected.
    public private(set) var pairing: Pairing?
    /// The relay doesn't have this board any more, so a new code is needed.
    public internal(set) var isGone = false
    public internal(set) var lastSync: Date?
    public internal(set) var status: Status?
    private var notes: [String: Version] = [:]

    /// What the relay and this phone agreed on.
    private var records: [String: Known] = [:]
    private var since = 0
    private var wishes = Wishes()
    private var sentWishes = Wishes()
    private var wishesRev = 0
    /// Goes up when what was agreed on is forgotten, so that late answers don't count.
    private var epoch = 0

    private struct Known: Codable {
        var rev: Int
        /// The note back then, unless it was deleted there.
        var base: Version?
        var fromPhone: Bool
        /// The last version that the board is known to have.
        var onBoard: Version?
    }

    public init() {}

    // MARK: What to show

    /// Open notes first, then the ones that are done, each newest first. As on the board.
    public var all: [Version] {
        notes.values.sorted {
            ($0.note.done ? 1 : 0, -$0.note.created, $0.note.id) < ($1.note.done ? 1 : 0, -$1.note.created, $1.note.id)
        }
    }

    public subscript(id: String) -> Version? { notes[id] }

    /// The note that is big on the board, or will be.
    public var big: Version? {
        let wish = wishes.bigAt > (status?.at ?? 0) ? wishes.big.flatMap { notes[$0] } : nil
        return wish ?? status?.big.flatMap { notes[$0] } ?? all.first
    }

    /// How often the board looks for notes, in minutes, or will.
    public var every: Int {
        let wish = wishes.everyAt > (status?.at ?? 0) ? wishes.every : nil
        return wish ?? status?.every ?? 30
    }

    /// What the list widget shows: the big note if that is a list, or else the newest list.
    public var mainList: Version? {
        func isOpen(_ version: Version) -> Bool {
            if case .list = version.note.content { !version.note.done } else { false }
        }
        return big.flatMap { isOpen($0) ? $0 : nil } ?? all.first(where: isOpen)
    }

    /// Whether the board doesn't have this version yet.
    public func isWaiting(_ id: String) -> Bool {
        guard let known = records[id] else { return notes[id] != nil }
        return notes[id] != known.base || known.fromPhone && known.rev > (status?.through ?? 0)
    }

    public var waiting: Int {
        Set(notes.keys).union(records.keys).filter(isWaiting).count
    }

    /// For each item of a list, whether the board doesn't have it like this yet.
    public func waitingItems(_ id: String) -> [Bool] {
        guard let note = notes[id]?.note else { return [] }
        guard isWaiting(id) else { return note.items.map { _ in false } }
        let onBoard = ItemKey.lookup(records[id]?.onBoard?.note.items ?? [])
        return ItemKey.all(note.items).map { onBoard[$0.key] != $0.done }
    }

    /// How many items the board still has that were removed here.
    public func removedItems(_ id: String) -> Int {
        guard isWaiting(id), let note = notes[id]?.note else { return 0 }
        let here = ItemKey.lookup(note.items)
        return ItemKey.all(records[id]?.onBoard?.note.items ?? []).filter { here[$0.key] == nil }.count
    }

    public var pictureNames: Set<String> {
        let known = records.values.flatMap { [$0.base?.picture, $0.onBoard?.picture] }
        return Set((known + notes.values.map(\.picture)).compactMap { $0 })
    }

    // MARK: Changes

    /// Connect to a board. What never got to the last one comes along, as it's most likely
    /// the same one with a new code.
    public mutating func connect(_ pairing: Pairing) {
        if pairing == self.pairing && !isGone { return }
        let left = self.pairing == nil ? [:] : notes.filter { isWaiting($0.key) }
        let epoch = epoch + 1
        self = Board()
        self.pairing = pairing
        self.epoch = epoch
        notes = left
    }

    public mutating func disconnect() {
        let epoch = epoch + 1
        self = Board()
        self.epoch = epoch
    }

    /// Returns its id.
    @discardableResult
    public mutating func add(_ content: Content, picture: String? = nil, now: Date = .now) -> String {
        let time = now.milliseconds
        var id: String
        repeat {
            // The board's own ids are times too.
            id = "\(time)-\(String(format: "%04x", UInt16.random(in: 0...UInt16.max)))"
        } while notes[id] != nil || records[id] != nil
        let note = Note(id: id, created: time, updated: time, content: content)
        notes[id] = Version(note: note, picture: picture)
        return id
    }

    /// Does nothing if the note is gone or stays as it was.
    public mutating func change(_ id: String, now: Date = .now, _ edit: (inout Version) -> Void) {
        guard let before = notes[id] else { return }
        var version = before
        edit(&version)
        guard version != before else { return }
        // Always later, as that is how both sides see that something changed.
        version.note.updated = max(now.milliseconds, before.note.updated + 1)
        notes[id] = version
    }

    /// Does nothing if another item is there by now.
    public mutating func toggle(_ id: String, item index: Int, text: String? = nil, now: Date = .now) {
        change(id, now: now) { version in
            var items = version.note.items
            guard items.indices.contains(index), text == nil || items[index].text == text else { return }
            items[index].done.toggle()
            version.note.content = .list(items)
        }
    }

    public mutating func delete(_ id: String) {
        notes[id] = nil
        // Nobody else ever saw it.
        if records[id] == nil && wishes.big == id { wishes.big = nil }
    }

    public mutating func makeBig(_ id: String, now: Date = .now) {
        wishes.big = id
        wishes.bigAt = max(now.milliseconds, wishes.bigAt + 1)
    }

    public mutating func look(every minutes: Int, now: Date = .now) {
        wishes.every = minutes
        wishes.everyAt = max(now.milliseconds, wishes.everyAt + 1)
    }

    // MARK: Syncing

    /// What was sent, to compare with once the answer is here.
    struct Sent {
        fileprivate var epoch: Int
        fileprivate var versions: [String: Version?] = [:]
        fileprivate var wishes: Wishes?
    }

    var hasChanges: Bool {
        wishes != sentWishes || !changedNotes.isEmpty
    }

    /// The notes that differ from what the relay has, and their revision there.
    private var changedNotes: [(id: String, rev: Int, now: Version?)] {
        let changed = notes.compactMap { id, version in
            records[id]?.base == version ? nil : (id, records[id]?.rev ?? 0, Optional(version))
        }
        let deleted = records.compactMap { id, known in
            known.base != nil && notes[id] == nil ? (id, known.rev, Version?.none) : nil
        }
        return (changed + deleted).sorted { $0.0 < $1.0 }
    }

    /// As much as should be sent at once.
    func request(seal: Seal, pictures: Pictures) throws -> (Request, Sent) {
        var sent = Sent(epoch: epoch)
        var changes: [Request.Change] = []
        var size = 0
        var fits = true
        for (id, rev, version) in changedNotes {
            if size > 1_000_000 || changes.count >= 200 {
                fits = false
                break
            }
            var data: String?
            if let version {
                var letter = Letter(note: version.note, png: nil, from: "phone")
                if let picture = version.picture {
                    // Without its picture it can't be sent, but all others can.
                    guard let png = try? pictures.load(picture) else { continue }
                    letter.png = png
                }
                data = try seal.seal(JSONEncoder().encode(letter), id: id)
            }
            size += data?.count ?? 0
            changes.append(.init(id: id, base: rev, data: data))
            sent.versions[id] = .some(version)
        }
        // Last, as they may be about a note that the board doesn't have yet.
        if fits && wishes != sentWishes {
            let data = try seal.seal(JSONEncoder().encode(wishes), id: Wishes.id)
            changes.append(.init(id: Wishes.id, base: wishesRev, data: data))
            sent.wishes = wishes
        }
        return (Request(since: since, changes: changes), sent)
    }

    /// Returns whether there was anything new in the answer.
    mutating func apply(_ answer: Answer, to sent: Sent, seal: Seal, pictures: Pictures, now: Date = .now) throws -> Bool {
        guard sent.epoch == epoch else { return false }
        if answer.reset == true {
            (since, wishesRev, sentWishes, records, status) = (0, 0, Wishes(), [:], nil)
            epoch += 1
            return true
        }
        for (id, rev) in answer.accepted ?? [:] {
            if id == Wishes.id, let wishes = sent.wishes {
                if rev > wishesRev { (wishesRev, sentWishes) = (rev, wishes) }
            } else if let version = sent.versions[id], rev > records[id]?.rev ?? 0 {
                records[id] = Known(rev: rev, base: version, fromPhone: true, onBoard: records[id]?.onBoard)
            }
        }
        var news = answer.accepted?.isEmpty == false
        for record in answer.records ?? [] {
            let known = record.id == Wishes.id ? wishesRev : records[record.id]?.rev ?? 0
            if record.rev <= known { continue }
            // One that can't be read shouldn't keep all others from arriving.
            let data: Data?
            do { data = try record.data.map { try seal.open($0, id: record.id) } } catch { continue }
            news = true
            switch record.id {
            case Status.id:
                if let data, let status = try? JSONDecoder().decode(Status.self, from: data) {
                    self.status = status
                }
            case Wishes.id:
                let there = data.flatMap { try? JSONDecoder().decode(Wishes.self, from: $0) } ?? Wishes()
                wishes = wishes.merged(with: there)
                (wishesRev, sentWishes) = (record.rev, there)
            default:
                try receive(record.id, rev: record.rev, data: data, pictures: pictures)
            }
        }
        since = max(since, answer.rev ?? since)
        let through = status?.through ?? 0
        for (id, known) in records where known.rev <= through || !known.fromPhone {
            records[id]?.onBoard = known.base
            // It's deleted everywhere.
            if known.base == nil && notes[id] == nil { records[id] = nil }
        }
        lastSync = now
        isGone = false
        return news
    }

    #if DEBUG
    mutating func place(_ version: Version, rev: Int, fromPhone: Bool) {
        let id = version.note.id
        notes[id] = version
        records[id] = Known(rev: rev, base: version, fromPhone: fromPhone, onBoard: fromPhone ? nil : version)
    }
    #endif

    private mutating func receive(_ id: String, rev: Int, data: Data?, pictures: Pictures) throws {
        let here = notes[id]
        let base = records[id]?.base
        let onBoard = records[id]?.onBoard
        guard let data else {
            // Deleted there, and here too unless it was changed.
            if here == base { notes[id] = nil }
            records[id] = Known(rev: rev, base: nil, fromPhone: false, onBoard: nil)
            return
        }
        guard let letter = try? JSONDecoder().decode(Letter.self, from: data), letter.note.id == id else { return }
        var there = Version(note: letter.note)
        if case .drawn = letter.note.content {
            guard let png = letter.png, PNG.isDrawing(png) else { return }
            there.picture = try pictures.save(png)
        }
        records[id] = Known(rev: rev, base: there, fromPhone: letter.from == "phone", onBoard: onBoard)
        // Otherwise it's unchanged here, or deleted here, but changed there since.
        if let here, here != base {
            notes[id] = merge(base: base, here: here, there: there)
        } else {
            notes[id] = there
        }
    }
}

/// How the board is doing, in its own words.
public struct Status: Codable, Hashable, Sendable {
    static let id = "status"
    public var at: Int
    public var next: Int
    public var through: Int
    public var battery: Int?
    public var big: String?
    public var every: Int
}

/// What the phones ask of the board, other than through notes.
struct Wishes: Codable, Hashable, Sendable {
    static let id = "wishes"
    var big: String?
    var bigAt = 0
    var every: Int?
    var everyAt = 0

    private enum CodingKeys: String, CodingKey {
        case big, bigAt = "big_at", every, everyAt = "every_at"
    }

    init() {}

    init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        big = try fields.decodeIfPresent(String.self, forKey: .big)
        bigAt = try fields.decodeIfPresent(Int.self, forKey: .bigAt) ?? 0
        every = try fields.decodeIfPresent(Int.self, forKey: .every)
        everyAt = try fields.decodeIfPresent(Int.self, forKey: .everyAt) ?? 0
    }

    /// The later of each.
    func merged(with there: Wishes) -> Wishes {
        var result = there
        if bigAt > there.bigAt { (result.big, result.bigAt) = (big, bigAt) }
        if everyAt > there.everyAt { (result.every, result.everyAt) = (every, everyAt) }
        return result
    }
}

/// A note as it is sent, or as it came.
private struct Letter: Codable {
    var note: Note
    var png: Data?
    var from: String?

    private enum Field: String, CodingKey { case png, from }

    init(note: Note, png: Data?, from: String?) {
        (self.note, self.png, self.from) = (note, png, from)
    }

    init(from decoder: Decoder) throws {
        note = try Note(from: decoder)
        let fields = try decoder.container(keyedBy: Field.self)
        png = try fields.decodeIfPresent(Data.self, forKey: .png)
        from = try fields.decodeIfPresent(String.self, forKey: .from)
    }

    func encode(to encoder: Encoder) throws {
        try note.encode(to: encoder)
        var fields = encoder.container(keyedBy: Field.self)
        try fields.encodeIfPresent(png, forKey: .png)
        try fields.encodeIfPresent(from, forKey: .from)
    }
}

struct Request: Encodable {
    struct Change: Encodable {
        var id: String
        var base: Int
        var data: String?

        private enum CodingKeys: CodingKey { case id, base, data }

        /// With `null` for a deleted note, which the relay wants to see.
        func encode(to encoder: Encoder) throws {
            var fields = encoder.container(keyedBy: CodingKeys.self)
            try fields.encode(id, forKey: .id)
            try fields.encode(base, forKey: .base)
            try fields.encode(data, forKey: .data)
        }
    }

    var since: Int
    var changes: [Change]
}

struct Answer: Decodable {
    struct Record: Decodable {
        var id: String
        var rev: Int
        var data: String?
    }

    var rev: Int?
    var accepted: [String: Int]?
    var records: [Record]?
    var more: Bool?
    var reset: Bool?
}
