import XCTest

/// Uses the app like a person would, and takes a picture of each screen.
@MainActor
final class ScreenTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() async throws { continueAfterFailure = false }

    private func launch(_ arguments: String...) {
        app.launchArguments = arguments
        app.launch()
    }

    private func picture(_ name: String) {
        let picture = XCTAttachment(screenshot: app.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    private func text(_ part: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", part)).firstMatch
    }

    private func see(_ element: XCUIElement, line: UInt = #line) {
        // GitHub's Macs can be slow.
        if element.waitForExistence(timeout: 30) { return }
        let texts = app.staticTexts.allElementsBoundByIndex.map(\.label)
        let fields = app.textFields.allElementsBoundByIndex.map { "\($0.value ?? "")" }
        XCTFail("error: no \(element), only \(texts) and in fields \(fields)", line: line)
    }

    func testList() {
        launch("-sample")
        see(text("1 note waiting."))
        picture("board")
        app.buttons["List: Milk, Eggs, Bread, Oat milk, Cat food"].tap()
        see(text("4 left to get"))
        see(text("Same as on the board."))
        app.buttons["Bread"].tap()
        see(text("3 left to get"))
        let field = app.textFields["Add an item"]
        field.tap()
        field.typeText("Strawberries\n")
        see(text("2 changes waiting"))
        picture("list-adding")
        app.buttons["Done"].tap()
        app.buttons["Clear checked"].tap()
        see(text("4 left to get"))
        XCTAssertFalse(app.buttons["Eggs"].exists)
        // Strawberries, and Bread and Eggs, which are gone.
        see(text("3 changes waiting"))
        picture("list")
        app.buttons["Board"].tap()
        see(text("2 notes waiting."))

        app.buttons["List"].tap()
        see(text("New list"))
        // Before that, the screen still slides in, and what is typed can get lost.
        see(app.keyboards.firstMatch)
        see(app.buttons["Done"])
        app.textFields["Add an item"].typeText("Batteries\n")
        see(text("1 left to get"))
        app.buttons["Board"].tap()
        see(text("3 notes waiting."))
    }

    func testBigList() {
        launch("-sample")
        app.buttons["List: Milk, Eggs, Bread, Oat milk, Cat food"].tap()
        app.buttons["More"].tap()
        app.buttons["Make it the big note"].tap()
        app.buttons["Board"].tap()
        // What is checked stays visible, and the boxes work right there.
        see(app.buttons["Eggs"])
        XCTAssertTrue(app.buttons["Eggs"].isSelected)
        XCTAssertFalse(app.buttons["Bread"].isSelected)
        app.buttons["Bread"].tap()
        see(text("waiting."))
        XCTAssertTrue(app.buttons["Bread"].isSelected)
        picture("board-list")
        app.buttons["List: Milk, Eggs, Bread, Oat milk, Cat food"].tap()
        see(text("3 left to get"))
    }

    func testDraw() {
        launch("-sample")
        app.buttons["Draw"].tap()
        let area = app.otherElements["Drawing area"].firstMatch
        see(area)
        XCTAssertFalse(app.buttons["Put on board"].isEnabled)
        func line(_ points: (Double, Double)...) {
            for (a, b) in zip(points, points.dropFirst()) {
                area.coordinate(withNormalizedOffset: CGVector(dx: a.0, dy: a.1)).press(
                    forDuration: 0.05, thenDragTo: area.coordinate(withNormalizedOffset: CGVector(dx: b.0, dy: b.1)),
                    withVelocity: .fast, thenHoldForDuration: 0)
            }
        }
        line((0.2, 0.8), (0.5, 0.2), (0.8, 0.8))
        app.buttons["Marker"].tap()
        line((0.3, 0.6), (0.7, 0.6))
        app.buttons["Eraser"].tap()
        line((0.5, 0.45), (0.5, 0.75))
        picture("draw")
        app.buttons["Undo"].tap()
        app.buttons["Put on board"].tap()
        see(text("2 notes waiting."))
        see(text("Waiting, then big on the board"))
        picture("drawn")
        // Opened again, it is what was saved.
        app.buttons["Drawing"].firstMatch.tap()
        see(area)
        picture("draw-again")
        app.buttons["Cancel"].tap()
        see(text("2 notes waiting."))
    }

    func testType() {
        launch("-sample")
        app.buttons["Type"].tap()
        let note = app.textViews["Note"]
        see(note)
        note.typeText("Grandma comes on Sunday")
        picture("type")
        app.buttons["Put on board"].tap()
        see(text("2 notes waiting."))
        app.buttons["Grandma comes on Sunday"].tap()
        see(note)
        note.tap()
        note.typeText("!")
        app.buttons["Cancel"].tap()
        see(app.buttons["Discard changes"])
        app.buttons["Discard changes"].tap()
        see(app.buttons["Grandma comes on Sunday"])
        app.buttons["Grandma comes on Sunday"].tap()
        app.buttons["More"].tap()
        app.buttons["Delete"].tap()
        see(text("1 note waiting."))
        XCTAssertFalse(app.buttons["Grandma comes on Sunday"].exists)
    }

    func testSettingsAndConnecting() {
        launch("-sample")
        app.buttons["Board settings"].tap()
        see(text("Battery 43%, about 8 days left."))
        app.buttons.matching(NSPredicate(format: "label CONTAINS 'Every hour'")).firstMatch.tap()
        see(text("about 9 days left."))
        picture("settings")
        app.buttons["Disconnect this phone"].tap()
        see(app.buttons["Disconnect"])
        app.buttons["Disconnect"].tap()
        see(text("Point at the code on the board"))
        picture("scan")

        // The camera app opens the code as a link.
        let key = "B" + String(repeating: "A", count: 42)
        app.open(URL(string: "scribbleboard://join?relay=https%3A%2F%2Frelay.invalid&key=\(key)")!)
        see(text("Connect to this board?"))
        app.buttons["Connect"].tap()
        see(text("Our board"))
    }

    func testWidgets() {
        launch("-sample", "-widgets")
        see(app.buttons["Bread"])
        picture("widgets")
    }
}
