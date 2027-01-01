import BoardCore
import SwiftUI

/// Everything here is saved right away.
struct ListScreen: View {
    /// Without one, the first item makes a new list.
    @State var id: String?
    @State private var draft = ""
    @FocusState private var isAdding: Bool
    @Environment(Model.self) private var model
    @Environment(\.dismiss) private var dismiss

    private var items: [Item] { id.flatMap { model.board[$0]?.note.items } ?? [] }

    var body: some View {
        let waits = id.map(model.board.waitingItems) ?? []
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Back()
                    Spacer()
                    if isAdding {
                        // The keyboard covers the buttons at the bottom.
                        Button("Done") { isAdding = false }.fontWeight(.semibold).frame(minWidth: 44, minHeight: 44)
                    } else if let id {
                        Menu { NoteMenu(id: id) { dismiss() } } label: {
                            Image(systemName: "ellipsis.circle").font(.title2).frame(minWidth: 44, minHeight: 44)
                        }
                        .accessibilityLabel("More")
                    }
                }
                Text(id == nil ? "New list" : items.summary).font(.largeTitle.bold())
                    .accessibilityAddTraits(.isHeader)
                Text(news(waits)).explanation()
                VStack(spacing: 0) {
                    ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                        row(index, item, waits: waits.indices.contains(index) && waits[index])
                        Divider()
                    }
                    HStack {
                        TextField("Add an item", text: $draft)
                            .font(.title3).focused($isAdding).submitLabel(.done).frame(minHeight: 56)
                            .onSubmit {
                                add()
                                isAdding = true
                            }
                        Button("Add", action: add).buttonStyle(MainButton())
                            .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
                .padding(.horizontal, 14).card()
            }
            .padding(.horizontal, 16).padding(.bottom, 16)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            if let id, !isAdding {
                HStack(spacing: 10) {
                    Button("Clear checked") {
                        model.change { $0.change(id) { $0.note.content = .list($0.note.items.filter { !$0.done }) } }
                    }
                    .disabled(!items.contains(where: \.done))
                    Button(model.board[id]?.note.done == true ? "Not done yet" : "List is done") {
                        model.change { $0.change(id) { $0.note.done.toggle() } }
                        dismiss()
                    }
                }
                .buttonStyle(PlainButton())
                .padding(.horizontal, 16).padding(.vertical, 10).background(Color.paper)
            }
        }
        .page()
        .onAppear { if id == nil { isAdding = true } }
        .onChange(of: id.map { model.board[$0] == nil }) { _, isGone in
            // Deleted on the board or another phone.
            if isGone == true { dismiss() }
        }
    }

    private func row(_ index: Int, _ item: Item, waits: Bool) -> some View {
        Button {
            guard let id else { return }
            model.change { $0.toggle(id, item: index, text: item.text) }
        } label: {
            HStack(spacing: 14) {
                Checkbox(isOn: item.done, color: waits ? .waiting : .ink, size: 26)
                Text(item.text).font(.title3).multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .foregroundStyle(waits ? Color.waiting : item.done ? .quiet : .ink)
            .frame(minHeight: 54).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(item.done ? .isSelected : [])
        .contextMenu {
            Button("Remove", systemImage: "trash", role: .destructive) {
                guard let id else { return }
                model.change {
                    $0.change(id) {
                        var items = $0.note.items
                        guard items.indices.contains(index), items[index].text == item.text else { return }
                        items.remove(at: index)
                        $0.note.content = .list(items)
                    }
                }
            }
        }
    }

    private func news(_ waits: [Bool]) -> String {
        guard let id else { return "It goes on the board with its first item." }
        let count = waits.filter { $0 }.count + model.board.removedItems(id)
        if count > 0 { return plural(count, "change") + " waiting, in blue. \(model.outlook)" }
        return model.board.isWaiting(id) ? "Waiting. \(model.outlook)" : "Same as on the board."
    }

    private func add() {
        // The board can't show more than one line in an item.
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        var new: String?
        let isSaved = model.change { board in
            if let id {
                board.change(id) { $0.note.content = .list($0.note.items + [Item(text: text)]) }
            } else {
                new = board.add(.list([Item(text: text)]))
            }
        }
        guard isSaved else { return }
        draft = ""
        if let new { id = new }
    }
}
