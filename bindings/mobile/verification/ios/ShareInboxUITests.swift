import XCTest

final class ShareInboxUITests: XCTestCase {
    @MainActor
    func testFilesShareIsAvailableAfterColdLaunch() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.staticTexts["Waiting for a document"].waitForExistence(timeout: 12))
        app.terminate()

        let files = XCUIApplication(bundleIdentifier: "com.apple.DocumentsApp")
        files.launch()
        let local = files.descendants(matching: .any)["On My iPhone"].firstMatch
        for _ in 0..<4 where !local.exists {
            let browse = files.buttons["Browse"].firstMatch
            if browse.exists { browse.tap() }
        }
        XCTAssertTrue(local.waitForExistence(timeout: 10), files.debugDescription)
        local.tap()
        let folder = files.descendants(matching: .any)["XRack Share Inbox"].firstMatch
        XCTAssertTrue(folder.waitForExistence(timeout: 10), files.debugDescription)
        folder.tap()
        let fixture = files.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH %@", "XRack Share Fixture")).firstMatch
        XCTAssertTrue(fixture.waitForExistence(timeout: 10), files.debugDescription)
        fixture.press(forDuration: 1)
        let share = files.descendants(matching: .any)["Share"].firstMatch
        XCTAssertTrue(share.waitForExistence(timeout: 10), files.debugDescription)
        share.tap()

        let action = files.cells.containing(.staticText, identifier: "XRack Share Inbox").firstMatch
        if !action.waitForExistence(timeout: 3) {
            let more = files.cells["More"].firstMatch
            XCTAssertTrue(more.waitForExistence(timeout: 8), files.debugDescription)
            more.tap()
        }
        XCTAssertTrue(action.waitForExistence(timeout: 10), files.debugDescription)
        action.tap()
        let save = files.descendants(matching: .any)["Save to inbox"].firstMatch
        XCTAssertTrue(save.waitForExistence(timeout: 10), files.debugDescription)
        save.tap()
        XCTAssertTrue(save.waitForNonExistence(timeout: 10), files.debugDescription)

        app.launch()
        XCTAssertTrue(app.staticTexts["Share received"].waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["A document shared from Files"].exists)
        XCTAssertTrue(app.staticTexts["Deliveries: 1"].exists)
        app.terminate()
        app.launch()
        XCTAssertTrue(app.staticTexts["Deliveries: 0"].waitForExistence(timeout: 8))
    }
}
