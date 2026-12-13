import XCTest

final class SwiftUIBindingsUITests: XCTestCase {
    @MainActor func testBidirectionalBindings() {
        let app = XCUIApplication()
        app.launch()
        func verify(_ count: Int, _ favorite: String) {
            for text in ["Native \(count) · \(favorite)", "Derived \(2 * count)", "XRack \(count) · \(favorite)"] {
                XCTAssertTrue(app.staticTexts[text].waitForExistence(timeout: 8), app.debugDescription)
            }
        }
        verify(0, "Regular")
        app.buttons["Native increment"].tap()
        verify(1, "Regular")
        app.buttons["XRack increment"].tap()
        verify(2, "Regular")
        app.switches["Native favorite"].coordinate(withNormalizedOffset: CGVector(dx: 0.94, dy: 0.5)).tap()
        verify(2, "Starred")
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "SwiftUI and XRack shared state"
        screenshot.lifetime = .keepAlways
        add(screenshot)
        app.buttons["XRack favorite"].tap()
        verify(2, "Regular")
        app.buttons["Revert write"].tap()
        verify(2, "Regular")
        app.buttons["Replace component"].tap()
        verify(0, "Regular")
        app.buttons["XRack favorite"].tap()
        verify(0, "Starred")
    }
}
