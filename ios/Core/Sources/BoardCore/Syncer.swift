import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public enum SyncError: Error, Equatable {
    /// The relay can't be reached, mostly because the phone is offline.
    case offline
    /// The board has a new code, or phones were turned off there.
    case gone
    /// The relay has no room for more.
    case full
    case relay(Int)
}

/// Trades changes with the relay.
public actor Syncer {
    /// A request to the status and the body of its answer.
    public typealias Send = @Sendable (URLRequest) async throws -> (Int, Data)

    private let store: Store
    private let makeSeal: @Sendable (Pairing) -> Seal
    private let send: Send
    private let patience: TimeInterval
    private var running: Task<Void, Error>?

    /// Each answer has to come within `patience` seconds.
    public init(
        store: Store, patience: TimeInterval = 20, makeSeal: @escaping @Sendable (Pairing) -> Seal,
        send: @escaping Send
    ) {
        self.store = store
        self.patience = patience
        self.makeSeal = makeSeal
        self.send = send
    }

    /// Until both sides have everything. Does nothing if the phone isn't connected.
    public func sync() async throws {
        // What changed meanwhile may have missed the one that is running.
        while let running { _ = await running.result }
        let task = Task { try await run() }
        running = task
        defer { running = nil }
        try await task.value
    }

    private func run() async throws {
        // Against going back and forth forever.
        for _ in 0..<50 {
            let board = try store.load()
            guard let pairing = board.pairing else { return }
            let seal = makeSeal(pairing)
            let (request, sent) = try board.request(seal: seal, pictures: store.pictures)
            var post = URLRequest(url: pairing.relay.appendingPathComponent("v1/sync"), timeoutInterval: patience)
            post.httpMethod = "POST"
            post.setValue("Bearer \(seal.token)", forHTTPHeaderField: "Authorization")
            post.setValue("application/json", forHTTPHeaderField: "Content-Type")
            post.httpBody = try JSONEncoder().encode(request)
            let status: Int, body: Data
            do {
                (status, body) = try await send(post)
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                throw SyncError.offline
            }
            switch status {
            case 200: break
            case 404:
                try store.change { if $0.pairing == pairing { $0.isGone = true } }
                throw SyncError.gone
            case 403, 413, 507: throw SyncError.full
            default: throw SyncError.relay(status)
            }
            guard let answer = try? JSONDecoder().decode(Answer.self, from: body) else {
                throw SyncError.relay(status)
            }
            let pictures = store.pictures
            let (news, left) = try store.change { board in
                let news = try board.apply(answer, to: sent, seal: seal, pictures: pictures)
                return (news, board.hasChanges)
            }
            if answer.more != true && !(left && news) { return }
        }
    }
}

#if canImport(CryptoKit)
extension Syncer {
    public init(store: Store, patience: TimeInterval = 20) {
        let settings = URLSessionConfiguration.ephemeral
        settings.urlCache = nil
        let session = URLSession(configuration: settings)
        self.init(store: store, patience: patience, makeSeal: { BoardSeal($0) }) { request in
            let (data, response) = try await session.data(for: request)
            return ((response as? HTTPURLResponse)?.statusCode ?? 0, data)
        }
    }
}
#endif
