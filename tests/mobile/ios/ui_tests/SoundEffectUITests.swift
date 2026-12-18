import XCTest

final class SoundEffectUITests: XCTestCase {
    @MainActor
    func testAudioInterruptionStopsLoopingEffect() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--sound-effect", "--audio-interruption"]
        app.launch()
        defer { app.terminate() }
        let ready = app.staticTexts["Click or press F2"]
        let playing = app.staticTexts["Playing sound"]
        XCTAssertTrue(ready.waitForExistence(timeout: 25))
        let repeatEffect = app.descendants(matching: .any)["Loop playback"].firstMatch
        repeatEffect.tap()
        app.buttons["Play chime"].tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        app.buttons["Interrupt audio"].tap()
        XCTAssertTrue(ready.waitForExistence(timeout: 10))
        XCTAssertFalse(playing.waitForExistence(timeout: 1))
        app.buttons["Play chime"].tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        repeatEffect.tap()
        XCTAssertTrue(ready.waitForExistence(timeout: 10))
    }

    @MainActor
    func testEmbeddedViewPlaysAndStopsSound() {
        let app = XCUIApplication()
        app.launchArguments = ["--sound-effect"]
        verify(app)
    }

    @MainActor
    func testStandaloneAppPlaysAndStopsSound() {
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-sound"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        let ready = app.staticTexts["Click or press F2"]
        let playing = app.staticTexts["Playing sound"]
        let play = app.buttons["Play chime"]
        XCTAssertTrue(ready.waitForExistence(timeout: 30))
        let repeatEffect = app.descendants(matching: .any)["Loop playback"].firstMatch
        XCTAssertTrue(repeatEffect.exists)
        repeatEffect.tap()
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        app.buttons["Stop sound (F3)"].tap()
        XCTAssertTrue(ready.waitForExistence(timeout: 5))

        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 5))
        XCUIApplication(bundleIdentifier: "com.apple.Preferences").activate()
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5)
                      || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(ready.waitForExistence(timeout: 10))
    }
}
