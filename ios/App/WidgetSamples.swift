#if DEBUG
import SwiftUI

/// The widgets in about their sizes, for pictures, as tests can't put them on the Home Screen.
struct WidgetSamples: View {
    @Environment(Model.self) private var model

    var body: some View {
        VStack(spacing: 22) {
            HStack(spacing: 22) {
                frame(160) { BigNoteView(board: model.board, side: 128) }
                frame(160) { DrawLinkView() }
            }
            frame(342) { ListWidgetView(board: model.board, rows: 2) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity).background(Color(white: 0.75))
    }

    private func frame(_ width: CGFloat, @ViewBuilder content: () -> some View) -> some View {
        content().padding(16).frame(width: width, height: 160).background(.white, in: .rect(cornerRadius: 24))
    }
}
#endif
