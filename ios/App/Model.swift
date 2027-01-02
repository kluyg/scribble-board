import BoardCore
import SwiftUI
import WidgetKit

@Observable @MainActor
final class Model {
    private(set) var board: Board
    /// What keeps the phone from trading changes, if anything.
    private(set) var trouble: SyncError?
    /// A board from a link, until someone agrees to connect to it.
    var offered: Pairing?
    var problem: String?
    /// Where a link or a widget leads, until the board's screen goes there.
    var place: Place?

    private let store = Home.store
    private let syncer = Syncer(store: Home.store)
    private var soon: Task<Void, Never>?

    init() {
        #if DEBUG
        if Home.isSample {
            _ = try? store.change { [store] in
                $0 = try Board.sample(pictures: store.pictures, heart: Page.sampleHeart())
            }
        }
        #endif
        do {
            board = try store.load()
        } catch {
            board = Board()
            problem = "The notes on this phone can't be read: \(error.localizedDescription)"
        }
        store.tidy()
    }

    func reload() {
        guard let board = try? store.load() else { return }
        self.board = board
    }

    /// Returns whether it was saved.
    @discardableResult
    func change(_ work: (inout Board) throws -> Void) -> Bool {
        do {
            board = try store.change { board in
                try work(&board)
                return board
            }
        } catch {
            problem = "This couldn't be saved: \(error.localizedDescription)"
            return false
        }
        // More may follow right away.
        soon?.cancel()
        soon = Task {
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            // A change after this starts one of its own.
            soon = nil
            await sync()
            WidgetCenter.shared.reloadAllTimelines()
        }
        return true
    }

    func sync() async {
        guard !Home.isSample, board.pairing != nil, !board.isGone else { return }
        let before = board.all
        do {
            try await syncer.sync()
            trouble = nil
        } catch {
            trouble = error as? SyncError ?? .offline
        }
        reload()
        if board.all != before { WidgetCenter.shared.reloadAllTimelines() }
    }

    func connect(_ pairing: Pairing) {
        offered = nil
        trouble = nil
        change { $0.connect(pairing) }
    }

    func open(_ url: URL) {
        if let pairing = Pairing(link: url.absoluteString) {
            // Any web page can have such a link, so this needs someone's yes.
            if pairing != board.pairing || board.isGone { offered = pairing }
        } else {
            place = Place(url)
        }
    }

    // MARK: In words

    /// When the board will have what is waiting.
    var outlook: String {
        switch trouble {
        case .offline: return "No connection. Changes stay here until there is one."
        case .full: return "The relay is full. Delete some notes."
        case .relay(let status): return "The relay has a problem (\(status)). Changes stay here until it works again."
        case .gone, nil: break
        }
        guard let status = board.status else {
            return board.lastSync == nil ? "Connecting\u{2026}" : "The board hasn't been online yet."
        }
        let next = Date(milliseconds: status.next)
        if next > .now {
            return "The board looks again at about \(next.short), or within a minute while it\u{2019}s awake."
        }
        if next > .now - 20 * 60 { return "The board is about to look." }
        return "The board was last online \(Date(milliseconds: status.at).short). It looks when someone wakes it."
    }
}

extension Date {
    /// The time, and the day if that isn't today.
    var short: String {
        let time = formatted(date: .omitted, time: .shortened)
        return Calendar.current.isDateInToday(self)
            ? time : formatted(.dateTime.weekday(.wide).day().month()) + ", " + time
    }
}

func plural(_ count: Int, _ word: String) -> String { "\(count) \(word)\(count == 1 ? "" : "s")" }
