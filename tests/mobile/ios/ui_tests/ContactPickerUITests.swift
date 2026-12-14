import XCTest

final class ContactPickerUITests: XCTestCase {
    private let contactName = "XRack Picker Fixture"
    private let phone = "14155550142"
    private let email = "xrack.picker@example.org"

    @MainActor
    func testPackagedSDKChoosesOnePropertyWithoutContactsPermission() {
        seedContact()
        verify(XCUIApplication())
    }

    @MainActor
    func testStandaloneChoosesOnePropertyWithoutContactsPermission() {
        seedContact()
        verify(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-contacts"))
    }

    @MainActor
    private func verify(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        XCTAssertTrue(app.staticTexts["Choose a contact field"].waitForExistence(timeout: 12))
        for (button, visibleValue) in [("Pick phone number", "0142"), ("Pick email address", email)] {
            app.buttons[button].tap()
            chooseContact(in: app)
            let value = app.descendants(matching: .any)
                .matching(NSPredicate(format: "label CONTAINS %@", visibleValue)).firstMatch
            XCTAssertTrue(value.waitForExistence(timeout: 12), app.debugDescription)
            value.tap()
            XCTAssertTrue(app.staticTexts["Contact selected"].waitForExistence(timeout: 8), app.debugDescription)
            XCTAssertTrue(app.staticTexts[contactName].exists, app.debugDescription)
        }
        app.buttons["Pick phone number"].tap()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 8), app.debugDescription)
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Selection canceled"].waitForExistence(timeout: 8))
        XCTAssertTrue(app.staticTexts[email].exists)
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "0142")).firstMatch.exists)
    }

    @MainActor
    private func chooseContact(in app: XCUIApplication) {
        let matches = app.cells.matching(NSPredicate(format: "label BEGINSWITH %@", contactName))
        if matches.firstMatch.waitForExistence(timeout: 3),
           let contact = matches.allElementsBoundByIndex.first(where: \.isHittable) {
            contact.tap()
            return
        }
        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5), app.debugDescription)
        search.tap()
        search.typeText("XRack")
        let visible = XCTNSPredicateExpectation(
            predicate: NSPredicate { _, _ in matches.allElementsBoundByIndex.contains(where: \.isHittable) },
            object: nil
        )
        XCTAssertEqual(XCTWaiter.wait(for: [visible], timeout: 6), .completed, app.debugDescription)
        guard let contact = matches.allElementsBoundByIndex.first(where: \.isHittable) else {
            XCTFail("The contact picker did not show the fixture")
            return
        }
        contact.tap()
    }

    @MainActor
    private func seedContact() {
        continueAfterFailure = false
        let contacts = XCUIApplication(bundleIdentifier: "com.apple.MobileAddressBook")
        contacts.launch()
        if contacts.staticTexts[contactName].firstMatch.waitForExistence(timeout: 2) { return }
        let search = contacts.searchFields.firstMatch
        if search.waitForExistence(timeout: 5) {
            search.tap()
            search.typeText("XRack")
            if contacts.staticTexts[contactName].waitForExistence(timeout: 2) { return }
            if contacts.buttons["Cancel"].exists { contacts.buttons["Cancel"].tap() }
        }
        let add = contacts.buttons.matching(
            NSPredicate(format: "label IN %@", ["Add", "New Contact", "Add Contact"])
        ).firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 10), contacts.debugDescription)
        add.tap()
        let first = contacts.textFields["First name"]
        XCTAssertTrue(first.waitForExistence(timeout: 8), contacts.debugDescription)
        first.tap()
        first.typeText("XRack")
        let last = contacts.textFields["Last name"]
        last.tap()
        last.typeText("Picker Fixture")
        let addPhone = contacts.descendants(matching: .any)
            .matching(NSPredicate(format: "label ==[c] %@", "add phone")).firstMatch
        addPhone.tap()
        let phoneField = contacts.textFields.matching(
            NSPredicate(format: "placeholderValue ==[c] %@", "Phone")
        ).firstMatch
        XCTAssertTrue(phoneField.waitForExistence(timeout: 8), contacts.debugDescription)
        phoneField.tap()
        phoneField.typeText(phone)
        let addEmail = contacts.descendants(matching: .any)
            .matching(NSPredicate(format: "label ==[c] %@", "add email")).firstMatch
        addEmail.tap()
        let emailField = contacts.textFields.matching(
            NSPredicate(format: "placeholderValue ==[c] %@", "Email")
        ).firstMatch
        XCTAssertTrue(emailField.waitForExistence(timeout: 8), contacts.debugDescription)
        emailField.tap()
        emailField.typeText(email)
        contacts.buttons["Done"].tap()
        XCTAssertTrue(contacts.staticTexts[contactName].firstMatch.waitForExistence(timeout: 8), contacts.debugDescription)
    }
}
