import XCTest

final class PdfPrintingUITests: XCTestCase {
    @MainActor
    func testEmbeddedPrintPanel() {
        verify(XCUIApplication())
    }

    @MainActor
    func testStandalonePrintPanel() throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["XRACK_TEST_STANDALONE_PDF_PRINTING"] == "1",
            "Enable this test after installing //examples/mobile-print-pdf:ios_app."
        )
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.print-pdf"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        let printButton = app.buttons["Print sample PDF"]
        XCTAssertTrue(printButton.waitForExistence(timeout: 15), app.debugDescription)
        let cancel = app.buttons.matching(NSPredicate(format: "label IN %@", ["Cancel", "取消"])).firstMatch
        for _ in 0..<2 {
            printButton.tap()
            XCTAssertTrue(cancel.waitForExistence(timeout: 12), app.debugDescription)
            let title = app.staticTexts.matching(NSPredicate(format: "label IN %@", ["Options", "Print Options", "选项", "打印选项"])).firstMatch
            XCTAssertTrue(title.exists, app.debugDescription)
            cancel.tap()
            XCTAssertTrue(app.staticTexts["Print canceled"].waitForExistence(timeout: 10), app.debugDescription)
            XCTAssertTrue(printButton.isEnabled)
        }
    }
}
