import BoardCore
import SwiftUI

extension View {
    func card(waiting: Bool = false) -> some View {
        let shape = RoundedRectangle(cornerRadius: 12)
        return background(.white, in: shape)
            .overlay {
                shape.strokeBorder(
                    waiting ? Color.waiting : .ink, style: StrokeStyle(lineWidth: waiting ? 2 : 1.5, dash: waiting ? [6, 4] : []))
            }
            .contentShape(shape)
    }

    func explanation() -> some View {
        font(.subheadline).foregroundStyle(Color.quiet).frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The same page under every screen.
    func page() -> some View {
        background(Color.paper.ignoresSafeArea()).toolbar(.hidden, for: .navigationBar)
    }
}

/// White with a black edge.
struct PlainButton: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline)
            .frame(maxWidth: .infinity, minHeight: 50)
            .card()
            .opacity(!isEnabled ? 0.4 : configuration.isPressed ? 0.6 : 1)
    }
}

/// The one thing to do on a screen.
struct MainButton: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.callout.weight(.semibold)).foregroundStyle(.white)
            .padding(.horizontal, 18).frame(minHeight: 44)
            .background(Color.ink, in: .capsule)
            .opacity(!isEnabled ? 0.4 : configuration.isPressed ? 0.6 : 1)
    }
}

struct Back: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Button { dismiss() } label: {
            Label("Board", systemImage: "chevron.left").fontWeight(.medium).frame(minHeight: 44).contentShape(.rect)
        }
    }
}

/// Above the keyboard, which would cover the buttons at the bottom for good otherwise.
struct HideKeyboard: ToolbarContent {
    var isWriting: FocusState<Bool>.Binding

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .keyboard) {
            Spacer()
            Button { isWriting.wrappedValue = false } label: { Image(systemName: "keyboard.chevron.compact.down") }
                .accessibilityLabel("Hide keyboard")
        }
    }
}

/// What can be done with any note that exists already.
struct NoteMenu: View {
    var id: String
    /// After the note is gone.
    var onDelete: () -> Void = {}
    @Environment(Model.self) private var model

    var body: some View {
        if model.board.big?.note.id != id {
            Button("Make it the big note", systemImage: "arrow.up.left.and.arrow.down.right") {
                model.change { $0.makeBig(id) }
            }
        }
        Button("Delete", systemImage: "trash", role: .destructive) {
            model.change { $0.delete(id) }
            onDelete()
        }
    }
}

struct BigToggle: View {
    @Binding var isOn: Bool

    var body: some View {
        Toggle("Make it the big note", isOn: $isOn)
            .padding(.horizontal, 14).frame(minHeight: 56).card()
    }
}

/// Above a page to write on.
struct WritingHeader: View {
    var id: String?
    var canSave: Bool
    /// Whether leaving would lose something.
    var isChanged: Bool
    var save: () -> Bool
    @Environment(\.dismiss) private var dismiss
    @State private var asks = false

    var body: some View {
        HStack(spacing: 16) {
            Button("Cancel") {
                if isChanged { asks = true } else { dismiss() }
            }
            .frame(minHeight: 44)
            .confirmationDialog("Leave without saving?", isPresented: $asks, titleVisibility: .visible) {
                Button("Discard changes", role: .destructive) { dismiss() }
                Button("Keep writing", role: .cancel) {}
            }
            Spacer()
            if let id {
                Menu { NoteMenu(id: id) { dismiss() } } label: {
                    Image(systemName: "ellipsis.circle").font(.title2).frame(minWidth: 44, minHeight: 44)
                }
                .accessibilityLabel("More")
            }
            Button(id == nil ? "Put on board" : "Save") {
                if save() { dismiss() }
            }
            .buttonStyle(MainButton()).disabled(!canSave)
        }
    }
}
