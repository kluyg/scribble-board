import Foundation

/// A line of a list.
public struct Item: Codable, Hashable, Sendable {
    public var text: String
    public var done: Bool

    public init(text: String, done: Bool = false) {
        self.text = text
        self.done = done
    }
}

extension [Item] {
    /// What to show where no more than this many rows fit, in the order of the list. With more
    /// items than that, one row stays free to say so, and checked ones are left out first.
    public func shown(atMost rows: Int) -> [(index: Int, item: Item)] {
        let all = enumerated().map { (index: $0.offset, item: $0.element) }
        guard count > rows else { return all }
        let chosen = (all.filter { !$0.item.done } + all.filter(\.item.done)).prefix(rows - 1)
        return chosen.sorted { $0.index < $1.index }
    }
}

public enum Content: Hashable, Sendable {
    case typed(String)
    /// Its picture is next to it. See `Version`.
    case drawn
    /// Can be empty once everything on it was checked and cleared.
    case list([Item])
}

/// A note, in JSON the same as on the board. See `protocol/README.md`.
public struct Note: Hashable, Sendable, Identifiable {
    public var id: String
    /// Milliseconds since 1970.
    public var created: Int
    public var updated: Int
    public var done: Bool
    public var content: Content

    public init(id: String, created: Int, updated: Int, done: Bool = false, content: Content) {
        self.id = id
        self.created = created
        self.updated = updated
        self.done = done
        self.content = content
    }

    public var items: [Item] {
        if case .list(let items) = content { items } else { [] }
    }
}

extension Note: Codable {
    private enum Field: String, CodingKey {
        case id, created, updated, done, kind, text, items
    }

    private enum Kind: String, Codable {
        case typed, drawn, list
    }

    public init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: Field.self)
        id = try fields.decode(String.self, forKey: .id)
        created = try fields.decode(Int.self, forKey: .created)
        updated = try fields.decode(Int.self, forKey: .updated)
        done = try fields.decode(Bool.self, forKey: .done)
        content = switch try fields.decode(Kind.self, forKey: .kind) {
        case .typed: .typed(try fields.decode(String.self, forKey: .text))
        case .drawn: .drawn
        case .list: .list(try fields.decode([Item].self, forKey: .items))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var fields = encoder.container(keyedBy: Field.self)
        try fields.encode(id, forKey: .id)
        try fields.encode(created, forKey: .created)
        try fields.encode(updated, forKey: .updated)
        try fields.encode(done, forKey: .done)
        switch content {
        case .typed(let text):
            try fields.encode(Kind.typed, forKey: .kind)
            try fields.encode(text, forKey: .text)
        case .drawn:
            try fields.encode(Kind.drawn, forKey: .kind)
        case .list(let items):
            try fields.encode(Kind.list, forKey: .kind)
            try fields.encode(items, forKey: .items)
        }
    }
}

/// A note as it is or was, with the name of its picture, which changes with the picture.
public struct Version: Codable, Hashable, Sendable {
    public var note: Note
    public var picture: String?

    public init(note: Note, picture: String? = nil) {
        self.note = note
        self.picture = picture
    }
}

extension Date {
    /// As in the notes.
    public var milliseconds: Int { Int((timeIntervalSince1970 * 1000).rounded()) }

    public init(milliseconds: Int) {
        self.init(timeIntervalSince1970: Double(milliseconds) / 1000)
    }
}
