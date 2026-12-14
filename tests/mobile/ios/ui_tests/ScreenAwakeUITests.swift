import XCTest

final class ScreenAwakeUITests: XCTestCase {
    @MainActor
    func testUIKitRequestsFollowVisibilityAndSceneState() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--screen-awake"]
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.buttons["Read idle timer"].waitForExistence(timeout: 15), app.debugDescription)

        func expectAwake(_ awake: Bool) {
            app.buttons["Read idle timer"].tap()
            let message = awake ? "Idle timer disabled" : "Idle timer enabled"
            XCTAssertTrue(app.staticTexts[message].waitForExistence(timeout: 10), app.debugDescription)
        }

        expectAwake(false)
        app.buttons["Hold primary"].tap()
        app.buttons["Hold extra"].tap()
        app.buttons["Release primary"].tap()
        expectAwake(true)
        app.buttons["Hold secondary"].tap()
        app.buttons["Toggle primary attachment"].tap()
        expectAwake(true)
        app.buttons["Release secondary"].tap()
        expectAwake(false)
        app.buttons["Toggle primary attachment"].tap()
        expectAwake(true)

        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        settings.launch()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 10))
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 6) ||
            app.wait(for: .runningBackgroundSuspended, timeout: 6))
        app.activate()
        XCTAssertTrue(app.staticTexts["Background idle timer enabled"].waitForExistence(timeout: 10), app.debugDescription)
        expectAwake(true)
        app.buttons["Release extra"].tap()
        expectAwake(false)

        app.buttons["Toggle host awake flag"].tap()
        app.buttons["Hold primary"].tap()
        app.buttons["Release primary"].tap()
        expectAwake(true)
        app.buttons["Toggle host awake flag"].tap()
        expectAwake(false)
        app.buttons["Hold primary"].tap()
        expectAwake(true)
        app.buttons["Drop primary request"].tap()
        expectAwake(false)
    }

    @MainActor
    func testSwiftUIFlagFollowsUpdatesAndRemoval() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--screen-awake-swiftui"]
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.buttons["Read idle timer"].waitForExistence(timeout: 15), app.debugDescription)

        func expectAwake(_ awake: Bool) {
            app.buttons["Read idle timer"].tap()
            let message = awake ? "Idle timer disabled" : "Idle timer enabled"
            XCTAssertTrue(app.staticTexts[message].waitForExistence(timeout: 10), app.debugDescription)
        }

        expectAwake(false)
        app.buttons["Toggle SwiftUI request"].tap()
        expectAwake(true)
        app.buttons["Toggle SwiftUI request"].tap()
        expectAwake(false)
        app.buttons["Toggle SwiftUI request"].tap()
        expectAwake(true)
        app.buttons["Toggle SwiftUI view"].tap()
        expectAwake(false)
    }
}
