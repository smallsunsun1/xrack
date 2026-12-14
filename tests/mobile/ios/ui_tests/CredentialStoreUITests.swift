import XCTest

final class CredentialStoreUITests: XCTestCase {
    @MainActor
    func testWriteReplaceReadAfterRelaunchAndRemove() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--credentials"]
        app.launch()
        defer { app.terminate() }

        func expect(_ button: String, _ status: String) {
            let action = app.buttons[button]
            XCTAssertTrue(action.waitForExistence(timeout: 12), app.debugDescription)
            action.tap()
            XCTAssertTrue(app.staticTexts[status].waitForExistence(timeout: 8), app.debugDescription)
        }

        expect("Remove credential", "Credential removed")
        expect("Read credential", "No credential saved")
        expect("Save sample", "Sample saved")
        expect("Read credential", "Sample credential found")
        expect("Replace sample", "Replacement saved")
        app.terminate()
        app.launch()
        expect("Read credential", "Replacement credential found")
        expect("Remove credential", "Credential removed")
        expect("Read credential", "No credential saved")
        expect("Remove credential", "Credential removed")
    }
}
