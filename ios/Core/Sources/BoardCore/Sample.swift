#if DEBUG
import Foundation

extension Board {
    /// For pictures and tests of the screens, without a relay.
    public static func sample(pictures: Pictures, heart: [UInt8], now: Date = .now) throws -> Board {
        var board = Board()
        board.connect(Pairing(relay: URL(string: "https://relay.invalid")!, key: Data(count: 32)))
        let day = 24 * 3600 * 1000
        let time = now.milliseconds
        func add(_ id: String, _ content: Content, age: Int, picture: String? = nil, fromPhone: Bool = false) {
            let note = Note(id: id, created: time - age, updated: time - age, content: content)
            board.place(Version(note: note, picture: picture), rev: fromPhone ? 2 : 1, fromPhone: fromPhone)
        }
        add("sample-heart", .drawn, age: day, picture: try pictures.save(PNG.encode(gray: heart)))
        add("sample-rice", .typed("Back at 6:30, please start the rice"), age: day / 24, fromPhone: true)
        let items = ["Milk", "Eggs", "Bread", "Oat milk", "Cat food"].map { Item(text: $0, done: $0 == "Eggs") }
        add("sample-list", .list(items), age: 2 * day)
        add("sample-dentist", .typed("Dentist\nTuesday 15:30"), age: 3 * day)
        add("sample-plants", .typed("Water the plants"), age: 4 * day)
        board.status = Status(
            at: time - 600_000, next: time + 1_200_000, through: 1, battery: 43, big: "sample-heart", every: 30)
        return board
    }
}
#endif
