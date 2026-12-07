import XCTest

final class DocumentHandoffUITests: XCTestCase {
    @MainActor
    func testSystemOpensDocumentInStandaloneApp() {
        let receiver = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-documents")
        continueAfterFailure = false
        receiver.terminate()
        let sender = XCUIApplication()
        sender.launchArguments = ["--send-document"]
        for deliveries in 1...2 {
            // Start a fresh sharing session while the receiving app keeps running.
            sender.launch()
            let open = sender.buttons["Open note in another app"]
            XCTAssertTrue(open.waitForExistence(timeout: 10))
            XCTAssertTrue(open.isHittable)
            open.tap()
            let handler = sender.descendants(matching: .any).matching(NSPredicate(
                format: "label CONTAINS %@", "XRack Documents"
            )).firstMatch
            XCTAssertTrue(handler.waitForExistence(timeout: 10))
            handler.tap()
            XCTAssertTrue(receiver.staticTexts["Hello from UIKit"].waitForExistence(timeout: 20))
            XCTAssertTrue(receiver.staticTexts["Deliveries: \(deliveries)"].waitForExistence(timeout: 5))
        }
    }
}
