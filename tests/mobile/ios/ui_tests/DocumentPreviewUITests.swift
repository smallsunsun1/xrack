import XCTest

final class DocumentPreviewUITests: XCTestCase {
    @MainActor
    func testEmbeddedQuickLook() {
        verify(XCUIApplication())
    }

    @MainActor
    func testStandaloneQuickLook() throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["XRACK_TEST_STANDALONE_DOCUMENT_PREVIEW"] == "1",
            "Enable this test after installing //examples/mobile-document-preview:ios_app."
        )
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.document-preview"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        let dismissLabels = NSPredicate(format: "label IN %@", ["Done", "完成", "Close", "关闭"])
        let done = app.buttons.matching(dismissLabels).firstMatch
        let documents = [
            ("Preview sample PDF", "xrack-preview-sample"),
            ("Preview sample note", "xrack-preview-note"),
        ]
        for (title, name) in documents {
            let preview = app.buttons[title]
            XCTAssertTrue(preview.waitForExistence(timeout: 15), app.debugDescription)
            preview.tap()
            XCTAssertTrue(done.waitForExistence(timeout: 15), app.debugDescription)
            let filename = NSPredicate(format: "label BEGINSWITH %@", name)
            XCTAssertTrue(
                app.descendants(matching: .any).matching(filename).firstMatch.exists,
                app.debugDescription
            )
            done.tap()
            XCTAssertTrue(app.staticTexts["Preview requested"].waitForExistence(timeout: 10), app.debugDescription)
            XCTAssertTrue(preview.isEnabled)
        }
    }
}
