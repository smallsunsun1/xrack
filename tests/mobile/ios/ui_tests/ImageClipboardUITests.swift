import XCTest

final class ImageClipboardUITests: XCTestCase {
    @MainActor
    func testPasteControlReadsAnotherAppsImageAndRendersIt() {
        continueAfterFailure = false
        let source = XCUIApplication(bundleIdentifier: "dev.xrack.swift-consumer.image-clipboard-source")
        source.launchArguments = ["--image-clipboard"]
        source.launch()
        let copy = source.buttons["Copy image"]
        XCTAssertTrue(copy.waitForExistence(timeout: 15), source.debugDescription)
        copy.tap()
        XCTAssertTrue(source.staticTexts["Image copied"].waitForExistence(timeout: 10), source.debugDescription)
        source.terminate()

        let app = XCUIApplication()
        app.launchArguments = ["--image-clipboard"]
        app.launch()
        let paste = app.buttons["Paste clipboard image"]
        XCTAssertTrue(paste.waitForExistence(timeout: 15), app.debugDescription)
        paste.tap()
        XCTAssertTrue(app.staticTexts["Image pasted"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Clipboard image rendered"].waitForExistence(timeout: 10), app.debugDescription)
    }
}
