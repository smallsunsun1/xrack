import XCTest

final class DeviceAuthenticationUITests: XCTestCase {
    @MainActor
    func testStandaloneKeepsNoteLockedWhenVerificationDoesNotPass() {
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.device-authentication")
        checkCanceledOrUnavailable(app)
    }

    @MainActor
    func testSDKKeepsNoteLockedWhenVerificationDoesNotPass() {
        let app = XCUIApplication()
        app.launchArguments = ["--device-authentication"]
        checkCanceledOrUnavailable(app)
    }

    @MainActor
    private func checkCanceledOrUnavailable(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        let verify = app.buttons["Verify device owner"]
        XCTAssertTrue(verify.waitForExistence(timeout: 20))
        let coreAuth = XCUIApplication(bundleIdentifier: "com.apple.CoreAuthUI")
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let cancelButton = NSPredicate(format: "label IN %@", ["Cancel", "取消"])
        let unavailable = app.staticTexts["Set a device screen lock first"]
        let canceled = app.staticTexts["Verification canceled"]
        // A simulator may present its own test passcode screen without enrollment.
        for _ in 0..<2 {
            verify.tap()
            if !unavailable.waitForExistence(timeout: 2) {
                let candidate = [springboard, coreAuth, app].map { $0.buttons.matching(cancelButton).firstMatch }
                    .first(where: { $0.waitForExistence(timeout: 3) })
                guard let candidate else {
                    XCTFail("No system cancellation button. \(springboard.debugDescription) \(app.debugDescription)")
                    return
                }
                candidate.tap()
                XCTAssertTrue(canceled.waitForExistence(timeout: 10), app.debugDescription)
            }
            XCTAssertFalse(app.staticTexts["Sample note unlocked"].exists)
            XCTAssertTrue(verify.isEnabled)
        }
    }
}
