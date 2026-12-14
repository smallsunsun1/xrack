import XCTest

final class RestorationLinksUITests: XCTestCase {
    @MainActor
    func testLinkReadsRestoredStateAfterProcessDeath() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        let system = XCUIDevice.shared.system
        let home = try XCTUnwrap(URL(string: "xrack-sdk-restore://home"))
        app.launchArguments = ["--fresh-scene-state"]
        app.launch()
        let fresh = app.staticTexts["Fresh iOS scene"]
        XCTAssertTrue(fresh.waitForExistence(timeout: 30))
        let initialProcess = fresh.identifier
        app.buttons["Prepare draft"].tap()
        XCTAssertTrue(app.staticTexts["Restoration details"].waitForExistence(timeout: 5))

        terminateInBackground(app)
        app.launchArguments = []
        system.open(home)
        let restored = app.staticTexts["iOS scene restored"]
        XCTAssertTrue(restored.waitForExistence(timeout: 30))
        let linkedProcess = restored.identifier
        XCTAssertNotEqual(linkedProcess, initialProcess)
        XCTAssertTrue(app.staticTexts["Link saw draft: [草稿🚀]"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Orders: 1"].exists)
        XCTAssertTrue(app.staticTexts["Restoration home"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 0"].exists)

        app.buttons["Clear draft"].tap()
        system.open(home)
        let openedInLiveProcess = app.staticTexts["Link saw draft: []"]
        XCTAssertTrue(openedInLiveProcess.waitForExistence(timeout: 5))
        XCTAssertEqual(restored.identifier, linkedProcess)
        XCTAssertTrue(app.staticTexts["Transient: 1"].exists)

        terminateInBackground(app)
        app.launch()
        XCTAssertTrue(restored.waitForExistence(timeout: 30))
        XCTAssertNotEqual(restored.identifier, linkedProcess)
        XCTAssertTrue(app.staticTexts["Draft: []"].exists)
        XCTAssertTrue(app.staticTexts["Saved count: 18"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 0"].exists)
        XCTAssertFalse(openedInLiveProcess.exists)
    }

    @MainActor
    private func terminateInBackground(_ app: XCUIApplication) {
        XCUIApplication(bundleIdentifier: "com.apple.Preferences").activate()
        let backgrounded = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [backgrounded], timeout: 15), .completed)
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
    }
}
