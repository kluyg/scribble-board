import BoardCore
import SwiftUI

@main
struct ScribbleBoardApp: App {
    @State private var model = Model()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            Group {
                if model.board.pairing == nil {
                    ScanScreen()
                } else {
                    BoardScreen()
                }
            }
            .environment(model)
            .tint(.ink)
            .foregroundStyle(Color.ink)
            .preferredColorScheme(model.board.pairing == nil ? .dark : .light)
            .onOpenURL { model.open($0) }
            .confirmationDialog(
                "Connect to this board?", isPresented: isShown(\.offered), titleVisibility: .visible,
                presenting: model.offered
            ) { pairing in
                Button("Connect") { model.connect(pairing) }
                Button("Cancel", role: .cancel) { model.offered = nil }
            } message: { pairing in
                Text("Its notes come through \(pairing.relay.host ?? ""). Only connect to a board that you know.")
            }
            .alert("That didn't work", isPresented: isShown(\.problem)) {
                Button("OK") { model.problem = nil }
            } message: {
                Text(model.problem ?? "")
            }
            #if DEBUG
            .overlay {
                if ProcessInfo.processInfo.arguments.contains("-widgets") { WidgetSamples().environment(model) }
            }
            #endif
            .task(id: phase) {
                guard phase == .active else { return }
                model.reload()
                // The widgets and other phones change things too.
                while !Task.isCancelled {
                    await model.sync()
                    try? await Task.sleep(for: .seconds(20))
                }
            }
        }
    }

    private func isShown<T>(_ path: ReferenceWritableKeyPath<Model, T?>) -> Binding<Bool> {
        Binding { model[keyPath: path] != nil } set: { if !$0 { model[keyPath: path] = nil } }
    }
}
