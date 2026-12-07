import XCTest

final class DocumentPickerUITests: XCTestCase {
    @MainActor
    func testOpenCancelSaveAndReadBackThroughFiles() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--document-picker", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let open = app.buttons["Open document"]
        let save = app.buttons["Save a copy"]
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(open.waitForExistence(timeout: 20))

        open.tap()
        XCTAssertTrue(cancel.waitForExistence(timeout: 10), app.debugDescription)
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Open canceled"].waitForExistence(timeout: 10), app.debugDescription)

        open.tap()
        openConsumerFolder(app)
        tapFile(app, prefix: "SDK Document Fixtures")
        tapFile(app, prefix: "xrack-sdk-input")
        XCTAssertTrue(app.staticTexts["Document imported"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Imported field report"].exists)

        save.tap()
        XCTAssertTrue(cancel.waitForExistence(timeout: 10), app.debugDescription)
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Save canceled"].waitForExistence(timeout: 8), app.debugDescription)

        save.tap()
        openConsumerFolder(app)
        let confirm = app.buttons.matching(NSPredicate(format: "label IN %@", ["Save", "Copy", "Done"])).firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 8), app.debugDescription)
        confirm.tap()
        XCTAssertTrue(app.staticTexts["Document exported"].waitForExistence(timeout: 15), app.debugDescription)

        open.tap()
        openConsumerFolder(app)
        tapFile(app, prefix: "xrack-sdk-export")
        XCTAssertTrue(app.staticTexts["Document imported"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Imported field report"].exists)
    }

    @MainActor
    private func openConsumerFolder(_ app: XCUIApplication) {
        let onDevice = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label IN %@", ["On My iPad", "On My iPhone"])).firstMatch
        let browse = app.buttons["Browse"].firstMatch
        for _ in 0..<4 {
            if onDevice.exists { break }
            if browse.waitForExistence(timeout: 2) { browse.tap() }
        }
        XCTAssertTrue(onDevice.waitForExistence(timeout: 8), app.debugDescription)
        onDevice.tap()
        tapFile(app, prefix: "XRackConsumer")
    }

    @MainActor
    private func tapFile(_ app: XCUIApplication, prefix: String) {
        let cell = app.cells.matching(NSPredicate(format: "label BEGINSWITH[c] %@", prefix)).firstMatch
        XCTAssertTrue(cell.waitForExistence(timeout: 8), app.debugDescription)
        cell.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    }
}
