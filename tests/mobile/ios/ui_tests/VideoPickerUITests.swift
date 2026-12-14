import XCTest

final class VideoPickerUITests: XCTestCase {
    @MainActor func testRecordingWithoutSystemCameraLeavesPickerAvailable() {
        let app = XCUIApplication()
        app.launch()
        let record = app.buttons["Record video"]
        XCTAssertTrue(record.waitForExistence(timeout: 18), app.debugDescription)
        record.tap()
        XCTAssertTrue(
            app.staticTexts["The system camera does not support video recording."].waitForExistence(timeout: 12),
            app.debugDescription
        )
        XCTAssertTrue(app.buttons["Choose video"].isEnabled)
        XCTAssertFalse(app.buttons["Save copy"].isEnabled)
    }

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

    @MainActor func testSwiftSDKSavesVideoAndReopensCopy() {
        let app = XCUIApplication()
        app.resetAuthorizationStatus(for: .photos)
        let before = select(in: app)
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 20), app.debugDescription)
        app.buttons["Save copy"].tap()
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let alert = system.alerts.firstMatch
        if alert.waitForExistence(timeout: 15) {
            let allow = alert.buttons.matching(
                NSPredicate(format: "label IN %@", ["Allow", "OK", "Add Photos Only", "允许", "好", "仅添加照片"])
            ).firstMatch
            XCTAssertTrue(allow.exists, alert.debugDescription)
            allow.tap()
            if !allow.waitForNonExistence(timeout: 2) { allow.tap() }
        }
        XCTAssertTrue(
            app.staticTexts["Video saved to Photos"].waitForExistence(timeout: 15),
            "\(app.debugDescription)\n\(system.debugDescription)"
        )

        let saved = openVideos(in: app)
        XCTAssertTrue(saved.element(boundBy: before).waitForExistence(timeout: 12), app.debugDescription)
        saved.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.staticTexts["Video selected"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Video ready"].waitForExistence(timeout: 15), app.debugDescription)
        app.buttons["Play"].tap()
        XCTAssertTrue(app.staticTexts["Playing video"].waitForExistence(timeout: 8), app.debugDescription)
    }

    @MainActor @discardableResult
    private func select(in app: XCUIApplication) -> Int {
        continueAfterFailure = false
        app.launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let videos = openVideos(in: app)
        let count = videos.count
        videos.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        return count
    }

    @MainActor private func openVideos(in app: XCUIApplication) -> XCUIElementQuery {
        let choose = app.buttons["Choose video"]
        XCTAssertTrue(choose.waitForExistence(timeout: 18), app.debugDescription)
        choose.tap()
        let notice = app.otherElements.matching(
            NSPredicate(format: "label BEGINSWITH %@", "Private Access to Photos")
        ).firstMatch
        if notice.waitForExistence(timeout: 3) { notice.buttons["Close"].tap() }
        let videos = app.images.matching(NSPredicate(format: "label BEGINSWITH[c] %@", "Video,"))
        XCTAssertTrue(videos.firstMatch.waitForExistence(timeout: 15), app.debugDescription)
        return videos
    }
}
