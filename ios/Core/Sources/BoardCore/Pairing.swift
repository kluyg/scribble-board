import Foundation

/// What the code on the board says.
public struct Pairing: Codable, Hashable, Sendable {
    public var relay: URL
    /// 32 bytes. Whoever has them can read and change the notes.
    public var key: Data

    /// `nil` if this isn't the code of a board.
    public init?(link: String) {
        guard let link = URLComponents(string: link.trimmingCharacters(in: .whitespacesAndNewlines)),
            link.scheme?.lowercased() == "scribbleboard", link.host?.lowercased() == "join"
        else { return nil }
        func value(_ name: String) -> String? {
            link.queryItems?.first { $0.name == name }?.value
        }
        guard let relay = value("relay").flatMap(URL.init(string:)),
            relay.scheme == "https", relay.host?.isEmpty == false, relay.user == nil,
            let key = value("key").flatMap(Data.init(base64URL:)), key.count == 32
        else { return nil }
        self.init(relay: relay, key: key)
    }

    public init(relay: URL, key: Data) {
        self.relay = relay
        self.key = key
    }
}

extension Data {
    init?(base64URL text: String) {
        let text = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        self.init(base64Encoded: text + String(repeating: "=", count: (4 - text.count % 4) % 4))
    }

    var base64URL: String {
        base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }
}
