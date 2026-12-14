import XCTest

final class FileDropUITests: XCTestCase {
    @MainActor
    func testUIKitDragsPreparedCopiesFromTheNamedRegion() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--file-drag"]
        app.launch()
        defer { app.terminate() }
        let source = app.buttons["Drag two documents"]
        let target = app.staticTexts["Drop text files"]
        XCTAssertTrue(source.waitForExistence(timeout: 20), app.debugDescription)
        XCTAssertTrue(target.waitForExistence(timeout: 5), app.debugDescription)
        source.press(forDuration: 1, thenDragTo: target)
        XCTAssertTrue(app.staticTexts["Batches: 1"].waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["巡检.TXT: first | next.md: second"].exists, app.debugDescription)
    }

    @MainActor
    func testSwiftUIRemountsTheFileDragSourceWithTheSameComponent() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--swiftui-file-drag"]
        app.launch()
        defer { app.terminate() }
        let source = app.buttons["Drag two documents"]
        let target = app.staticTexts["Drop text files"]
        let toggle = app.buttons["Toggle file drag view"]
        for batch in 1...2 {
            XCTAssertTrue(source.waitForExistence(timeout: 20), app.debugDescription)
            XCTAssertTrue(target.waitForExistence(timeout: 5), app.debugDescription)
            source.press(forDuration: 1, thenDragTo: target)
            XCTAssertTrue(app.staticTexts["Batches: \(batch)"].waitForExistence(timeout: 8), app.debugDescription)
            XCTAssertTrue(app.staticTexts["巡检.TXT: first | next.md: second"].exists, app.debugDescription)
            if batch == 1 {
                toggle.tap()
                XCTAssertTrue(source.waitForNonExistence(timeout: 5), app.debugDescription)
                toggle.tap()
            }
        }
    }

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
