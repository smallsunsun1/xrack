import XCTest

final class CameraUITests: XCTestCase {
    #if targetEnvironment(simulator)
    @MainActor
    func testUnavailableOrDeniedCameraLeavesTheHostUsable() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.resetAuthorizationStatus(for: .camera)
        app.launch()
        defer { app.terminate() }
        let camera = app.buttons["Take photo"]
        XCTAssertTrue(camera.waitForExistence(timeout: 15), app.debugDescription)
        camera.tap()
        let unavailable = app.staticTexts["No camera is available."]
        if !unavailable.waitForExistence(timeout: 2) {
            let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            let denied = system.alerts.buttons.matching(
                NSPredicate(format: "label IN %@", ["Don’t Allow", "Don't Allow", "不允许"])
            ).firstMatch
            XCTAssertTrue(denied.waitForExistence(timeout: 10), system.debugDescription)
            denied.tap()
            if !denied.waitForNonExistence(timeout: 2) { denied.tap() }
            XCTAssertTrue(
                app.staticTexts["Camera access is unavailable. Check the application's permissions."]
                    .waitForExistence(timeout: 8),
                app.debugDescription
            )
        }
        XCTAssertTrue(camera.isEnabled)
        XCTAssertFalse(app.buttons["Release photo"].isEnabled)
    }
    #endif

    @MainActor
    func testMicrophoneGrant() { verifyMicrophone(grant: true) }

    @MainActor
    func testMicrophoneDenial() { verifyMicrophone(grant: false) }

    @MainActor
    private func verifyMicrophone(grant: Bool) {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.resetAuthorizationStatus(for: .microphone)
        app.launch()
        defer { app.terminate() }

        let request = app.buttons["Request microphone"]
        XCTAssertTrue(request.waitForExistence(timeout: 15), app.debugDescription)
        request.tap()
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let labels = grant ? ["OK", "Allow", "好", "允许"] : ["Don’t Allow", "Don't Allow", "不允许"]
        let button = system.alerts.buttons.matching(NSPredicate(format: "label IN %@", labels)).firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 12), system.debugDescription)
        button.tap()
        if !button.waitForNonExistence(timeout: 2) { button.tap() }
        let status = grant ? "Microphone access granted" : "Microphone access denied"
        XCTAssertTrue(app.staticTexts[status].waitForExistence(timeout: 10), app.debugDescription)
        request.tap()
        XCTAssertTrue(app.staticTexts[status].exists)
    }
}
