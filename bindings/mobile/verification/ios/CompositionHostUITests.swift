import XCTest

final class CompositionHostUITests: XCTestCase {
    @MainActor func testSwiftUIKeyboardLayoutKeepsDraftAndSubmitDuringHostResize() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--composition-keyboard", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        let draft = app.descendants(matching: .any)["Embedded draft"].firstMatch
        let submit = app.buttons["Save embedded draft"]
        let keyboard = app.keyboards.firstMatch
        let onboarding = app.buttons["Continue"]
        func key(_ label: String) -> XCUIElement {
            keyboard.keys.matching(NSPredicate(format: "label ==[c] %@", label)).firstMatch
        }
        XCTAssertTrue(draft.waitForExistence(timeout: 20), app.debugDescription)
        draft.tap()
        let keyboardOrOnboarding = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            key("q").isHittable || onboarding.isHittable
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [keyboardOrOnboarding], timeout: 12), .completed, app.debugDescription)
        if onboarding.isHittable { onboarding.tap() }
        for letter in ["m", "e", "i"] {
            let letterKey = key(letter)
            XCTAssertTrue(letterKey.waitForExistence(timeout: 5))
            XCTAssertTrue(letterKey.isHittable, app.debugDescription)
            letterKey.tap()
        }
        let entered = try? XCTUnwrap(draft.value as? String)
        XCTAssertEqual(entered?.lowercased(), "mei")
        guard let entered else { return }
        XCTAssertTrue(submit.isHittable, app.debugDescription)
        XCTAssertLessThanOrEqual(submit.frame.maxY, keyboard.frame.minY + 2)

        app.buttons["Toggle host header"].tap()
        XCTAssertTrue(app.staticTexts["Host header visible"].waitForExistence(timeout: 5))
        XCTAssertEqual(draft.value as? String, entered)
        XCTAssertTrue(key("q").isHittable, app.debugDescription)
        XCTAssertTrue(submit.isHittable, app.debugDescription)
        XCTAssertLessThanOrEqual(submit.frame.maxY, keyboard.frame.minY + 2)
        submit.tap()
        XCTAssertTrue(app.staticTexts["Saved draft: \(entered)"].waitForExistence(timeout: 5))
    }

    @MainActor func testSwiftUIUpdateReplacementAndUnmount() {
        let app = XCUIApplication()
        app.launchArguments = ["--composition-host"]
        app.launch()

        XCTAssertTrue(app.staticTexts["Mounts: 1, releases: 0"].waitForExistence(timeout: 15), app.debugDescription)
        app.buttons["XRack increment"].tap()
        XCTAssertTrue(app.staticTexts["XRack count: 1"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["Update host label"].tap()
        XCTAssertTrue(app.staticTexts["Host label B"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["XRack count: 1"].exists)
        XCTAssertTrue(app.staticTexts["Mounts: 1, releases: 0"].exists)

        app.buttons["Replace XRack component"].tap()
        XCTAssertTrue(app.staticTexts["Mounts: 2, releases: 1"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["XRack count: 0"].exists)
        app.buttons["Toggle XRack view"].tap()
        XCTAssertTrue(app.staticTexts["Mounts: 2, releases: 2"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertFalse(app.buttons["XRack increment"].exists)
        app.buttons["Toggle XRack view"].tap()
        XCTAssertTrue(app.staticTexts["Mounts: 3, releases: 2"].waitForExistence(timeout: 5), app.debugDescription)
        app.buttons["XRack increment"].tap()
        XCTAssertTrue(app.staticTexts["XRack count: 1"].waitForExistence(timeout: 5), app.debugDescription)
    }
}
