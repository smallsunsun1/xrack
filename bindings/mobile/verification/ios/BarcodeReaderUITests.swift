import XCTest

final class BarcodeReaderUITests: XCTestCase {
    @MainActor func testSwiftSDKReadsImages() {
        verify(XCUIApplication())
    }

    @MainActor func testStandaloneReadsImages() {
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-barcodes"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let sample = app.buttons["Read sample"]
        XCTAssertTrue(sample.waitForExistence(timeout: 12), app.debugDescription)
        let result = app.staticTexts["code128: XRACK-042 | qr: https://example.org/票据"]

        app.buttons["Scan live"].tap()
        XCTAssertTrue(
            app.staticTexts["No camera is available for barcode scanning."].waitForExistence(timeout: 8),
            app.debugDescription
        )
        XCTAssertTrue(sample.isEnabled)
        sample.tap()
        XCTAssertTrue(app.staticTexts["Barcodes decoded"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(result.exists, app.debugDescription)
        app.buttons["Read blank image"].tap()
        XCTAssertTrue(app.staticTexts["No barcodes found"].waitForExistence(timeout: 8))
        XCTAssertFalse(result.exists)

        app.buttons["Choose photo"].tap()
        let notice = app.otherElements.matching(
            NSPredicate(format: "label BEGINSWITH %@", "Private Access to Photos")
        ).firstMatch
        if notice.waitForExistence(timeout: 3) { notice.buttons["Close"].tap() }
        let photo = app.images.matching(NSPredicate(format: "label BEGINSWITH[c] %@", "Photo,")).firstMatch
        XCTAssertTrue(photo.waitForExistence(timeout: 10), app.debugDescription)
        photo.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(result.waitForExistence(timeout: 12), app.debugDescription)
    }
}
