import XCTest

final class AppShortcutsUITests: XCTestCase {
    @MainActor
    func testEmbeddedShortcuts() {
        verifyShortcuts(in: XCUIApplication(), appName: "XRack SDK Orders")
    }

    @MainActor
    func testStandaloneShortcuts() throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["XRACK_TEST_STANDALONE_SHORTCUTS"] == "1",
            "Enable this test after installing //examples/mobile-quick-actions:ios_app."
        )
        verifyShortcuts(in: XCUIApplication(bundleIdentifier: "dev.xrack.quick-actions"), appName: "XRack Orders")
    }

    @MainActor
    private func verifyShortcuts(in app: XCUIApplication, appName: String) {
        continueAfterFailure = false
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        app.launch()
        defer { app.terminate() }
        let publish = app.buttons["Publish shortcuts"]
        XCTAssertTrue(publish.waitForExistence(timeout: 15), app.debugDescription)
        publish.tap()
        XCTAssertTrue(app.staticTexts["Quick actions installed"].waitForExistence(timeout: 8))

        func openMenu() {
            XCUIDevice.shared.press(.home)
            let icons = springboard.icons.matching(identifier: appName)
            for swipe in [{ springboard.swipeLeft() }, { springboard.swipeRight() }] {
                for _ in 0..<5 {
                    if let icon = icons.allElementsBoundByIndex.first(where: \.isHittable) {
                        icon.press(forDuration: 0.8)
                        return
                    }
                    swipe()
                }
            }
            XCTFail("Could not find the icon for \(appName) on the Home Screen. \(springboard.debugDescription)")
        }

        func openOrder(_ id: Int, note: String, deliveries: Int) {
            openMenu()
            let entry = springboard.buttons["Review order \(id)"].firstMatch
            XCTAssertTrue(entry.waitForExistence(timeout: 8), springboard.debugDescription)
            entry.tap()
            let order = app.staticTexts["Order \(id): \(note)"]
            XCTAssertTrue(order.waitForExistence(timeout: 15), app.debugDescription)
            XCTAssertTrue(app.staticTexts["Link deliveries: \(deliveries)"].exists)
        }

        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 8))
        openOrder(42, note: "quick review", deliveries: 1)
        openOrder(43, note: "next order", deliveries: 2)

        app.buttons["Remove shortcuts"].tap()
        XCTAssertTrue(app.staticTexts["Quick actions cleared"].waitForExistence(timeout: 8))
        openMenu()
        XCTAssertFalse(springboard.buttons["Review order 42"].exists)
        XCTAssertFalse(springboard.buttons["Review order 43"].exists)
    }
}
