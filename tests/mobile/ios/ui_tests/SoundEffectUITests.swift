import XCTest

final class SoundEffectUITests: XCTestCase {
    @MainActor
    func testAudioInterruptionStopsLoopingEffect() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--sound-effect", "--audio-interruption"]
        app.launch()
        defer { app.terminate() }
        let ready = app.staticTexts["点击按钮或按 F2"]
        let playing = app.staticTexts["正在播放音效"]
        XCTAssertTrue(ready.waitForExistence(timeout: 25))
        let repeatEffect = app.descendants(matching: .any)["循环播放"].firstMatch
        repeatEffect.tap()
        app.buttons["播放确认音"].tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        app.buttons["Interrupt audio"].tap()
        XCTAssertTrue(ready.waitForExistence(timeout: 10))
        XCTAssertFalse(playing.waitForExistence(timeout: 1))
        app.buttons["播放确认音"].tap()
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
        let ready = app.staticTexts["点击按钮或按 F2"]
        let playing = app.staticTexts["正在播放音效"]
        let play = app.buttons["播放确认音"]
        XCTAssertTrue(ready.waitForExistence(timeout: 30))
        let repeatEffect = app.descendants(matching: .any)["循环播放"].firstMatch
        XCTAssertTrue(repeatEffect.exists)
        repeatEffect.tap()
        play.tap()
        XCTAssertTrue(playing.waitForExistence(timeout: 10))
        app.buttons["停止音效（F3）"].tap()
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
