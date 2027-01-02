import BoardCore
import SwiftUI

struct DrawScreen: View {
    var version: Version?
    @State private var page: Page
    @State private var tool = Tool.pen
    @State private var isBig: Bool
    @Environment(Model.self) private var model

    init(version: Version?) {
        self.version = version
        _page = State(initialValue: Page(before: Page.load(version?.picture)))
        _isBig = State(initialValue: version == nil)
    }

    var body: some View {
        let id = version?.note.id
        let isDrawn = !page.strokes.isEmpty
        VStack(spacing: 14) {
            WritingHeader(id: id, canSave: isDrawn || id != nil && isBig, isChanged: isDrawn, save: save)
            Sheet(page: page, tool: tool)
            HStack(spacing: 10) {
                button("Pen", "pencil", isOn: tool == .pen) { tool = .pen }
                button("Marker", "highlighter", isOn: tool == .marker) { tool = .marker }
                button("Eraser", "eraser", isOn: tool == .eraser) { tool = .eraser }
                button("Undo", "arrow.uturn.backward", isOn: false) { page.undo() }.disabled(!isDrawn)
            }
            if id == nil || model.board.big?.note.id != id { BigToggle(isOn: $isBig) }
            Text(model.outlook).explanation()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .page()
    }

    private func button(_ title: String, _ symbol: String, isOn: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 6) {
                Image(systemName: symbol).font(.title2).frame(height: 26)
                Text(title).font(.subheadline.weight(.semibold)).lineLimit(1).minimumScaleFactor(0.7)
            }
            .frame(maxWidth: .infinity, minHeight: 68)
            .foregroundStyle(isOn ? .white : Color.ink)
            .background(isOn ? Color.ink : .white, in: .rect(cornerRadius: 12))
            .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color.ink, lineWidth: 1.5) }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    private func save() -> Bool {
        model.change { board in
            var id = version?.note.id
            if !page.strokes.isEmpty {
                let picture = try Home.store.savePicture(gray: page.gray)
                if let old = id, board[old] != nil {
                    board.change(old) { $0.picture = picture }
                } else {
                    // New, or deleted by someone else meanwhile.
                    id = board.add(.drawn, picture: picture)
                }
            }
            if isBig, let id { board.makeBig(id) }
        }
    }
}

/// The square to draw on.
private struct Sheet: View {
    var page: Page
    var tool: Tool

    var body: some View {
        GeometryReader { space in
            let scale = space.size.width / Page.side
            ZStack {
                if let image = page.image {
                    Image(decorative: image, scale: 1).resizable().interpolation(.high)
                }
                Canvas { context, _ in
                    guard let stroke = page.current else { return }
                    context.scaleBy(x: scale, y: scale)
                    context.stroke(
                        Path(stroke.path), with: .color(stroke.tool == .eraser ? .white : .black),
                        style: StrokeStyle(lineWidth: stroke.tool.width, lineCap: .round, lineJoin: .round))
                }
            }
            .contentShape(.rect)
            .gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .onChanged { drag in
                        page.draw(to: CGPoint(x: drag.location.x / scale, y: drag.location.y / scale), with: tool)
                    }
                    .onEnded { _ in page.lift() })
        }
        .aspectRatio(1, contentMode: .fit)
        .clipShape(.rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color.ink, lineWidth: 1.5).allowsHitTesting(false) }
        .accessibilityElement()
        .accessibilityLabel("Drawing area")
        .accessibilityAddTraits(.allowsDirectInteraction)
    }
}
