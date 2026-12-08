import XCTest

final class CompositionHostUITests: XCTestCase {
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
