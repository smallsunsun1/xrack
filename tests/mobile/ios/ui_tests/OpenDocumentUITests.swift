import XCTest

final class OpenDocumentUITests: XCTestCase {
    @MainActor func testSwiftSDKEditsOriginalAfterReopening() {
        verify(XCUIApplication(), file: "field-editor-swift")
    }

    @MainActor func testStandaloneEditsOriginalAfterReopening() {
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-document-editor"), file: "field-editor-aot")
    }

    @MainActor private func verify(_ app: XCUIApplication, file: String) {
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        defer { app.terminate() }
        let open = app.buttons["Open original"]
        XCTAssertTrue(open.waitForExistence(timeout: 25), app.debugDescription)
        app.buttons["Forget document"].tap()
        XCTAssertTrue(app.staticTexts["Document forgotten"].waitForExistence(timeout: 5))

        open.tap()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 8), app.debugDescription)
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Selection canceled"].waitForExistence(timeout: 8))

        open.tap()
        choose(file, in: app)
        XCTAssertTrue(app.staticTexts["Opened original"].waitForExistence(timeout: 10), app.debugDescription)
        let text = app.descendants(matching: .any)["Document text"].firstMatch
        XCTAssertTrue(text.waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertEqual(text.value as? String, "Original text from the external file provider")
        app.buttons["Clear draft"].tap()
        app.buttons["Save original"].tap()
        XCTAssertTrue(app.staticTexts["Document saved"].waitForExistence(timeout: 10), app.debugDescription)

        app.terminate()
        app.launch()
        app.buttons["Restore document"].tap()
        XCTAssertTrue(app.staticTexts["Document restored"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertEqual(text.value as? String ?? "", "")
        app.buttons["Open read-only"].tap()
        choose(file, in: app)
        XCTAssertTrue(app.staticTexts["Opened read-only"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertFalse(app.buttons["Save original"].isEnabled)
        app.buttons["Forget document"].tap()
        XCTAssertTrue(app.staticTexts["Document forgotten"].waitForExistence(timeout: 8))
        app.buttons["Restore document"].tap()
        XCTAssertTrue(app.staticTexts["No saved document"].waitForExistence(timeout: 8))
    }

    @MainActor private func choose(_ file: String, in app: XCUIApplication) {
        let item = app.cells.matching(NSPredicate(format: "label BEGINSWITH[c] %@", file)).firstMatch
        if !item.waitForExistence(timeout: 2) {
            let local = app.descendants(matching: .any).matching(
                NSPredicate(format: "label IN %@", ["On My iPhone", "On My iPad"])
            ).firstMatch
            let browse = app.buttons["Browse"].firstMatch
            for _ in 0..<4 {
                if local.exists { break }
                if browse.waitForExistence(timeout: 2) { browse.tap() }
            }
            XCTAssertTrue(local.waitForExistence(timeout: 8), app.debugDescription)
            local.tap()
            tapCell("XRack Fixture Files", in: app)
            tapCell("XRackFolderFixture", in: app)
        }
        tapCell(file, in: app)
    }

    @MainActor private func tapCell(_ prefix: String, in app: XCUIApplication) {
        let cell = app.cells.matching(NSPredicate(format: "label BEGINSWITH[c] %@", prefix)).firstMatch
        XCTAssertTrue(cell.waitForExistence(timeout: 10), app.debugDescription)
        cell.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    }
}
