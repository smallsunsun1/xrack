import XCTest

final class PhotoLibraryUITests: XCTestCase {
    @MainActor
    func testSaveAndReadBackThroughSystemPicker() {
        let app = requestAddPermission(grant: true)
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Image saved to Photos"].waitForExistence(timeout: 12), app.debugDescription)
        app.buttons["Check gallery copy"].tap()

        let photos = app.images.matching(NSPredicate(
            format: "label BEGINSWITH[c] %@ OR label BEGINSWITH %@", "Photo,", "照片"
        ))
        let asset = photos.firstMatch
        XCTAssertTrue(asset.waitForExistence(timeout: 15), app.debugDescription)
        asset.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.staticTexts["Gallery copy verified"].waitForExistence(timeout: 15), app.debugDescription)
    }

    @MainActor
    func testDenialKeepsTheCopyUnavailable() {
        let app = requestAddPermission(grant: false)
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Photo library access denied."].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertFalse(app.buttons["Check gallery copy"].isEnabled)
    }

    @MainActor
    private func requestAddPermission(grant: Bool) -> XCUIApplication {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.resetAuthorizationStatus(for: .photos)
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        let save = app.buttons["Save image to Photos"]
        XCTAssertTrue(save.waitForExistence(timeout: 15), app.debugDescription)
        save.tap()
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let labels = grant ? ["OK", "Allow", "Add Photos Only", "好", "允许", "仅添加照片"] : ["Don’t Allow", "Don't Allow", "不允许"]
        let action = system.alerts.buttons.matching(NSPredicate(format: "label IN %@", labels)).firstMatch
        XCTAssertTrue(action.waitForExistence(timeout: 12), system.debugDescription)
        action.tap()
        if !action.waitForNonExistence(timeout: 2) { action.tap() }
        return app
    }
}
