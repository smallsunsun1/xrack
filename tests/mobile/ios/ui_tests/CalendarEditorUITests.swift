import XCTest

final class CalendarEditorUITests: XCTestCase {
    @MainActor
    func testEmbeddedCalendarEditor() {
        verify(XCUIApplication())
    }

    @MainActor
    func testStandaloneCalendarEditor() throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["XRACK_TEST_STANDALONE_CALENDAR"] == "1",
            "Enable this test after installing //examples/mobile-calendar:ios_app."
        )
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.calendar-editor"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        let appointment = app.buttons["Add appointment"]
        XCTAssertTrue(appointment.waitForExistence(timeout: 15), app.debugDescription)
        appointment.tap()
        verifyDraft("XRack workshop", allDay: false, in: app)
        let add = app.buttons.matching(NSPredicate(format: "label IN %@", ["Add", "添加"])).firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 12), app.debugDescription)
        add.tap()
        XCTAssertTrue(app.staticTexts["Calendar event saved"].waitForExistence(timeout: 12), app.debugDescription)

        app.buttons["Add all-day event"].tap()
        verifyDraft("XRack field day", allDay: true, in: app)
        let cancel = app.buttons.matching(NSPredicate(format: "label IN %@", ["Cancel", "取消"])).firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 12), app.debugDescription)
        cancel.tap()
        let discard = app.sheets.buttons.matching(
            NSPredicate(format: "label IN %@", ["Discard Changes", "放弃更改"])
        ).firstMatch
        if discard.waitForExistence(timeout: 3) { discard.tap() }
        XCTAssertTrue(app.staticTexts["Calendar editor canceled"].waitForExistence(timeout: 12), app.debugDescription)
        XCTAssertTrue(appointment.isEnabled)
    }

    @MainActor
    private func verifyDraft(_ title: String, allDay: Bool, in app: XCUIApplication) {
        let titleField = app.textFields.matching(NSPredicate(format: "value == %@", title)).firstMatch
        XCTAssertTrue(titleField.waitForExistence(timeout: 15), app.debugDescription)
        let location = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label == %@ OR value == %@", "Studio 2", "Studio 2")).firstMatch
        XCTAssertTrue(location.exists, app.debugDescription)
        let daySwitch = app.switches.matching(NSPredicate(format: "label IN %@", ["All-day", "All Day", "全天"])).firstMatch
        XCTAssertTrue(daySwitch.exists, app.debugDescription)
        XCTAssertEqual(daySwitch.value as? String, allDay ? "1" : "0")
        XCTAssertEqual(app.textViews["Notes"].value as? String, "Bring project notes.")
        if allDay {
            let dates = app.buttons.matching(
                NSPredicate(format: "label IN %@", ["Date Picker", "Date picker", "日期选择器"])
            ).allElementsBoundByIndex
            XCTAssertEqual(dates.count, 2, app.debugDescription)
            let day = DateComponents(calendar: Calendar(identifier: .gregorian), year: 2030, month: 6, day: 15)
            let styles: [DateFormatter.Style] = [.medium, .long, .full]
            let validLabels = styles.compactMap { style in
                let formatter = DateFormatter()
                formatter.dateStyle = style
                return day.date.map { formatter.string(from: $0) }
            }
            for date in dates {
                XCTAssertTrue(validLabels.contains(date.value as? String ?? ""), date.debugDescription)
            }
        }
    }
}
