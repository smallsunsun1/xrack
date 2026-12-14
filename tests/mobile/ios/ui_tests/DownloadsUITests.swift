import XCTest

final class DownloadsUITests: XCTestCase {
    @MainActor func testBackgroundDownloadAndReopenCompletedFile() {
        verifyBackgroundDownload(XCUIApplication())
    }

    @MainActor func testStandaloneBackgroundDownloadAndReopenCompletedFile() throws {
        try verifyBackgroundDownload(standaloneApp())
    }

    @MainActor func testStandaloneCancelAndReportHTTPFailure() throws {
        try verifyCancelAndHTTPFailure(standaloneApp())
    }

    @MainActor private func standaloneApp() throws -> XCUIApplication {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["XRACK_TEST_STANDALONE_DOWNLOADS"] == "1",
            "Enable this test after installing //examples/mobile-downloads:ios_app."
        )
        return XCUIApplication(bundleIdentifier: "dev.xrack.mobile-downloads")
    }

    @MainActor private func verifyBackgroundDownload(_ app: XCUIApplication) {
        continueAfterFailure = false
        launch(app, path: "file")
        app.buttons["Start download"].tap()
        XCTAssertTrue(app.staticTexts["Downloading"].waitForExistence(timeout: 15), app.debugDescription)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5) ||
                      app.wait(for: .runningBackgroundSuspended, timeout: 5))
        Thread.sleep(forTimeInterval: 15)
        app.activate()
        XCTAssertTrue(app.staticTexts["Downloaded"].waitForExistence(timeout: 25), app.debugDescription)
        app.terminate()
        launch(app, path: "file")
        XCTAssertTrue(app.staticTexts["2097152 bytes received"].waitForExistence(timeout: 10), app.debugDescription)
        app.buttons["Open saved file"].tap()
        XCTAssertTrue(app.staticTexts["XRack offline sample"].waitForExistence(timeout: 5))
        app.buttons["Delete download"].tap()
        XCTAssertTrue(app.staticTexts["Download removed"].waitForExistence(timeout: 5))
    }

    @MainActor func testCancelAndReportHTTPFailure() {
        verifyCancelAndHTTPFailure(XCUIApplication())
    }

    @MainActor private func verifyCancelAndHTTPFailure(_ app: XCUIApplication) {
        continueAfterFailure = false
        launch(app, path: "slow")
        app.buttons["Start download"].tap()
        XCTAssertTrue(app.staticTexts["Downloading"].waitForExistence(timeout: 15), app.debugDescription)
        app.buttons["Cancel download"].tap()
        XCTAssertTrue(app.staticTexts["Download removed"].waitForExistence(timeout: 5))

        app.terminate()
        launch(app, path: "missing")
        app.buttons["Start download"].tap()
        XCTAssertTrue(app.staticTexts["Download failed (404)"].waitForExistence(timeout: 15), app.debugDescription)
    }

    @MainActor private func launch(_ app: XCUIApplication, path: String) {
        app.launchArguments = ["--download-url", "http://localhost:8844/\(path)"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Offline downloads"].waitForExistence(timeout: 25), app.debugDescription)
    }
}
