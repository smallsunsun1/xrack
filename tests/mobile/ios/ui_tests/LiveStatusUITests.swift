import XCTest

final class LiveStatusUITests: XCTestCase {
    @MainActor func testLiveStatusIsPresentInTheNativeTreeAcrossUpdates() {
        let app = XCUIApplication()
        app.launchArguments = ["--live-status"]
        app.launch()

        XCTAssertTrue(app.staticTexts["Sync pending"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.descendants(matching: .any)["Connection ready"].exists, app.debugDescription)
        app.buttons["Update sync status"].tap()
        XCTAssertTrue(app.staticTexts["Sync complete"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Update connection status"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["Connection lost"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Update regular status"].tap()
        XCTAssertTrue(app.staticTexts["Regular status updated"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Clear sync status"].tap()
        XCTAssertTrue(app.staticTexts["Sync complete"].waitForNonExistence(timeout: 5), app.debugDescription)
    }
}
