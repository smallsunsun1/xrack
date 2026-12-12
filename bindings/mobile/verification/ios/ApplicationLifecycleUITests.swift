import XCTest

final class ApplicationLifecycleUITests: XCTestCase {
    @MainActor
    func testSceneReportsBackgroundAndReactivation() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--application-lifecycle"]
        app.launch()

        XCTAssertTrue(app.staticTexts["Lifecycle: Active"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Scene: Active"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Page refreshes: 0"].exists)
        XCTAssertTrue(app.staticTexts["Activations: 1"].exists, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Waiting for background"].exists, app.debugDescription)
        app.buttons["Check current state"].tap()
        XCTAssertTrue(app.staticTexts["Initial state: Active"].waitForExistence(timeout: 5), app.debugDescription)

        XCUIDevice.shared.press(.home)
        let background = NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }
        let reachedBackground = XCTNSPredicateExpectation(predicate: background, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [reachedBackground], timeout: 10), .completed)
        app.activate()

        XCTAssertTrue(app.staticTexts["Lifecycle: Active"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Activations: 2"].exists, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Observed background"].exists, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Scene: Active"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Page refreshes: 1"].exists, app.debugDescription)
    }
}
