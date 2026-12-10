import XCTest

final class LocalNotificationsUITests: XCTestCase {
    @MainActor
    func testAuthorizeCancelAndOpenSystemReminder() {
        continueAfterFailure = false
        let (app, springboard) = launchAuthorizedApp()
        app.buttons["Schedule cancelable reminder"].tap()
        XCTAssertTrue(app.staticTexts["Cancelable reminder scheduled"].waitForExistence(timeout: 8))
        app.buttons["Cancel reminder"].tap()
        XCTAssertTrue(app.staticTexts["Reminder canceled"].waitForExistence(timeout: 8))

        app.buttons["Schedule reminder"].tap()
        XCTAssertTrue(app.staticTexts["Reminder scheduled"].waitForExistence(timeout: 8))
        XCUIDevice.shared.press(.home)
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 8))
        openReminder(app, from: springboard)
        XCTAssertTrue(app.staticTexts["Opened field-trip: itinerary/42"].waitForExistence(timeout: 12))

        app.buttons["Schedule reminder"].tap()
        openReminder(app, from: springboard)
        XCTAssertTrue(app.staticTexts["Opened field-trip: itinerary/42 (2)"].waitForExistence(timeout: 12))
    }

    @MainActor
    func testReminderReturnsToTheWindowThatScheduledIt() throws {
        continueAfterFailure = false
        let (app, springboard) = launchAuthorizedApp()
        let openWindow = app.buttons["Open another reminder window"]
        try XCTSkipUnless(openWindow.exists, "Requires an iPad with multiple scenes enabled.")
        let windows = app.navigationBars.matching(NSPredicate(
            format: "identifier BEGINSWITH %@", "xrack-reminder-window-"
        ))
        let original = windows.firstMatch
        XCTAssertTrue(original.waitForExistence(timeout: 8))
        let originalID = original.identifier

        app.buttons["Schedule reminder"].tap()
        XCTAssertTrue(app.staticTexts["Reminder scheduled"].waitForExistence(timeout: 8))
        openWindow.tap()
        let other = windows.matching(NSPredicate(format: "identifier != %@", originalID)).firstMatch
        XCTAssertTrue(other.waitForExistence(timeout: 12), app.debugDescription)
        let otherID = other.identifier
        XCTAssertTrue(app.staticTexts["No reminder opened"].waitForExistence(timeout: 8))

        openReminder(app, from: springboard)
        let opened = app.staticTexts["Opened field-trip: itinerary/42"]
        let originalIsActive = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            windows.firstMatch.identifier == originalID && opened.isHittable
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [originalIsActive], timeout: 12), .completed, app.debugDescription)

        openWindow.tap()
        let fresh = windows.matching(NSPredicate(format: "identifier != %@ AND identifier != %@", originalID, otherID))
        XCTAssertTrue(fresh.firstMatch.waitForExistence(timeout: 12))
        XCTAssertTrue(app.staticTexts["No reminder opened"].waitForExistence(timeout: 8))
    }

    @MainActor
    private func launchAuthorizedApp() -> (XCUIApplication, XCUIApplication) {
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
        return (app, springboard)
    }

    @MainActor
    private func openReminder(_ app: XCUIApplication, from springboard: XCUIApplication) {
        let reminder = springboard.staticTexts["XRack field trip"].firstMatch
        if !reminder.waitForExistence(timeout: 12) {
            let top = springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0))
            let bottom = springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.8))
            top.press(forDuration: 0.05, thenDragTo: bottom)
        }
        XCTAssertTrue(reminder.waitForExistence(timeout: 15), springboard.debugDescription)
        reminder.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 8))
    }
}
