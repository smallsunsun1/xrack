import UIKit
import XCTest

final class ConsumerUITests: XCTestCase {
    @MainActor
    func testEmbeddedSystemBarsUseTheOwningController() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--system-bars"]
        app.launch()
        let dark = app.staticTexts["Native status bar: visible, dark icons"]
        let light = app.staticTexts["Native status bar: visible, light icons"]
        XCTAssertTrue(dark.waitForExistence(timeout: 30))
        app.buttons["Use dark theme"].tap()
        XCTAssertTrue(light.waitForExistence(timeout: 5))
        app.buttons["Enter immersive mode"].tap()
        XCTAssertTrue(app.staticTexts["Native status bar: hidden"].waitForExistence(timeout: 5))
        app.buttons["Show system bars"].tap()
        XCTAssertTrue(light.waitForExistence(timeout: 5))
        app.buttons["Use light theme"].tap()
        XCTAssertTrue(dark.waitForExistence(timeout: 5))
    }

    @MainActor
    func testEmbeddedSystemBarsFollowTheOwningController() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--system-bars"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Native status bar: visible, dark icons"].waitForExistence(timeout: 30))
        app.buttons["Use dark theme"].tap()
        XCTAssertTrue(app.staticTexts["Native status bar: visible, light icons"].waitForExistence(timeout: 5))
        app.buttons["Enter immersive mode"].tap()
        XCTAssertTrue(app.staticTexts["Native status bar: hidden"].waitForExistence(timeout: 5))
        app.buttons["Show system bars"].tap()
        XCTAssertTrue(app.staticTexts["Native status bar: visible, light icons"].waitForExistence(timeout: 5))
        app.buttons["Use light theme"].tap()
        XCTAssertTrue(app.staticTexts["Native status bar: visible, dark icons"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testDocumentSDKImportsBatchAndRejectsOverflow() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--document-import"]
        app.launch()
        let openBatch = app.buttons["Import SDK batch"]
        XCTAssertTrue(openBatch.waitForExistence(timeout: 30))
        openBatch.tap()
        XCTAssertTrue(app.staticTexts["Hello once | 收到第二份文档"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Deliveries: 1"].exists)
        app.buttons["Import over limit"].tap()
        let error = app.staticTexts.matching(NSPredicate(
            format: "label BEGINSWITH %@", "Could not open documents:"
        )).firstMatch
        XCTAssertTrue(error.waitForExistence(timeout: 5))
        XCTAssertTrue(error.label.contains("byte limit"))
        XCTAssertTrue(app.staticTexts["Deliveries: 1"].exists)
        XCTAssertTrue(app.staticTexts["Hello once | 收到第二份文档"].exists)
    }

    @MainActor
    func testEmbeddedNetworkMonitorStopsOnRequest() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--network"]
        app.launch()
        let observedPath = app.staticTexts.matching(NSPredicate(
            format: "label IN %@", ["Network path: Available", "Network path: Unavailable"]
        )).firstMatch
        XCTAssertTrue(observedPath.waitForExistence(timeout: 30))
        let button = app.buttons["Stop monitoring"]
        button.tap()
        XCTAssertTrue(app.staticTexts["Monitor: Stopped"].waitForExistence(timeout: 5))
        XCTAssertFalse(button.isEnabled)
        XCTAssertTrue(observedPath.exists)
    }

    @MainActor
    func testEmbeddedHapticCallbacksReachUIKit() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--haptics"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Ready for feedback"].waitForExistence(timeout: 30))
        for (index, request) in [("Selection feedback", 0), ("Light impact", 1),
                                 ("Success feedback", 4), ("Error feedback", 6)].enumerated() {
            app.buttons[request.0].tap()
            XCTAssertTrue(app.staticTexts["Feedback count: \(index + 1)"].waitForExistence(timeout: 5))
            XCTAssertTrue(app.staticTexts["Feedback requested: \(request.1)"].exists)
        }
    }

    @MainActor
    func testNativeEmbeddingKeepsStateAcrossResize() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--consumer"]
        app.launch()
        XCTAssertTrue(app.staticTexts["XRack rendered in UIKit"].waitForExistence(timeout: 30))
        let increment = app.buttons["Increment"]
        XCTAssertTrue(increment.waitForExistence(timeout: 5))

        let set = app.buttons["Set XRack count to 10"]
        let read = app.buttons["Read XRack count"]
        set.tap()
        app.buttons["Activate XRack increment"].tap()
        XCTAssertTrue(app.staticTexts["XRack accessibility action accepted"].waitForExistence(timeout: 5))
        read.tap()
        XCTAssertTrue(app.staticTexts["XRack count: 11"].waitForExistence(timeout: 5))

        let heightBefore = read.frame.minY
        app.buttons["Resize XRack view"].tap()
        XCTAssertTrue(app.staticTexts["XRack resized"].waitForExistence(timeout: 5))
        XCTAssertEqual(heightBefore - read.frame.minY, 60, accuracy: 1)
        increment.tap()
        read.tap()
        XCTAssertTrue(app.staticTexts["XRack count: 12"].waitForExistence(timeout: 5))

        app.buttons["Reattach XRack view"].tap()
        XCTAssertTrue(app.staticTexts["XRack reattached"].waitForExistence(timeout: 5))
        XCTAssertTrue(increment.waitForExistence(timeout: 5))
        increment.tap()
        read.tap()
        XCTAssertTrue(app.staticTexts["XRack count: 13"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testEmbeddedViewTracksHostAppearanceWithoutRemounting() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--appearance"]
        app.launch()
        let toggle = app.buttons["Change host traits"]
        let inherited = app.staticTexts["System direction"]
        let explicit = app.staticTexts["Explicit left to right"]
        XCTAssertTrue(inherited.waitForExistence(timeout: 30))
        XCTAssertTrue(toggle.isHittable)
        toggle.tap()
        toggle.tap()
        let initial = inherited.frame
        let explicitStart = explicit.frame.minX
        app.buttons["Change width"].tap()
        toggle.tap()
        let updated = NSPredicate { _, _ in
            inherited.frame.minX > initial.minX + 20 && inherited.frame.width > initial.width
        }
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: updated, object: nil)], timeout: 5), .completed)
        XCTAssertEqual(explicit.frame.minX, explicitStart, accuracy: 1)
        XCTAssertTrue(app.buttons["Reset width"].exists)
    }

    @MainActor
    func testEmbeddedEditorCommitsMarkedTextOnce() {
        verifyMarkedTextCommit()
    }

    @MainActor
    func testEmbeddedEditorCommitsWhileUIKitMarkedBufferIsCleared() {
        verifyMarkedTextCommit(arguments: ["--ime-cleared-mark"])
    }

    @MainActor
    private func verifyMarkedTextCommit(arguments: [String] = []) {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--consumer"] + arguments
        app.launch()
        XCTAssertTrue(app.staticTexts["XRack rendered in UIKit"].waitForExistence(timeout: 30))
        let editor = app.descendants(matching: .any)["Embedded input"].firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 5))
        editor.tap()
        let probe = app.buttons["Probe XRack input method"]
        XCTAssertTrue(probe.isHittable)
        probe.tap()
        XCTAssertTrue(app.staticTexts["XRack input method passed"].waitForExistence(timeout: 5),
                      app.staticTexts.allElementsBoundByIndex.map(\.label).joined(separator: "; "))
        XCTAssertEqual(editor.value as? String, "a你好cd")
    }

    @MainActor
    func testNativeCallbackCanReturnValueAndUpdateComponent() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--consumer"]
        app.launch()
        XCTAssertTrue(app.staticTexts["XRack rendered in UIKit"].waitForExistence(timeout: 30))
        app.buttons["Probe XRack host bridge"].tap()
        XCTAssertTrue(app.staticTexts["XRack host bridge passed"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Orders: 第三🚀 (2)"].waitForExistence(timeout: 5))
        app.buttons["Increment"].tap()
        XCTAssertTrue(app.staticTexts["Host confirmed 订单🚀"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testNativePinchAndRotationDeliverTwoContacts() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--gestures"]
        app.launch()
        XCTAssertTrue(app.staticTexts["XRack rendered in UIKit"].waitForExistence(timeout: 30))
        let surface = app.descendants(matching: .any)["Gesture surface"].firstMatch
        XCTAssertTrue(surface.waitForExistence(timeout: 5))
        surface.pinch(withScale: 1.6, velocity: 1.0)
        XCTAssertTrue(app.staticTexts["Gestures: 1/1/0"].waitForExistence(timeout: 5))
        surface.rotate(.pi / 3, withVelocity: 1.0)
        XCTAssertTrue(app.staticTexts["Gestures: 2/2/0"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Pinch observed · Rotation observed"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Contacts: 0/0  Taps: 0"].exists)
        app.buttons["Tap probe"].tap()
        XCTAssertTrue(app.staticTexts["Contacts: 0/0  Taps: 1"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testInsetsTrackKeyboardAndRotationWithoutDoublePadding() {
        continueAfterFailure = false
        let device = XCUIDevice.shared
        let original = device.orientation
        defer { device.orientation = original == .unknown ? .portrait : original }
        device.orientation = .portrait
        let app = XCUIApplication()
        app.launchArguments = ["--geometry"]
        app.launch()
        let top = app.staticTexts["Safe top"]
        let bottom = app.buttons["Safe bottom"]
        XCTAssertTrue(top.waitForExistence(timeout: 30))
        XCTAssertTrue(bottom.waitForExistence(timeout: 5))
        let safeArea = app.descendants(matching: .any)["uikit-safe-area"].firstMatch
        XCTAssertTrue(safeArea.waitForExistence(timeout: 5))
        let topBefore = top.frame
        let bottomBefore = bottom.frame
        XCTAssertEqual(topBefore.minY, safeArea.frame.minY + 8, accuracy: 2)
        XCTAssertEqual(bottomBefore.maxY, safeArea.frame.maxY - 8, accuracy: 2)

        app.descendants(matching: .any)["Geometry input"].firstMatch.tap()
        let keyboard = app.keyboards.firstMatch
        XCTAssertTrue(keyboard.waitForExistence(timeout: 10))
        let keyboardTop = keyboard.frame.minY
        let aboveKeyboard = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            bottom.frame.maxY <= keyboardTop + 2 && bottom.frame.maxY < bottomBefore.maxY - 80
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [aboveKeyboard], timeout: 8), .completed)

        app.terminate()
        app.launchArguments = ["--geometry", "--geometry-safe-host"]
        app.launch()
        XCTAssertTrue(top.waitForExistence(timeout: 30))
        XCTAssertEqual(top.frame.minY, topBefore.minY, accuracy: 2)
        XCTAssertEqual(bottom.frame.maxY, bottomBefore.maxY, accuracy: 2)

        let portraitBounds = safeArea.frame
        let rotate = app.buttons["Rotate UIKit scene"]
        rotate.tap()
        let rotated = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            let native = safeArea.frame
            return abs(native.width - portraitBounds.width) > 2
                && abs(top.frame.minX - native.minX - 8) <= 2
                && abs(bottom.frame.maxX - native.maxX + 8) <= 2
        }, object: nil)
        let result = XCTWaiter.wait(for: [rotated], timeout: 10)
        XCTAssertEqual(result, .completed,
                       "UIKit bounds: \(portraitBounds) → \(safeArea.frame); \(rotate.value ?? "")")
    }

    @MainActor
    func testLongPressTextMenuCutsAndPastesThroughUIKit() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--edit-menu"]
        app.launch()
        let source = app.descendants(matching: .any)["Menu source"].firstMatch
        XCTAssertTrue(source.waitForExistence(timeout: 30))
        let point = CGVector(dx: 0.06, dy: 0.5)
        source.tap()
        source.coordinate(withNormalizedOffset: point).press(forDuration: 0.7)
        let cut = app.descendants(matching: .any)["Cut"].firstMatch
        XCTAssertTrue(cut.waitForExistence(timeout: 5))
        cut.tap()
        XCTAssertTrue(app.staticTexts["Source: [ beta]"].waitForExistence(timeout: 5))

        let target = app.descendants(matching: .any)["Paste destination"].firstMatch
        target.tap()
        target.coordinate(withNormalizedOffset: point).press(forDuration: 0.7)
        let paste = app.descendants(matching: .any)["Paste"].firstMatch
        XCTAssertTrue(paste.waitForExistence(timeout: 5))
        paste.tap()
        XCTAssertTrue(app.staticTexts["Pasted: [alpha]"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testSavedSceneRestoresDraftAndStackInANewProcess() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--restore-state", "--fresh-scene-state"]
        app.launch()
        let fresh = app.staticTexts["Fresh iOS scene"]
        XCTAssertTrue(fresh.waitForExistence(timeout: 30))
        let originalProcess = fresh.identifier
        XCTAssertTrue(originalProcess.hasPrefix("xrack-restoration-"))
        app.buttons["Prepare draft"].tap()
        XCTAssertTrue(app.staticTexts["Restoration details"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Transient: 1"].exists)
        background(app)
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))

        app.launchArguments = ["--restore-state"]
        app.launch()
        let restored = app.staticTexts["iOS scene restored"]
        XCTAssertTrue(restored.waitForExistence(timeout: 30))
        XCTAssertTrue(restored.identifier.hasPrefix("xrack-restoration-"))
        XCTAssertNotEqual(originalProcess, restored.identifier)
        XCTAssertTrue(app.staticTexts["Draft: [草稿🚀]"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Saved count: 17"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 0"].exists)
        XCTAssertTrue(app.staticTexts["Orders: 1"].exists)
        XCTAssertTrue(app.staticTexts["Restoration details"].exists)
    }

    @MainActor
    func testLiveSceneResumesWithExistingComponent() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--restore-state", "--fresh-scene-state"]
        app.launch()
        let fresh = app.staticTexts["Fresh iOS scene"]
        XCTAssertTrue(fresh.waitForExistence(timeout: 30))
        let instance = fresh.identifier
        app.buttons["Prepare draft"].tap()
        XCTAssertTrue(app.staticTexts["Transient: 1"].waitForExistence(timeout: 5))

        background(app)
        app.activate()
        XCTAssertTrue(fresh.waitForExistence(timeout: 15))
        XCTAssertEqual(instance, fresh.identifier)
        XCTAssertTrue(app.staticTexts["Restoration details"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 1"].exists)
        app.buttons["Prepare draft"].tap()
        XCTAssertTrue(app.staticTexts["Transient: 2"].waitForExistence(timeout: 5))
    }

    @MainActor
    private func background(_ app: XCUIApplication) {
        XCUIApplication(bundleIdentifier: "com.apple.Preferences").activate()
        let backgrounded = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [backgrounded], timeout: 15), .completed)
    }

    @MainActor
    func testIPadWorkspaceWindowsKeepIndependentInputAndState() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else {
            throw XCTSkip("This scenario opens two real iPad window scenes.")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--windows", "--fresh-scene-state"]
        app.launch()
        let windowA = app.staticTexts["Workspace A"]
        XCTAssertTrue(windowA.waitForExistence(timeout: 30))
        let identityA = windowA.identifier
        app.buttons["Increment A"].tap()
        app.descendants(matching: .any)["A input"].firstMatch.tap()
        app.buttons["Commit A draft"].tap()
        XCTAssertTrue(app.staticTexts["A count: 1"].waitForExistence(timeout: 5))
        let draftA = app.staticTexts.matching(NSPredicate(format: "label ==[c] %@", "A draft: [alpha]")).firstMatch
        XCTAssertTrue(draftA.waitForExistence(timeout: 5), app.staticTexts.allElementsBoundByIndex.map(\.label).joined(separator: ", "))
        let enteredA = draftA.label

        app.buttons["Show window B"].tap()
        let windowB = app.staticTexts["Workspace B"]
        XCTAssertTrue(windowB.waitForExistence(timeout: 15))
        let identityB = windowB.identifier
        XCTAssertNotEqual(identityA, identityB)
        XCTAssertTrue(app.staticTexts["B count: 0"].exists)
        XCTAssertTrue(app.staticTexts["B draft: []"].exists)
        app.buttons["Increment B"].tap()
        app.buttons["Increment B"].tap()
        app.descendants(matching: .any)["B input"].firstMatch.tap()
        app.buttons["Commit B draft"].tap()
        XCTAssertTrue(app.staticTexts["B count: 2"].waitForExistence(timeout: 5))
        let draftB = app.staticTexts.matching(NSPredicate(format: "label ==[c] %@", "B draft: [beta]")).firstMatch
        XCTAssertTrue(draftB.waitForExistence(timeout: 5), app.staticTexts.allElementsBoundByIndex.map(\.label).joined(separator: ", "))
        let enteredB = draftB.label

        app.buttons["Show window A"].tap()
        XCTAssertTrue(windowA.waitForExistence(timeout: 15))
        XCTAssertEqual(identityA, windowA.identifier)
        XCTAssertTrue(app.staticTexts["A count: 1"].exists)
        XCTAssertTrue(app.staticTexts[enteredA].exists)
        app.buttons["Increment A"].tap()
        XCTAssertTrue(app.staticTexts["A count: 2"].waitForExistence(timeout: 5))

        app.buttons["Show window B"].tap()
        XCTAssertTrue(windowB.waitForExistence(timeout: 15))
        XCTAssertEqual(identityB, windowB.identifier)
        XCTAssertTrue(app.staticTexts["B count: 2"].exists)
        XCTAssertTrue(app.staticTexts[enteredB].exists)
    }

    @MainActor
    func testNativeBackDismissesOneLayerAndFallsThroughAtTheRoot() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--back"]
        app.launch()
        let details = app.buttons["Open details"]
        XCTAssertTrue(details.waitForExistence(timeout: 30))
        details.tap()
        XCTAssertTrue(app.staticTexts["Navigation details"].waitForExistence(timeout: 5))
        app.buttons["Open notice"].tap()
        XCTAssertTrue(app.buttons["Close notice"].waitForExistence(timeout: 5))
        // Exercise UIKit's accessibility escape entry point through the host.
        app.buttons["Escape probe"].tap()
        XCTAssertTrue(app.staticTexts["Leave attempts: 0"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Close notice"].exists)

        let back = app.buttons["Native Back"]
        back.tap()
        XCTAssertTrue(app.staticTexts["Leave attempts: 1"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Navigation details"].exists)
        app.buttons["Allow leaving"].tap()
        XCTAssertTrue(app.buttons["Ready to leave"].waitForExistence(timeout: 5))
        back.tap()
        XCTAssertTrue(app.staticTexts["Navigation home"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Leave attempts: 2"].exists)
        back.tap()
        XCTAssertTrue(app.navigationBars["Native navigation home"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testSelectionHandleDragUpdatesTheNativeMenuAndClipboard() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--edit-menu"]
        app.launch()
        let source = app.descendants(matching: .any)["Menu source"].firstMatch
        XCTAssertTrue(source.waitForExistence(timeout: 30))
        let word = CGVector(dx: 0.06, dy: 0.5)
        source.tap()
        source.coordinate(withNormalizedOffset: word).press(forDuration: 0.7)
        let cut = app.descendants(matching: .any)["Cut"].firstMatch
        XCTAssertTrue(cut.waitForExistence(timeout: 5))
        let before = XCTAttachment(screenshot: app.screenshot())
        before.name = "Selection before dragging"
        let knob = source.coordinate(withNormalizedOffset: CGVector(dx: 0.14, dy: 0.84))
        let expanded = source.coordinate(withNormalizedOffset: CGVector(dx: 0.40, dy: 0.84))
        knob.press(forDuration: 0.05, thenDragTo: expanded)
        let reopened = cut.waitForExistence(timeout: 5)
        if !reopened {
            add(before)
            add(XCTAttachment(screenshot: app.screenshot()))
        }
        XCTAssertTrue(reopened)
        cut.tap()
        XCTAssertTrue(app.staticTexts["Source: []"].waitForExistence(timeout: 5))

        let destination = app.descendants(matching: .any)["Paste destination"].firstMatch
        destination.tap()
        destination.coordinate(withNormalizedOffset: word).press(forDuration: 0.7)
        let paste = app.descendants(matching: .any)["Paste"].firstMatch
        XCTAssertTrue(paste.waitForExistence(timeout: 5))
        paste.tap()
        XCTAssertTrue(app.staticTexts["Pasted: [alpha beta]"].waitForExistence(timeout: 5))
    }
}
