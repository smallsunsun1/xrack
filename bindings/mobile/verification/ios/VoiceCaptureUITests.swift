import XCTest

final class VoiceCaptureUITests: XCTestCase {
    @MainActor
    func testVoiceNoteFinalizesInTheBackgroundAndRemainsPlayable() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--voice-capture", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launchEnvironment["XRACK_MEDIA_TEST_AUDIO"] = "1"
        app.launch()
        XCTAssertTrue(app.buttons["Start microphone"].waitForExistence(timeout: 16), app.debugDescription)
        let record = app.buttons["Record note"]
        for _ in 0..<3 where !record.isHittable { app.swipeUp() }
        XCTAssertTrue(record.isHittable, app.debugDescription)
        record.tap()
        XCTAssertTrue(app.staticTexts["Recording voice note"].waitForExistence(timeout: 12), app.debugDescription)
        Thread.sleep(forTimeInterval: 11)
        XCUIDevice.shared.press(.home)
        let background = NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: background, object: nil)], timeout: 10), .completed)
        app.activate()
        XCTAssertTrue(app.staticTexts["Recording ready"].waitForExistence(timeout: 12), app.debugDescription)
        XCTAssertTrue(app.buttons["Play note"].isEnabled)
        app.buttons["Play note"].tap()
        XCTAssertTrue(app.staticTexts["Playing note"].waitForExistence(timeout: 3), app.debugDescription)
        app.buttons["Export WAV"].tap()
        let cancel = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label IN %@", ["Cancel", "取消"])).firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 14), app.debugDescription)
    }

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
