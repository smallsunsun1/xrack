import XCTest

final class PackagedSDKUITests: XCTestCase {
    @MainActor
    func testCompiledResourcesAndHostInteraction() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--consumer", "--fresh-scene-state"]
        app.launch()
        defer { app.terminate() }

        XCTAssertTrue(app.staticTexts["XRack SDK Canvas"].waitForExistence(timeout: 20), app.debugDescription)
        app.buttons["Set XRack count to 10"].tap()
        XCTAssertTrue(app.staticTexts["Count: 10"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Increment"].tap()
        XCTAssertTrue(app.staticTexts["Count: 11"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Read XRack count"].tap()
        XCTAssertTrue(app.staticTexts["XRack count: 11"].waitForExistence(timeout: 8), app.debugDescription)
    }

    @MainActor
    func testVoiceOutputWithoutMicrophonePermission() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--consumer", "--fresh-scene-state"]
        app.launch()
        defer { app.terminate() }
        let play = app.buttons["Check voice output"]
        XCTAssertTrue(play.waitForExistence(timeout: 20), app.debugDescription)
        app.buttons["Set XRack count to 10"].tap()
        play.tap()
        XCTAssertTrue(app.staticTexts["Voice samples played"].waitForExistence(timeout: 10), app.debugDescription)
        app.buttons["Read XRack count"].tap()
        XCTAssertTrue(app.staticTexts["XRack count: 10"].waitForExistence(timeout: 8), app.debugDescription)
    }
}
