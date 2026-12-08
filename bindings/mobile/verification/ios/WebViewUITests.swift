import XCTest

final class WebViewUITests: XCTestCase {
    @MainActor func testAnchoredWebViewMessagesAndPopup() {
        let app = XCUIApplication()
        app.launchArguments = ["--sdk-web-view", "http://127.0.0.1:37831/index.html"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Webpage ready"].waitForExistence(timeout: 18), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Web view visible"].exists, app.debugDescription)
        app.buttons["Send to webpage"].tap()
        XCTAssertTrue(app.staticTexts["Web reply: 你好 🌐"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Open XRack popup"].tap()
        XCTAssertTrue(app.staticTexts["Popup hides web"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Dismiss popup"].tap()
        XCTAssertTrue(app.staticTexts["Web view visible"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Close webpage"].tap()
        XCTAssertTrue(app.staticTexts["Webpage closed"].waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Web view hidden"].exists, app.debugDescription)
    }
}
