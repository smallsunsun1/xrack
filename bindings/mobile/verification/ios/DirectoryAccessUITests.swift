import XCTest

final class DirectoryAccessUITests: XCTestCase {
    @MainActor
    func testRememberRestoreSaveAndReadNestedFiles() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        defer { app.terminate() }
        let remember = app.buttons["Remember writable folder"]
        XCTAssertTrue(remember.waitForExistence(timeout: 15), app.debugDescription)
        if app.buttons["Forget folder"].isEnabled { app.buttons["Forget folder"].tap() }

        remember.tap()
        let onDevice = app.descendants(matching: .any).matching(NSPredicate(
            format: "label IN %@", ["On My iPhone", "On My iPad", "我的 iPhone", "我的 iPad"]
        )).firstMatch
        let browse = app.buttons["Browse"].firstMatch
        for _ in 0..<4 {
            if onDevice.exists { break }
            if browse.waitForExistence(timeout: 2) { browse.tap() }
        }
        XCTAssertTrue(onDevice.waitForExistence(timeout: 8), app.debugDescription)
        onDevice.tap()
        tapFolder("XRack Fixture Files", in: app)
        tapFolder("XRackFolderFixture", in: app)
        if !app.staticTexts["Folder remembered"].waitForExistence(timeout: 2) {
            let confirm = app.buttons.matching(NSPredicate(format: "label IN %@", ["Open", "Choose", "Done"])).firstMatch
            XCTAssertTrue(confirm.waitForExistence(timeout: 8), app.debugDescription)
            confirm.tap()
        }
        XCTAssertTrue(app.staticTexts["Folder remembered"].waitForExistence(timeout: 8), app.debugDescription)

        app.terminate()
        app.launch()
        app.buttons["Restore folder"].tap()
        XCTAssertTrue(app.staticTexts["Folder restored"].waitForExistence(timeout: 10), app.debugDescription)
        app.buttons["Read with 1 byte limit"].tap()
        XCTAssertTrue(app.staticTexts["The file exceeds the requested byte limit."].waitForExistence(timeout: 8))
        app.buttons["Read nested note"].tap()
        XCTAssertTrue(app.staticTexts["Field report from authorized directory"].waitForExistence(timeout: 8))
        app.buttons["Save report"].tap()
        XCTAssertTrue(app.staticTexts["Report saved"].waitForExistence(timeout: 8), app.debugDescription)
        app.terminate()
        app.launch()
        app.buttons["Restore folder"].tap()
        XCTAssertTrue(app.staticTexts["Folder restored"].waitForExistence(timeout: 10), app.debugDescription)
        app.buttons["Save report"].tap()
        XCTAssertTrue(app.staticTexts["An item with that name already exists."].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Read saved report"].tap()
        XCTAssertTrue(app.staticTexts["Saved report in authorized directory"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Forget folder"].tap()
        XCTAssertTrue(app.staticTexts["Folder forgotten"].waitForExistence(timeout: 8))
    }

    @MainActor
    private func tapFolder(_ name: String, in app: XCUIApplication) {
        let item = app.cells.matching(NSPredicate(format: "label BEGINSWITH[c] %@", name)).firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 10), app.debugDescription)
        item.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    }
}
