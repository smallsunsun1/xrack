import XCTest

final class VoiceCaptureUITests: XCTestCase {
    @MainActor
    private func backgroundAndReturn(_ app: XCUIApplication) {
        XCUIDevice.shared.press(.home)
        // The Duo simulator can keep the test window in the foreground after Home.
        if app.state == .runningForeground {
            XCUIApplication(bundleIdentifier: "com.apple.Preferences").activate()
        }
        let background = NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }
        let reachedBackground = XCTNSPredicateExpectation(predicate: background, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [reachedBackground], timeout: 10), .completed, app.debugDescription)
        app.activate()
    }

    @MainActor
    func testVoiceOutputStopsOnInterruptionAndDisconnectUntilExplicitRestart() {
        continueAfterFailure = false
        for trigger in ["--audio-interruption", "--audio-route"] {
            let app = XCUIApplication()
            app.launchArguments = ["--voice-capture", trigger]
            app.launchEnvironment["XRACK_MEDIA_TEST_AUDIO"] = "1"
            app.launch()
            defer { app.terminate() }
            let start = app.buttons["Start microphone"]
            XCTAssertTrue(start.waitForExistence(timeout: 15), app.debugDescription)
            start.tap()
            XCTAssertTrue(app.staticTexts["Receiving PCM"].waitForExistence(timeout: 10))
            let loopback = app.buttons["Start local loopback"]
            loopback.tap()
            XCTAssertTrue(app.staticTexts["Playing PCM"].waitForExistence(timeout: 10))
            app.buttons["Stop local loopback"].tap()
            XCTAssertTrue(app.staticTexts["Playback stopped"].waitForExistence(timeout: 5))
            XCTAssertTrue(app.staticTexts["Receiving PCM"].exists)
            loopback.tap()
            XCTAssertTrue(app.staticTexts["Playing PCM"].waitForExistence(timeout: 10))
            if trigger == "--audio-route" {
                app.buttons["Keep audio output"].tap()
                XCTAssertFalse(app.staticTexts["Playback interrupted"].waitForExistence(timeout: 1))
                XCTAssertTrue(app.staticTexts["Playing PCM"].exists)
                app.buttons["Disconnect audio output"].tap()
            } else {
                app.buttons["Interrupt audio"].tap()
            }
            XCTAssertTrue(app.staticTexts["Playback interrupted"].waitForExistence(timeout: 5))
            XCTAssertFalse(app.staticTexts["Playing PCM"].waitForExistence(timeout: 1))
            XCTAssertTrue(app.staticTexts["Receiving PCM"].exists)
            XCTAssertTrue(loopback.isEnabled)
            loopback.tap()
            XCTAssertTrue(app.staticTexts["Playing PCM"].waitForExistence(timeout: 10))
            app.buttons["Stop microphone"].tap()
            XCTAssertTrue(app.staticTexts["Playback stopped"].waitForExistence(timeout: 5))
        }
    }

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
        backgroundAndReturn(app)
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
        backgroundAndReturn(app)
        let stopped = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: start)
        XCTAssertEqual(XCTWaiter.wait(for: [stopped], timeout: 10), .completed, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Playback stopped"].exists, app.debugDescription)
    }
}
