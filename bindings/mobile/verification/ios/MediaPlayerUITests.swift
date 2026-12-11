import XCTest

final class MediaPlayerUITests: XCTestCase {
    @MainActor
    func testRemovingAnAudioOutputPausesEmbeddedPlayer() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--media-player", "--audio-route"]
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 25))
        let play = app.buttons["Play video"]
        let playing = app.staticTexts["Playing video"]
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))

        app.buttons["Keep audio output"].tap()
        let unexpectedPause = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "enabled == true"), object: play
        )
        unexpectedPause.isInverted = true
        XCTAssertEqual(XCTWaiter.wait(for: [unexpectedPause], timeout: 1), .completed)
        XCTAssertTrue(playing.waitForExistence(timeout: 5), app.debugDescription)

        app.buttons["Disconnect audio output"].tap()
        let paused = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "enabled == true"), object: play
        )
        XCTAssertEqual(XCTWaiter.wait(for: [paused], timeout: 10), .completed)
        XCTAssertFalse(playing.waitForExistence(timeout: 1))
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
    }

    @MainActor
    func testAudioInterruptionPausesEmbeddedPlayer() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--media-player", "--audio-interruption"]
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 25))
        let play = app.buttons["Play video"]
        let playing = app.staticTexts["Playing video"]
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        app.buttons["Interrupt audio"].tap()
        let paused = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "exists == true AND enabled == true"), object: play
        )
        XCTAssertEqual(XCTWaiter.wait(for: [paused], timeout: 10), .completed)
        XCTAssertFalse(playing.waitForExistence(timeout: 1))
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
    }

    @MainActor
    func testEmbeddedPlayer() {
        let app = XCUIApplication()
        app.launchArguments = ["--media-player"]
        verify(app)
    }

    @MainActor
    func testStandalonePlayer() {
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-video"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }

        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 30))
        let progress = app.descendants(matching: .any)["Playback position"].firstMatch
        XCTAssertTrue(progress.exists)
        let thumb = progress.coordinate(withNormalizedOffset: CGVector(dx: 0.04, dy: 0.5))
        let destination = progress.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5))
        thumb.press(forDuration: 0.1, thenDragTo: destination)
        XCTAssertTrue(app.staticTexts["Seek complete"].waitForExistence(timeout: 10), app.debugDescription)
        let play = app.buttons["Play video"]
        let playing = app.staticTexts["Playing video"]
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        app.buttons["Pause video"].tap()
        XCTAssertTrue(play.isEnabled)
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))

        XCUIApplication(bundleIdentifier: "com.apple.Preferences").activate()
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5)
                      || app.state == .runningBackgroundSuspended)
        app.activate()
        let paused = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "exists == true AND enabled == true"), object: play
        )
        XCTAssertEqual(XCTWaiter.wait(for: [paused], timeout: 10), .completed)
        app.buttons["Stop video"].tap()
        XCTAssertTrue(app.staticTexts["Stopped video"].waitForExistence(timeout: 10))
    }
}

final class MediaHttpsUITests: XCTestCase {
    @MainActor
    func testTrustedStreamInEmbeddedPlayer() {
        let app = XCUIApplication()
        app.launchArguments = ["--media-player"]
        verifyTrusted(app)
    }

    @MainActor
    func testTrustedStreamInStandalonePlayer() {
        verifyTrusted(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-video"))
    }

    @MainActor
    func testRejectsUntrustedCertificate() {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-video")
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 30))
        let address = app.descendants(matching: .any)["Media URL"].firstMatch
        address.tap()
        app.typeText("https://127.0.0.1:9447/untrusted.m3u8")
        app.buttons["Open URL"].tap()
        XCTAssertTrue(app.staticTexts["Open failed"].waitForExistence(timeout: 15), app.debugDescription)
    }

    @MainActor
    private func verifyTrusted(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 30))
        app.buttons["HTTPS sample"].tap()
        XCTAssertTrue(app.staticTexts["Stream ready"].waitForExistence(timeout: 45), app.debugDescription)
        app.buttons["Play video"].tap()
        XCTAssertTrue(app.staticTexts["Playing video"].waitForExistence(timeout: 15), app.debugDescription)
    }
}

final class MediaLiveUITests: XCTestCase {
    @MainActor
    func testEmbeddedLivePlayer() {
        let app = XCUIApplication()
        app.launchArguments = ["--media-player"]
        verify(app)
    }

    @MainActor
    func testStandaloneLivePlayer() {
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-video"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 30))
        app.buttons["Local live"].tap()
        XCTAssertTrue(app.staticTexts["Live stream ready"].waitForExistence(timeout: 30), app.debugDescription)
        let goLive = app.buttons["Go live"]
        let high = app.staticTexts["480 kbps"]
        let low = app.staticTexts["120 kbps"]
        goLive.tap()
        XCTAssertTrue(high.waitForExistence(timeout: 45), app.debugDescription)
        app.buttons["Simulate weak network"].tap()
        XCTAssertTrue(low.waitForExistence(timeout: 45), app.debugDescription)
        app.buttons["Restore network"].tap()
        XCTAssertTrue(high.waitForExistence(timeout: 50), app.debugDescription)

        app.buttons["Pause video"].tap()
        let slider = app.descendants(matching: .any)["Playback position"].firstMatch
        let from = slider.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5))
        let to = slider.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5))
        from.press(forDuration: 0.1, thenDragTo: to)
        let replay = app.staticTexts.containing(NSPredicate(format: "label MATCHES %@", "(?:[6-9]|[1-9][0-9]+) s behind live")).firstMatch
        XCTAssertTrue(replay.waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Live stream ready"].waitForExistence(timeout: 10), app.debugDescription)
        goLive.tap()
        XCTAssertTrue(app.staticTexts["At live edge"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Playing video"].waitForExistence(timeout: 10), app.debugDescription)
    }
}
