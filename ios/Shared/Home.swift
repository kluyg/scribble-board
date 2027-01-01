import BoardCore
import Foundation

/// Where the app and its widgets keep the board.
enum Home {
    static let isSample: Bool = {
        #if DEBUG
        ProcessInfo.processInfo.arguments.contains("-sample")
        #else
        false
        #endif
    }()

    static let store: Store = {
        let files = FileManager.default
        if isSample {
            let folder = files.temporaryDirectory.appendingPathComponent("sample")
            try? files.removeItem(at: folder)
            return Store(folder: folder)
        }
        let group = Bundle.main.object(forInfoDictionaryKey: "AppGroup") as? String ?? ""
        let folder = files.containerURL(forSecurityApplicationGroupIdentifier: group)
        // Without the group the widgets stay empty, but the app works.
        return Store(folder: folder ?? .applicationSupportDirectory)
    }()
}

/// Links into the app, other than those that connect it to a board.
enum Place: Hashable {
    case draw
    case note(String)

    var url: URL {
        switch self {
        case .draw: URL(string: "scribbleboard://draw")!
        case .note(let id): URL(string: "scribbleboard://note/\(id)")!
        }
    }

    init?(_ url: URL) {
        switch url.host {
        case "draw": self = .draw
        case "note" where url.pathComponents.count == 2: self = .note(url.lastPathComponent)
        default: return nil
        }
    }
}
