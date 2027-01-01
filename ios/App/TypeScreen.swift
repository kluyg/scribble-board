import BoardCore
import SwiftUI

struct TypeScreen: View {
    var version: Version?
    @State private var text: String
    @State private var isBig: Bool
    @FocusState private var isWriting: Bool
    @Environment(Model.self) private var model

    init(version: Version?) {
        self.version = version
        if case .typed(let text) = version?.note.content { _text = State(initialValue: text) } else { _text = State(initialValue: "") }
        _isBig = State(initialValue: version == nil)
    }

    private var before: String {
        if case .typed(let text) = version?.note.content { text } else { "" }
    }

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let id = version?.note.id
        VStack(spacing: 14) {
            WritingHeader(
                id: id, canSave: !trimmed.isEmpty && (id == nil || text != before || isBig), isChanged: text != before, save: save)
            TextEditor(text: $text)
                .font(.system(size: 32)).scrollContentBackground(.hidden).focused($isWriting)
                .padding(10).frame(maxHeight: 320).card()
                .accessibilityLabel("Note")
            if id == nil || model.board.big?.note.id != id { BigToggle(isOn: $isBig) }
            Text(model.outlook).explanation()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .page()
        .toolbar { HideKeyboard(isWriting: $isWriting) }
        .onAppear { isWriting = version == nil }
    }

    private func save() -> Bool {
        model.change { board in
            var id = version?.note.id
            if let old = id, board[old] != nil {
                board.change(old) { $0.note.content = .typed(trimmed) }
            } else {
                // New, or deleted by someone else meanwhile.
                id = board.add(.typed(trimmed))
            }
            if isBig, let id { board.makeBig(id) }
        }
    }
}
