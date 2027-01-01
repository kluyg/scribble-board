import AppIntents
import BoardCore
import SwiftUI
import WidgetKit

/// Checks an item right on the Home Screen. The widget trades changes with the relay when it
/// is drawn again after that.
struct ToggleItem: AppIntent {
    static let title: LocalizedStringResource = "Check off an item"
    static let isDiscoverable = false

    @Parameter(title: "Note") var note: String
    @Parameter(title: "Position") var index: Int
    @Parameter(title: "Item") var text: String

    init() {}

    init(note: String, index: Int, text: String) {
        (self.note, self.index, self.text) = (note, index, text)
    }

    func perform() async throws -> some IntentResult {
        try Home.store.change { $0.toggle(note, item: index, text: text) }
        return .result()
    }
}

struct BigNoteView: View {
    var board: Board
    var side: CGFloat

    var body: some View {
        Group {
            if board.pairing == nil {
                Text("Open Scribble Board to connect to your board").font(.headline)
            } else if let big = board.big {
                switch big.note.content {
                case .typed(let text):
                    Text(text).font(.system(size: side / 6, weight: .medium)).minimumScaleFactor(0.4)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                case .drawn:
                    Picture(name: big.picture, points: side)
                case .list(let items):
                    VStack(alignment: .leading, spacing: 4) {
                        Text(items.summary).font(.subheadline.bold())
                        ForEach(Array(items.filter { !$0.done }.prefix(side > 200 ? 9 : 4).enumerated()), id: \.offset) {
                            Text($1.text).lineLimit(1)
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
            } else {
                Text("The board is empty").font(.headline)
            }
        }
        .foregroundStyle(Color.ink)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(board.big?.label ?? "Scribble Board")
    }
}

struct DrawLinkView: View {
    var body: some View {
        VStack(alignment: .leading) {
            Image(systemName: "pencil").font(.system(size: 38, weight: .medium))
            Spacer()
            Text("Draw something for the board").font(.headline)
        }
        .foregroundStyle(Color.ink)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
    }
}

struct ListWidgetView: View {
    var board: Board
    var rows: Int

    var body: some View {
        if let list = board.mainList {
            VStack(alignment: .leading, spacing: 6) {
                Link(destination: Place.note(list.note.id).url) {
                    HStack {
                        Text(list.note.items.summary)
                        Spacer()
                        Text("Add")
                    }
                    .font(.subheadline.bold()).frame(minHeight: 28).contentShape(.rect)
                }
                LazyVGrid(columns: [GridItem(spacing: 14), GridItem()], spacing: 6) {
                    ForEach(shown(list.note.items), id: \.index) { index, item in
                        Button(intent: ToggleItem(note: list.note.id, index: index, text: item.text)) {
                            HStack(spacing: 10) {
                                Checkbox(isOn: item.done)
                                Text(item.text).lineLimit(1).foregroundStyle(item.done ? Color.quiet : .ink)
                                Spacer(minLength: 0)
                            }
                            .frame(minHeight: 36).contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(item.text)
                        .accessibilityAddTraits(item.done ? .isSelected : [])
                    }
                }
                Spacer(minLength: 0)
            }
            .foregroundStyle(Color.ink)
        } else {
            Text(board.pairing == nil ? "Open Scribble Board to connect to your board" : "No list on the board")
                .font(.headline).foregroundStyle(Color.ink)
        }
    }

    /// What is left first, and then what fits of the others.
    private func shown(_ items: [Item]) -> [(index: Int, item: Item)] {
        let all = items.enumerated().map { (index: $0.offset, item: $0.element) }
        return Array((all.filter { !$0.item.done } + all.filter(\.item.done)).prefix(rows * 2))
    }
}
