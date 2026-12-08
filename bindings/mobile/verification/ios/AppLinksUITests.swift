import XCTest

final class AppLinksUITests: XCTestCase {
    @MainActor
    func testSystemLinkColdAndWarmDeliveryAndExternalTargets() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        let system = XCUIDevice.shared.system
        app.launch()
        XCTAssertTrue(app.staticTexts["No link opened"].waitForExistence(timeout: 15), app.debugDescription)
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 8))
        defer { app.terminate() }

        func openOrder(_ id: Int, note: String) throws {
            var link = URLComponents()
            link.scheme = "xrack-sdk-links"
            link.host = "orders"
            link.path = "/\(id)"
            link.queryItems = [URLQueryItem(name: "note", value: note)]
            system.open(try XCTUnwrap(link.url))
        }

        try openOrder(42, note: "现场 A&复核")
        XCTAssertTrue(app.staticTexts["Order 42: 现场 A&复核"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Link deliveries: 1"].exists)
        try openOrder(43, note: "next order")
        XCTAssertTrue(app.staticTexts["Order 43: next order"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Link deliveries: 2"].exists)

        app.buttons["Open unhandled link"].tap()
        XCTAssertTrue(app.staticTexts["No app could open the link"].waitForExistence(timeout: 8))
        app.buttons["Try blocked link"].tap()
        XCTAssertTrue(app.staticTexts["Link was rejected"].waitForExistence(timeout: 8))

        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        app.buttons["Open app settings"].tap()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 12))
        app.activate()
        XCTAssertTrue(app.staticTexts["System accepted the request"].waitForExistence(timeout: 8))

        let safari = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        app.buttons["Open browser"].tap()
        XCTAssertTrue(safari.wait(for: .runningForeground, timeout: 12))
        app.activate()
        XCTAssertTrue(app.staticTexts["Link deliveries: 2"].exists)
    }
}
