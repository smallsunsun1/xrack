import XCTest

final class LocalizationUITests: XCTestCase {
    @MainActor
    func testEmbeddedAppFollowsAndOverridesSystemLanguages() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--locales", "-AppleLanguages", "(ja-JP,fr-CA,en-US)", "-AppleLocale", "fr_CA"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Opened in: fr"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.staticTexts["Préparer la commande"].exists)

        app.buttons["Add item"].tap()
        XCTAssertTrue(app.staticTexts["Items: 1"].exists)
        app.buttons["Use English"].tap()
        XCTAssertTrue(app.staticTexts["Prepare the order"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Total: 1,234.50"].exists)
        app.buttons["Follow system"].tap()
        XCTAssertTrue(app.staticTexts["Préparer la commande"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Items: 1"].exists)
    }
}
