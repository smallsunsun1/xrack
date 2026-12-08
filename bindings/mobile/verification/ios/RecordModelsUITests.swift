import XCTest

final class RecordModelsUITests: XCTestCase {
    @MainActor func testTypedModelEditsKeepTheOriginalRowState() {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.staticTexts["Typed model ready"].waitForExistence(timeout: 15), app.debugDescription)
        app.buttons["Second: 0"].tap()
        XCTAssertTrue(app.buttons["Second: 1"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Apply typed edits"].tap()
        XCTAssertTrue(app.staticTexts["Typed edits applied"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.buttons["Second updated: 1"].exists, app.debugDescription)
        XCTAssertTrue(app.buttons["Third: 0"].exists, app.debugDescription)
        app.buttons["Replace entire model"].tap()
        XCTAssertTrue(app.staticTexts["Old row key rejected"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.buttons["Fresh row: 0"].exists, app.debugDescription)
    }
}
