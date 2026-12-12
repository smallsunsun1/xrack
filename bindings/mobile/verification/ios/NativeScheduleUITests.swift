import XCTest

final class NativeScheduleUITests: XCTestCase {
    @MainActor func testSwiftSDKSelectsCivilDateAndTime() {
        verify(XCUIApplication())
    }

    @MainActor func testStandaloneSelectsCivilDateAndTime() {
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-schedule"))
    }

    @MainActor private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let date = app.buttons["Choose date"]
        XCTAssertTrue(date.waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Date 2028-02-28"].exists)
        XCTAssertTrue(app.staticTexts["Time 14:37:28"].exists)

        date.tap()
        let done = app.buttons["xrack-native-picker-ok"]
        XCTAssertTrue(done.waitForExistence(timeout: 12), app.debugDescription)
        let leap = app.descendants(matching: .any).matching(
            NSPredicate(format: "label == %@ OR label CONTAINS[c] %@", "29", "February 29")
        ).firstMatch
        XCTAssertTrue(leap.waitForExistence(timeout: 8), app.debugDescription)
        leap.tap()
        done.tap()
        XCTAssertTrue(app.staticTexts["Date 2028-02-29"].waitForExistence(timeout: 8), app.debugDescription)

        app.buttons["Choose time"].tap()
        XCTAssertTrue(done.waitForExistence(timeout: 10), app.debugDescription)
        let minutes = app.pickerWheels.element(boundBy: 1)
        XCTAssertTrue(minutes.waitForExistence(timeout: 8), app.debugDescription)
        minutes.adjust(toPickerWheelValue: "38")
        done.tap()
        XCTAssertTrue(app.staticTexts["Time 14:38:28"].waitForExistence(timeout: 8), app.debugDescription)

        app.buttons["Choose time"].tap()
        let cancel = app.buttons["xrack-native-picker-cancel"]
        XCTAssertTrue(cancel.waitForExistence(timeout: 10), app.debugDescription)
        minutes.adjust(toPickerWheelValue: "39")
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Selection canceled"].waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Time 14:38:28"].exists, app.debugDescription)
    }
}
