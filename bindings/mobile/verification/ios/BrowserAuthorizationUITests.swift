import XCTest

final class BrowserAuthorizationUITests: XCTestCase {
    @MainActor
    func testEmbeddedBrowserRoundTrip() {
        verify(XCUIApplication())
    }

    @MainActor
    func testStandaloneBrowserRoundTrip() throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["XRACK_TEST_STANDALONE_OAUTH"] == "1",
            "Enable this test after installing //examples/mobile-browser-auth:ios_app."
        )
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.browser-auth"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        let safari = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        app.launch()
        defer { app.terminate() }
        let start = app.buttons["Open sign-in page"]
        XCTAssertTrue(start.waitForExistence(timeout: 15), app.debugDescription)

        func authorize(_ choice: String, result: String) {
            start.tap()
            XCTAssertTrue(safari.wait(for: .runningForeground, timeout: 10))
            let link = safari.links[choice].firstMatch
            XCTAssertTrue(link.waitForExistence(timeout: 15), safari.debugDescription)
            link.tap()
            let openLabels = NSPredicate(format: "label IN %@", ["Open", "打开"])
            let openInSafari = safari.buttons.matching(openLabels).firstMatch
            let openInSystem = system.buttons.matching(openLabels).firstMatch
            if openInSafari.waitForExistence(timeout: 3) {
                openInSafari.tap()
            } else if openInSystem.exists {
                openInSystem.tap()
            }
            XCTAssertTrue(app.staticTexts[result].waitForExistence(timeout: 15), app.debugDescription)
        }
        authorize("Approve the fixture request", result: "Authorization code received")
        authorize("Decline the fixture request", result: "Authorization declined")
        start.tap()
        XCTAssertTrue(safari.wait(for: .runningForeground, timeout: 10))
        app.activate()
        app.buttons["Cancel sign-in"].tap()
        XCTAssertTrue(app.staticTexts["Sign-in canceled"].waitForExistence(timeout: 8))
    }
}
