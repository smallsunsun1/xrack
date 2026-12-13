import XCTest

final class SessionRestorationUITests: XCTestCase {
    @MainActor
    func testStandaloneSceneRecoversStateAfterProcessDeath() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-session")
        app.launchArguments = ["--fresh-session"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Restoration home"].waitForExistence(timeout: 30))
        app.buttons["Order history"].tap()
        XCTAssertTrue(app.staticTexts["Restoration history"].waitForExistence(timeout: 5))
        app.buttons["Jump to order 40"].tap()
        let row = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Order 41'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5), app.debugDescription)
        let readingY = row.frame.midY
        app.buttons["Prepare draft"].tap()
        XCTAssertTrue(app.staticTexts["Restoration details"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Transient: 1"].exists)

        background(app)
        app.activate()
        XCTAssertTrue(app.staticTexts["Transient: 1"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Restoration details"].exists)

        relaunchAfterBackground(app)
        XCTAssertTrue(app.staticTexts["Draft: [草稿🚀]"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.staticTexts["Saved count: 17"].exists)
        XCTAssertTrue(app.staticTexts["Orders: 1"].exists)
        XCTAssertTrue(app.staticTexts["Restoration details"].exists)
        XCTAssertTrue(app.staticTexts["Order ID: 42"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 0"].exists)
        app.buttons["Back from details"].tap()
        XCTAssertTrue(app.staticTexts["Restoration history"].waitForExistence(timeout: 5))
        XCTAssertTrue(row.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(row.frame.midY, readingY, accuracy: 1)

        let homeLink = try XCTUnwrap(URL(string: "xrack-session://home"))
        relaunchAfterBackground(app, opening: homeLink)
        XCTAssertTrue(app.staticTexts["Link saw draft: [草稿🚀]"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.staticTexts["Draft: [草稿🚀]"].exists)
        XCTAssertTrue(app.staticTexts["Orders: 1"].exists)
        XCTAssertTrue(app.staticTexts["Restoration home"].exists)

        app.buttons["Clear draft"].tap()
        assertClearedDraft(app, transient: 1)
        background(app)
        app.activate()
        assertClearedDraft(app, transient: 1)

        relaunchAfterBackground(app)
        assertClearedDraft(app, transient: 0)
    }

    @MainActor
    private func assertClearedDraft(_ app: XCUIApplication, transient: Int) {
        XCTAssertTrue(app.staticTexts["Restoration home"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.staticTexts["Draft: []"].exists)
        XCTAssertTrue(app.staticTexts["Saved count: 18"].exists)
        XCTAssertTrue(app.staticTexts["Orders: 0"].exists)
        XCTAssertTrue(app.staticTexts["Transient: \(transient)"].exists)
    }

    @MainActor
    private func relaunchAfterBackground(_ app: XCUIApplication, opening url: URL? = nil) {
        background(app)
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        app.launchArguments = []
        if let url {
            app.open(url)
        } else {
            app.launch()
        }
    }

    @MainActor
    private func background(_ app: XCUIApplication) {
        XCUIApplication(bundleIdentifier: "com.apple.Preferences").activate()
        let backgrounded = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [backgrounded], timeout: 15), .completed)
    }
}
