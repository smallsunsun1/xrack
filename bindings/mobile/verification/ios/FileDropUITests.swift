import XCTest

final class FileDropUITests: XCTestCase {
    @MainActor
    func testUIKitCopiesOrderedFilesAndRejectsStaleOrMismatchedTargets() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--file-drop"]
        app.launch()
        let empty = app.staticTexts["Batches: 0"]
        XCTAssertTrue(empty.waitForExistence(timeout: 20), app.debugDescription)
        app.buttons["Drop mixed batch"].tap()
        XCTAssertTrue(app.staticTexts["Native drop rejected"].waitForExistence(timeout: 5))
        XCTAssertTrue(empty.exists)
        app.buttons["Disable target during copy"].tap()
        XCTAssertTrue(app.staticTexts["Native copy requested"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["Batches: 1"].waitForExistence(timeout: 2))
        app.buttons["Drop two documents"].tap()
        XCTAssertTrue(app.staticTexts["Batches: 1"].waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["巡检.TXT: first | next.md: second"].exists, app.debugDescription)
    }
}
