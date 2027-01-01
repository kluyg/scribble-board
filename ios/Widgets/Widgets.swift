import BoardCore
import SwiftUI
import WidgetKit

@main
struct Widgets: WidgetBundle {
    var body: some Widget {
        BigNoteWidget()
        ListWidget()
        DrawWidget()
    }
}

struct Entry: TimelineEntry {
    var date = Date.now
    var board: Board
}

struct Provider: TimelineProvider {
    /// Widgets have little time, and can show what is here.
    private static let syncer = Syncer(store: Home.store, patience: 6)

    private var now: Entry { Entry(board: (try? Home.store.load()) ?? Board()) }

    func placeholder(in context: Context) -> Entry { Entry(board: Board()) }

    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) { completion(now) }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        Task {
            try? await Self.syncer.sync()
            completion(Timeline(entries: [now], policy: .after(.now + 30 * 60)))
        }
    }
}

struct BigNoteWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "big", provider: Provider()) { entry in
            GeometryReader { space in
                BigNoteView(board: entry.board, side: min(space.size.width, space.size.height))
                    .frame(width: space.size.width, height: space.size.height)
            }
            .containerBackground(.white, for: .widget)
            .widgetURL(entry.board.big.map { Place.note($0.note.id).url })
        }
        .configurationDisplayName("Big note")
        .description("The note that is big on the board.")
        .supportedFamilies([.systemSmall, .systemLarge])
    }
}

struct ListWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "list", provider: Provider()) { entry in
            SizedList(board: entry.board).containerBackground(.white, for: .widget)
        }
        .configurationDisplayName("List")
        .description("Check things off without opening the app.")
        .supportedFamilies([.systemMedium, .systemLarge])
    }

    private struct SizedList: View {
        var board: Board
        @Environment(\.widgetFamily) private var family

        var body: some View { ListWidgetView(board: board, rows: family == .systemLarge ? 7 : 2) }
    }
}

struct DrawWidget: Widget {
    struct Always: TimelineProvider {
        func placeholder(in context: Context) -> Entry { Entry(board: Board()) }
        func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
            completion(Entry(board: Board()))
        }
        func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
            completion(Timeline(entries: [Entry(board: Board())], policy: .never))
        }
    }

    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "draw", provider: Always()) { _ in
            Sized().containerBackground(.white, for: .widget).widgetURL(Place.draw.url)
        }
        .configurationDisplayName("Draw")
        .description("Go straight to an empty page.")
        .supportedFamilies([.systemSmall, .accessoryCircular])
    }

    private struct Sized: View {
        @Environment(\.widgetFamily) private var family

        var body: some View {
            if family == .accessoryCircular {
                ZStack {
                    AccessoryWidgetBackground()
                    Image(systemName: "pencil").font(.title)
                }
                .accessibilityLabel("Draw for the board")
            } else {
                DrawLinkView()
            }
        }
    }
}
