import XCTest

final class VisualValuesUITests: XCTestCase {
    @MainActor func testTypedStyleRoundTripsThroughHostAndSavedState() {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.staticTexts["Visual values ready"].waitForExistence(timeout: 15), app.debugDescription)
        app.buttons["Apply host style"].tap()
        XCTAssertTrue(app.staticTexts["Host values applied"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Restore host style"].tap()
        XCTAssertTrue(app.staticTexts["Host values restored"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Report host style"].tap()
        XCTAssertTrue(app.staticTexts["Host callback received style"].waitForExistence(timeout: 5), app.debugDescription)
    }
}
