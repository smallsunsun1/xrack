import Vision
import XCTest

final class ShareSheetUITests: XCTestCase {
    @MainActor
    func testAnchoredShareSheetCancelsAndCopiesText() {
        continueAfterFailure = false
        let app = launchFixture()
        app.buttons["Share documents"].tap()
        waitForSheet(app)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.03, dy: 0.08)).tap()
        XCTAssertTrue(app.staticTexts["Share canceled"].waitForExistence(timeout: 10), app.debugDescription)

        app.buttons["Share text"].tap()
        waitForSheet(app)
        let copy = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Copy")).firstMatch
        XCTAssertTrue(copy.waitForExistence(timeout: 10), app.debugDescription)
        copy.tap()
        XCTAssertTrue(app.staticTexts["Share confirmed"].waitForExistence(timeout: 10), app.debugDescription)

        app.buttons["Share with small budget"].tap()
        XCTAssertTrue(app.staticTexts["Share failed"].waitForExistence(timeout: 8), app.debugDescription)
    }

    @MainActor
    func testSystemCopyReceivesBothStagedDocuments() throws {
        continueAfterFailure = false
        let app = launchFixture()
        app.buttons["Share documents"].tap()
        waitForSheet(app)
        let copy = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Copy")).firstMatch
        if copy.waitForExistence(timeout: 2) {
            copy.tap()
        } else {
            // The remote file activity list on iPad can omit its rendered buttons from accessibility.
            let screenshot = XCUIScreen.main.screenshot()
            let pixels = try XCTUnwrap(screenshot.image.cgImage)
            let request = VNRecognizeTextRequest()
            request.recognitionLevel = .fast
            request.recognitionLanguages = ["en-US"]
            try VNImageRequestHandler(cgImage: pixels).perform([request])
            let label = try XCTUnwrap(request.results?.first { $0.topCandidates(1).first?.string == "Copy" })
            app.coordinate(withNormalizedOffset: CGVector(dx: label.boundingBox.midX, dy: 1 - label.boundingBox.midY)).tap()
        }
        XCTAssertTrue(app.staticTexts["Copied both documents"].waitForExistence(timeout: 15), app.debugDescription)
    }

    @MainActor
    private func launchFixture() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["--share-sheet", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Ready to share"].waitForExistence(timeout: 20))
        return app
    }

    @MainActor
    private func waitForSheet(_ app: XCUIApplication) {
        XCTAssertTrue(app.otherElements["ActivityListView"].firstMatch.waitForExistence(timeout: 12), app.debugDescription)
    }
}
