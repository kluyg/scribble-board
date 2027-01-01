import Foundation

/// Encrypts what goes to the relay. Tests without CryptoKit use a stand-in.
public protocol Seal: Sendable {
    /// Tells the relay which board is meant.
    var token: String { get }
    func seal(_ data: Data, id: String) throws -> String
    /// Fails if this wasn't made with the same key for the same record.
    func open(_ data: String, id: String) throws -> Data
}

struct NotSealed: Error {}

#if canImport(CryptoKit)
import CryptoKit

public struct BoardSeal: Seal {
    public let token: String
    private let key: SymmetricKey

    public init(_ pairing: Pairing) {
        func derive(_ info: String) -> SymmetricKey {
            HKDF<SHA256>.deriveKey(
                inputKeyMaterial: SymmetricKey(data: pairing.key), info: Data(info.utf8), outputByteCount: 32)
        }
        token = derive("scribble-board token v1").withUnsafeBytes { Data($0) }.base64URL
        key = derive("scribble-board notes v1")
    }

    public func seal(_ data: Data, id: String) throws -> String {
        try ChaChaPoly.seal(data, using: key, authenticating: Data(id.utf8)).combined.base64EncodedString()
    }

    public func open(_ data: String, id: String) throws -> Data {
        guard let data = Data(base64Encoded: data) else { throw NotSealed() }
        return try ChaChaPoly.open(.init(combined: data), using: key, authenticating: Data(id.utf8))
    }
}
#endif
