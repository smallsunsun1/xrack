import XCTest

final class VoiceCaptureUITests: XCTestCase {
    @MainActor
    func testCapturesAndPlaysFramesAndStopsOnRequestOrBackground() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--voice-capture"]
        app.launchEnvironment["XRACK_MEDIA_TEST_AUDIO"] = "1"
        app.launch()
        let start = app.buttons["Start microphone"]
        XCTAssertTrue(start.waitForExistence(timeout: 15), app.debugDescription)
        start.tap()
        XCTAssertTrue(app.staticTexts["Receiving PCM"].waitForExistence(timeout: 12), app.debugDescription)
        app.buttons["Start local loopback"].tap()
        XCTAssertTrue(app.staticTexts["Playing PCM"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Stop microphone"].tap()
        XCTAssertTrue(app.staticTexts["Stopped"].waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Playback stopped"].exists, app.debugDescription)

        start.tap()
        XCTAssertTrue(app.staticTexts["Receiving PCM"].waitForExistence(timeout: 12), app.debugDescription)
        app.buttons["Start local loopback"].tap()
        XCTAssertTrue(app.staticTexts["Playing PCM"].waitForExistence(timeout: 8), app.debugDescription)
        XCUIDevice.shared.press(.home)
        let background = NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }
        let reachedBackground = XCTNSPredicateExpectation(predicate: background, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [reachedBackground], timeout: 10), .completed)
        app.activate()
        let stopped = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: start)
        XCTAssertEqual(XCTWaiter.wait(for: [stopped], timeout: 10), .completed, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Playback stopped"].exists, app.debugDescription)
    }
}
