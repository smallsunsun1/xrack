import XCTest

final class LocalNotificationsUITests: XCTestCase {
    @MainActor
    func testAuthorizeCancelAndOpenSystemReminder() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let allow = springboard.alerts.matching(NSPredicate(format: "label CONTAINS %@", "XRackConsumer"))
            .buttons.matching(NSPredicate(format: "label IN %@", ["Allow", "允许"])).firstMatch
        if allow.exists {
            allow.tap()
            app.activate()
        }
        let enabled = app.staticTexts["Reminders enabled"]
        let enable = app.buttons["Enable reminders"]
        XCTAssertTrue(enable.waitForExistence(timeout: 15), app.debugDescription)
        if app.staticTexts["Permission required"].waitForExistence(timeout: 3) {
            enable.tap()
            XCTAssertTrue(allow.waitForExistence(timeout: 8), springboard.debugDescription)
            allow.tap()
        }
        XCTAssertTrue(enabled.waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Notification sounds on"].waitForExistence(timeout: 8), app.debugDescription)

        app.buttons["Schedule cancelable reminder"].tap()
        XCTAssertTrue(app.staticTexts["Cancelable reminder scheduled"].waitForExistence(timeout: 8))
        app.buttons["Cancel reminder"].tap()
        XCTAssertTrue(app.staticTexts["Reminder canceled"].waitForExistence(timeout: 8))

        app.buttons["Schedule reminder"].tap()
        XCTAssertTrue(app.staticTexts["Reminder scheduled"].waitForExistence(timeout: 8))
        XCUIDevice.shared.press(.home)
        let reminder = springboard.staticTexts["XRack field trip"].firstMatch
        if !reminder.waitForExistence(timeout: 6) {
            let top = springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0))
            let bottom = springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.8))
            top.press(forDuration: 0.05, thenDragTo: bottom)
        }
        XCTAssertTrue(reminder.waitForExistence(timeout: 15), springboard.debugDescription)
        reminder.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.staticTexts["Opened field-trip: itinerary/42"].waitForExistence(timeout: 12), app.debugDescription)
    }
}
