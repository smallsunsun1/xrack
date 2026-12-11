import XCTest

final class VideoPickerUITests: XCTestCase {
    @MainActor func testSwiftSDKPlaysPickedVideo() {
        let app = XCUIApplication()
        select(in: app)
        XCTAssertTrue(app.staticTexts["Video selected"].waitForExistence(timeout: 18), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 20), app.debugDescription)
        app.buttons["Play"].tap()
        XCTAssertTrue(app.staticTexts["Playing video"].waitForExistence(timeout: 8), app.debugDescription)
    }

    @MainActor func testSwiftSDKRejectsVideoOverBudget() {
        let app = XCUIApplication()
        app.launchArguments = ["--tiny-video-budget"]
        select(in: app)
        XCTAssertTrue(app.staticTexts["Video import failed"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertFalse(app.buttons["Play"].isEnabled)
    }

    @MainActor private func select(in app: XCUIApplication) {
        continueAfterFailure = false
        app.launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let choose = app.buttons["Choose video"]
        XCTAssertTrue(choose.waitForExistence(timeout: 18), app.debugDescription)
        choose.tap()
        let notice = app.otherElements.matching(
            NSPredicate(format: "label BEGINSWITH %@", "Private Access to Photos")
        ).firstMatch
        if notice.waitForExistence(timeout: 3) { notice.buttons["Close"].tap() }
        let movie = app.images.matching(NSPredicate(format: "label BEGINSWITH[c] %@", "Video,")).firstMatch
        XCTAssertTrue(movie.waitForExistence(timeout: 15), app.debugDescription)
        movie.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    }
}
