import BoardCore
import SwiftUI

struct BoardScreen: View {
    private enum Page: Hashable {
        /// A new one without an id.
        case list(String?)
        case settings
    }

    private enum Writing: Identifiable {
        case text(Version?), drawing(Version?)

        var id: String {
            switch self {
            case .text(let note): "text \(note?.note.id ?? "")"
            case .drawing(let note): "drawing \(note?.note.id ?? "")"
            }
        }
    }

    @Environment(Model.self) private var model
    @State private var path: [Page] = []
    @State private var writing: Writing?
    @State private var scans = false

    private var board: Board { model.board }

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(spacing: 14) {
                    header
                    if board.isGone { goneNotice }
                    if let big = board.big {
                        BigCard(version: big) { open(big) }
                        LazyVGrid(columns: [GridItem(spacing: 12), GridItem()], spacing: 12) {
                            ForEach(board.all.filter { $0.note.id != big.note.id }, id: \.note.id) { version in
                                SmallCard(version: version) { open(version) }
                            }
                        }
                    } else if board.lastSync != nil {
                        Text("Nothing on the board yet.").explanation().padding(.top, 40)
                    }
                }
                .padding(.horizontal, 16).padding(.bottom, 16)
            }
            .refreshable { await model.sync() }
            .header { Color.clear.frame(height: 0) }
            .safeAreaInset(edge: .bottom) {
                HStack(spacing: 10) {
                    Button("Draw") { writing = .drawing(nil) }
                    Button("Type") { writing = .text(nil) }
                    Button("List") { path.append(.list(nil)) }
                }
                .buttonStyle(PlainButton())
                .padding(.horizontal, 16).padding(.vertical, 10).background(Color.paper)
            }
            .page()
            .navigationDestination(for: Page.self) { page in
                switch page {
                case .list(let id): ListScreen(id: id)
                case .settings: SettingsScreen()
                }
            }
        }
        .fullScreenCover(item: $writing) { writing in
            switch writing {
            case .text(let note): TypeScreen(version: note)
            case .drawing(let note): DrawScreen(version: note)
            }
        }
        .fullScreenCover(isPresented: $scans) { ScanScreen(canCancel: true) }
        .onChange(of: model.place, initial: true) {
            guard let place = model.place else { return }
            model.place = nil
            // Never away from something that isn't saved yet.
            guard writing == nil else { return }
            switch place {
            case .draw: writing = .drawing(nil)
            case .note(let id): if let version = board[id] { open(version) }
            }
        }
    }

    private func open(_ version: Version) {
        switch version.note.content {
        case .typed: writing = .text(version)
        case .drawn: writing = .drawing(version)
        case .list: path = [.list(version.note.id)]
        }
    }

    private var header: some View {
        VStack(spacing: 2) {
            HStack {
                Text("Our board").font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { path.append(.settings) } label: {
                    Image(systemName: "slider.horizontal.3").font(.title2).frame(minWidth: 44, minHeight: 44)
                }
                .accessibilityLabel("Board settings")
            }
            (Text(board.waiting == 0 ? "" : plural(board.waiting, "note") + " waiting. ")
                .foregroundStyle(Color.waiting).bold() + Text(board.isGone ? "" : model.outlook))
                .explanation()
        }
    }

    private var goneNotice: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("This phone isn't connected any more").font(.headline)
            Text("The board has a new code, or its phones were turned off. To connect again, scan the code on the board.")
                .explanation()
            Button("Scan the code") { scans = true }.buttonStyle(MainButton())
        }
        .padding(14).card()
    }
}

/// What a note says, to fill a card.
private struct NoteContent: View {
    var version: Version
    var isBig: Bool

    var body: some View {
        switch version.note.content {
        case .typed(let text):
            Text(text).font(isBig ? .system(size: 34) : .body).minimumScaleFactor(0.5)
                .multilineTextAlignment(.leading)
        case .drawn:
            Picture(name: version.picture, points: isBig ? 300 : 150).frame(maxWidth: .infinity)
        case .list(let items):
            if items.left == 0 {
                Text(items.summary)
            } else {
                let open = items.filter { !$0.done }, most = 3
                VStack(alignment: .leading, spacing: 1) {
                    ForEach(Array(open.prefix(open.count > most ? most - 1 : most).enumerated()), id: \.offset) {
                        Text("\u{2022} \($1.text)").lineLimit(1)
                    }
                    if open.count > most { Text("and \(open.count - most + 1) more").foregroundStyle(Color.quiet) }
                }
            }
        }
    }
}

private struct DoneButton: View {
    var version: Version
    var title: String?
    @Environment(Model.self) private var model

    var body: some View {
        let id = version.note.id
        Button { model.change { $0.change(id) { $0.note.done.toggle() } } } label: {
            HStack(spacing: 8) {
                Checkbox(isOn: version.note.done, color: model.board.isWaiting(id) ? .waiting : .ink)
                if let title { Text(title).font(.subheadline) }
            }
            .padding(12).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Done")
        .accessibilityAddTraits(version.note.done ? .isSelected : [])
    }
}

private struct BigCard: View {
    var version: Version
    var open: () -> Void
    @Environment(Model.self) private var model

    var body: some View {
        let waiting = model.board.isWaiting(version.note.id)
        VStack(spacing: 0) {
            let items = version.note.items
            Button(action: open) {
                Group {
                    if items.isEmpty { NoteContent(version: version, isBig: true) } else { Color.clear }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .padding([.horizontal, .top], 14).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(version.label)
            .overlay(alignment: .topLeading) {
                if !items.isEmpty { rows(items, color: waiting ? .waiting : version.note.done ? .quiet : nil) }
            }
            HStack {
                DoneButton(version: version, title: "Done")
                Spacer()
                Text(waiting ? "Waiting, then big on the board" : "Big on the board")
                    .font(.subheadline).foregroundStyle(waiting ? Color.waiting : .quiet).padding(.trailing, 14)
            }
        }
        .frame(height: 260)
        .foregroundStyle(waiting ? Color.waiting : version.note.done ? .quiet : .ink)
        .card(waiting: waiting)
        .contextMenu { NoteMenu(id: version.note.id) }
    }

    /// As on the board, what is checked stays. The boxes can be tapped, and the rest opens the
    /// list.
    private func rows(_ items: [Item], color: Color?) -> some View {
        let shown = items.shown(atMost: 6)
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(shown, id: \.index) { index, item in
                HStack(spacing: 0) {
                    Button { model.change { $0.toggle(version.note.id, item: index, text: item.text) } } label: {
                        Checkbox(isOn: item.done, color: color ?? .ink)
                            .padding(.leading, 14).padding(.trailing, 12).frame(height: 32).contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(item.text)
                    .accessibilityAddTraits(item.done ? .isSelected : [])
                    Text(item.text).font(.title3).lineLimit(1)
                        .foregroundStyle(color ?? (item.done ? .quiet : .ink))
                        .padding(.trailing, 14).allowsHitTesting(false).accessibilityHidden(true)
                }
            }
            if shown.count < items.count {
                Text("and \(items.count - shown.count) more").foregroundStyle(Color.quiet)
                    .padding(.leading, 48).frame(height: 32).allowsHitTesting(false)
            }
        }
        .padding(.top, 9)
    }
}

private struct SmallCard: View {
    var version: Version
    var open: () -> Void
    @Environment(Model.self) private var model

    var body: some View {
        let waiting = model.board.isWaiting(version.note.id)
        VStack(alignment: .leading, spacing: 0) {
            Button(action: open) {
                NoteContent(version: version, isBig: false)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .padding([.horizontal, .top], 12).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(version.label)
            HStack(spacing: 0) {
                DoneButton(version: version)
                if waiting { Text("Waiting").font(.subheadline.bold()) }
            }
        }
        .frame(height: 150)
        .foregroundStyle(waiting ? Color.waiting : version.note.done ? .quiet : .ink)
        .card(waiting: waiting)
        .contextMenu { NoteMenu(id: version.note.id) }
    }
}
