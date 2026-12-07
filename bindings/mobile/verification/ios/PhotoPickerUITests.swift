import XCTest

final class PhotoPickerUITests: XCTestCase {
    @MainActor
    func testSystemPhotoPickerPreservesOrderAndPreviousSelection() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--photo-picker", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let open = app.buttons["Pick photos"]
        XCTAssertTrue(open.waitForExistence(timeout: 20))

        open.tap()
        let cancel = app.buttons["Cancel"]
        XCTAssertTrue(cancel.waitForExistence(timeout: 10), app.debugDescription)
        dismissNotice(app)
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Photo selection canceled"].waitForExistence(timeout: 8))

        open.tap()
        let photos = app.images.matching(NSPredicate(format: "label BEGINSWITH[c] %@", "Photo,"))
        XCTAssertTrue(photos.element(boundBy: 1).waitForExistence(timeout: 12), app.debugDescription)
        photos.element(boundBy: 1).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        photos.element(boundBy: 0).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        tryAdd(app)
        XCTAssertTrue(app.staticTexts["Imported 2 photos"].waitForExistence(timeout: 20), app.debugDescription)
        let sizes = app.staticTexts["48x48 | 64x48"]
        XCTAssertTrue(sizes.exists, app.debugDescription)

        app.buttons["Pick with small budget"].tap()
        XCTAssertTrue(photos.firstMatch.waitForExistence(timeout: 10))
        photos.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        tryAdd(app)
        XCTAssertTrue(app.staticTexts["Photo import failed"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(sizes.exists)
    }

    @MainActor
    private func dismissNotice(_ app: XCUIApplication) {
        let notice = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH %@", "Private Access to Photos")).firstMatch
        if notice.waitForExistence(timeout: 3) { notice.buttons["Close"].tap() }
    }

    @MainActor
    private func tryAdd(_ app: XCUIApplication) {
        let add = app.buttons.matching(NSPredicate(format: "label BEGINSWITH[c] %@", "Add")).firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 10))
        expectation(for: NSPredicate(format: "enabled == YES AND hittable == YES"), evaluatedWith: add)
        waitForExpectations(timeout: 8)
        add.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    }
}
