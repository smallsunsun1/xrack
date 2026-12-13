import XCTest

final class RecordModelsUITests: XCTestCase {
    @MainActor func testTypedModelEditsKeepTheOriginalRowState() {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.staticTexts["Typed model ready"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Update 1 · First"].exists, app.debugDescription)
        XCTAssertTrue(app.staticTexts["No new pins"].exists, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Stream · First · 1 saved"].waitForExistence(timeout: 10), app.debugDescription)
        let pin = app.buttons["Pin order (1)"]
        XCTAssertTrue(pin.waitForExistence(timeout: 5), app.debugDescription)
        pin.tap()
        XCTAssertTrue(app.buttons["Pinned First (2)"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Saved First"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Stream · First · 2 saved"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Typed model ready"].exists)
        app.buttons["Second: 0"].tap()
        XCTAssertTrue(app.buttons["Second: 1"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Apply typed edits"].tap()
        XCTAssertTrue(app.staticTexts["Typed edits applied"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Update 2 · Second updated"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Stream · Second updated · 2 saved"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.buttons["Second updated: 1"].exists, app.debugDescription)
        XCTAssertTrue(app.buttons["Third: 0"].exists, app.debugDescription)
        app.buttons["Replace entire model"].tap()
        XCTAssertTrue(app.staticTexts["Old row key rejected"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Update 3 · Fresh row"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Stream · Fresh row · 2 saved"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.buttons["Fresh row: 0"].exists, app.debugDescription)
        XCTAssertTrue(app.buttons["Pinned First (2)"].exists)
    }
}
