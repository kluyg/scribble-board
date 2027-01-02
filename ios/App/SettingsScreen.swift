import BoardCore
import SwiftUI

struct SettingsScreen: View {
    /// How often, and the days that a full charge lasts then. Estimates: see README.md.
    private static let rates: [(minutes: Int, name: String, days: Int)] = [
        (15, "Every 15 minutes", 17), (30, "Every 30 minutes", 20),
        (60, "Every hour", 23), (240, "Every 4 hours", 25),
    ]

    @Environment(Model.self) private var model
    @State private var asks = false

    private var board: Board { model.board }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("Board settings").font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                Text(health).explanation()
                VStack(alignment: .leading, spacing: 0) {
                    Text("How often it looks for notes").font(.headline)
                    Text("Between 5:00 and 23:00, and whenever someone wakes the board.")
                        .explanation().padding(.vertical, 6)
                    ForEach(Self.rates, id: \.minutes) { rate in
                        Divider()
                        Button { model.change { $0.look(every: rate.minutes) } } label: {
                            HStack(spacing: 12) {
                                Circle().strokeBorder(Color.ink, lineWidth: board.every == rate.minutes ? 8 : 1.5)
                                    .frame(width: 24, height: 24)
                                Text(rate.name)
                                Spacer()
                                Text("\(rate.days) days").font(.subheadline).foregroundStyle(Color.quiet)
                            }
                            .frame(minHeight: 56).contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(board.every == rate.minutes ? .isSelected : [])
                    }
                }
                .padding([.horizontal, .top], 14).card()
                Text("Days are estimates for a full charge. The board follows a change the next time it looks.")
                    .explanation()
                VStack(alignment: .leading, spacing: 4) {
                    Text("Add another phone").font(.headline)
                    Text("On the board, open Settings and tap Phones. Then scan its code with this app on the other phone. No account needed.")
                        .explanation()
                }
                .padding(14).card()
                Button("Disconnect this phone") { asks = true }
                    .buttonStyle(PlainButton()).padding(.top, 10)
                    .confirmationDialog("Disconnect this phone?", isPresented: $asks, titleVisibility: .visible) {
                        Button("Disconnect", role: .destructive) { model.change { $0.disconnect() } }
                    } message: {
                        Text(
                            board.waiting == 0
                                ? "The notes stay on the board."
                                : "\(plural(board.waiting, "note")) may not be on the board yet, and could be lost.")
                    }
            }
            .padding(.horizontal, 16).padding(.bottom, 16)
        }
        .header { Back().frame(maxWidth: .infinity, alignment: .leading) }
        .page()
    }

    private var health: String {
        guard let status = board.status else { return "The board hasn't been online yet." }
        let seen = "Last online \(Date(milliseconds: status.at).short)."
        guard let battery = status.battery else { return seen }
        let days = Self.rates.first { $0.minutes == board.every }?.days ?? 20
        return "Battery \(battery)%, about \(plural(days * battery / 100, "day")) left. \(seen)"
    }
}
