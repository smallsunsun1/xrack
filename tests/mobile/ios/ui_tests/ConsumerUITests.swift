import UIKit
import XCTest

final class ConsumerUITests: XCTestCase {
    @MainActor
    func testStandalonePageRefreshesAfterReturningFromBackground() {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-lifecycle")
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Scene: Active"].waitForExistence(timeout: 20), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Page refreshes: 0"].exists)
        XCTAssertTrue(app.staticTexts["Power watch: 1 started, 0 stopped"].waitForExistence(timeout: 5))
        let policy = NSPredicate(format: "label IN %@", ["Power policy: Normal", "Power policy: Saving"])
        XCTAssertTrue(app.staticTexts.matching(policy).firstMatch.waitForExistence(timeout: 5))

        XCUIDevice.shared.press(.home)
        let background = NSPredicate { _, _ in
            app.state == .runningBackground || app.state == .runningBackgroundSuspended
        }
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: background, object: nil)],
                                       timeout: 10), .completed)
        app.activate()

        XCTAssertTrue(app.staticTexts["Scene: Active"].waitForExistence(timeout: 10), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Page refreshes: 1"].exists, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Power watch: 2 started, 1 stopped"].waitForExistence(timeout: 5))
        app.buttons["Stop power watch"].tap()
        XCTAssertTrue(app.staticTexts["Power watch: 2 started, 2 stopped"].waitForExistence(timeout: 5))
        XCUIDevice.shared.press(.home)
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: background, object: nil)],
                                       timeout: 10), .completed)
        app.activate()
        XCTAssertTrue(app.staticTexts["Page refreshes: 2"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Power watch off"].exists)
        XCTAssertTrue(app.staticTexts["Power watch: 2 started, 2 stopped"].exists)
    }

    @MainActor
    func testStandaloneMailRevealsShortSwipesAndRunsFullSwipes() {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-swipe")
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Swipe past 75% to act"].waitForExistence(timeout: 25), app.debugDescription)

        func swipe(_ text: String, from: CGFloat, to: CGFloat) {
            let row = app.buttons[text]
            XCTAssertTrue(row.waitForExistence(timeout: 5), app.debugDescription)
            let center = row.frame.midY / app.frame.height
            let origin = app.coordinate(withNormalizedOffset: CGVector(dx: from, dy: center))
            let destination = app.coordinate(withNormalizedOffset: CGVector(dx: to, dy: center))
            origin.press(forDuration: 0.05, thenDragTo: destination)
        }

        swipe("邮件 01 · 点击 0", from: 0.77, to: 0.45)
        XCTAssertTrue(app.buttons["Archive"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.buttons["邮件 01 · 点击 0"].exists)

        swipe("邮件 02 · 点击 0", from: 0.88, to: 0.09)
        XCTAssertTrue(app.buttons["Mail 02 · Archived · Click 0"].waitForExistence(timeout: 5), app.debugDescription)
        swipe("邮件 03 · 点击 0", from: 0.10, to: 0.90)
        XCTAssertTrue(app.buttons["邮件 03 · 已置顶 · 点击 0"].waitForExistence(timeout: 5), app.debugDescription)
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "Mail row actions"
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }

    @MainActor
    func testStandaloneLibraryKeepsReadingPositions() {
        verifyLibrary(XCUIApplication(bundleIdentifier: "dev.xrack.field-library"))
    }

    @MainActor
    func testSwiftSDKLibraryKeepsReadingPositions() {
        let app = XCUIApplication()
        app.launchArguments = ["--field-library"]
        verifyLibrary(app)
    }

    @MainActor
    private func verifyLibrary(_ app: XCUIApplication) {
        continueAfterFailure = false
        app.launch()
        defer { app.terminate() }
        func item(_ text: String) -> XCUIElement {
            let result = app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", text)).firstMatch
            XCTAssertTrue(result.waitForExistence(timeout: 8), app.debugDescription)
            return result
        }
        func swipe(_ from: CGVector, _ to: CGVector) {
            let origin = app.coordinate(withNormalizedOffset: from)
            let destination = app.coordinate(withNormalizedOffset: to)
            origin.press(forDuration: 0.05, thenDragTo: destination)
        }
        _ = item("The tide line")
        for _ in 0..<2 {
            swipe(CGVector(dx: 0.5, dy: 0.78), CGVector(dx: 0.5, dy: 0.27))
        }
        let coastY = item("Sea caves").frame.midY
        swipe(CGVector(dx: 0.85, dy: 0.5), CGVector(dx: 0.15, dy: 0.5))
        let forestStart = item("Under the canopy").frame.midY
        swipe(CGVector(dx: 0.5, dy: 0.72), CGVector(dx: 0.5, dy: 0.31))
        let forestY = item("A forest floor").frame.midY
        let originalX = item("Forest").frame.midX
        item("Move first").tap()
        XCTAssertLessThan(item("Forest").frame.midX, originalX)
        XCTAssertEqual(item("A forest floor").frame.midY, forestY, accuracy: 1)
        swipe(CGVector(dx: 0.85, dy: 0.5), CGVector(dx: 0.15, dy: 0.5))
        XCTAssertEqual(item("Sea caves").frame.midY, coastY, accuracy: 1)
        swipe(CGVector(dx: 0.15, dy: 0.5), CGVector(dx: 0.85, dy: 0.5))
        XCTAssertEqual(item("A forest floor").frame.midY, forestY, accuracy: 1)
        item("Forest").tap()
        XCTAssertEqual(item("Under the canopy").frame.midY, forestStart, accuracy: 1)
        item("Coast").tap()
        XCTAssertEqual(item("Sea caves").frame.midY, coastY, accuracy: 1)

        for layout in ["Top tabs", "Stacked pages"] {
            item("Page layout").tap()
            item(layout).tap()
            item("Coast").tap()
            let startY = item("The tide line").frame.midY
            for _ in 0..<2 {
                swipe(CGVector(dx: 0.5, dy: 0.78), CGVector(dx: 0.5, dy: 0.31))
            }
            let position = item("Sea caves").frame.midY
            item("Hills").tap()
            _ = item("Above the clouds")
            item("Coast").tap()
            XCTAssertEqual(item("Sea caves").frame.midY, position, accuracy: 1)
            item("Coast").tap()
            XCTAssertEqual(item("The tide line").frame.midY, startY, accuracy: 1)
        }
    }

    @MainActor
    func testStandaloneAdaptiveReportsKeepsTheDetailAcrossRotation() {
        verifyAdaptiveReports(XCUIApplication(bundleIdentifier: "dev.xrack.mobile-adaptive"), arguments: [])
    }

    @MainActor
    func testSwiftSDKAdaptiveReportsKeepsTheDetailAcrossRotation() {
        verifyAdaptiveReports(XCUIApplication(), arguments: ["--adaptive-reports"])
    }

    @MainActor
    func testStandaloneAdaptiveReportsOpensInTwoPanesOnIPad() throws {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad)
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-adaptive")
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Two panes"].waitForExistence(timeout: 25), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Select a report"].exists)
        app.buttons["Pump station"].tap()
        app.buttons["Show site information"].tap()
        XCTAssertTrue(app.staticTexts["North intake site"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Valve inspection"].isHittable)
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "Field Reports on iPad"
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }

    @MainActor
    private func verifyAdaptiveReports(_ app: XCUIApplication, arguments: [String]) {
        continueAfterFailure = false
        let device = XCUIDevice.shared
        let original = device.orientation
        defer { device.orientation = original == .unknown ? .portrait : original }
        device.orientation = .portrait
        app.launchArguments = arguments
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["One pane"].waitForExistence(timeout: 25), app.debugDescription)
        app.buttons["Pump station"].tap()
        app.buttons["Show site information"].tap()
        XCTAssertTrue(app.staticTexts["North intake site"].waitForExistence(timeout: 5))

        device.orientation = .landscapeLeft
        XCTAssertTrue(app.staticTexts["Two panes"].waitForExistence(timeout: 12), app.debugDescription)
        XCTAssertTrue(app.buttons["Pump station"].isHittable)
        XCTAssertTrue(app.staticTexts["North intake site"].exists)
        app.buttons["Valve inspection"].tap()
        XCTAssertTrue(app.staticTexts["South circuit site"].waitForExistence(timeout: 5))

        device.orientation = .portrait
        XCTAssertTrue(app.staticTexts["One pane"].waitForExistence(timeout: 12), app.debugDescription)
        XCTAssertTrue(app.staticTexts["South circuit site"].exists)
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.005, dy: 0.45))
        edge.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.72, dy: 0.45)))
        XCTAssertTrue(app.buttons["Pump station"].waitForExistence(timeout: 10), app.debugDescription)
    }

    @MainActor
    func testMotionSensorsReportSimulatorAvailability() throws {
        #if targetEnvironment(simulator)
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--motion"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Motion idle"].waitForExistence(timeout: 15))
        app.buttons["Start motion"].tap()
        XCTAssertTrue(app.staticTexts["Motion unavailable"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["The accelerometer is unavailable."].exists)
        XCTAssertTrue(app.staticTexts["The gyroscope is unavailable."].exists)
        app.buttons["Stop motion"].tap()
        XCTAssertTrue(app.staticTexts["Motion stopped"].waitForExistence(timeout: 5))
        #else
        throw XCTSkip("This test covers unavailable Core Motion sensors in the simulator.")
        #endif
    }

    @MainActor
    func testApplicationStateStoreSurvivesColdLaunchAndClearsSelectedPreferences() {
        continueAfterFailure = false
        let app = XCUIApplication()
        func launch(reset: Bool = false, peer: Bool = false, hold: Bool = false) {
            app.launchArguments = ["--state-store", "--fresh-scene-state"]
            if reset { app.launchArguments.append("--state-store-reset") }
            if peer { app.launchArguments.append("--state-store-peer") }
            if hold { app.launchArguments.append("--state-store-hold") }
            app.launch()
        }

        launch(reset: true)
        XCTAssertTrue(app.staticTexts["Preferences count: 7"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Preferences theme: system"].exists)
        for count in [11, 15] {
            app.buttons["Edit preferences"].tap()
            XCTAssertTrue(app.staticTexts["Preferences count: \(count)"].waitForExistence(timeout: 5))
            XCTAssertTrue(app.staticTexts["Temporary: edited"].exists)
            app.buttons["Save preferences"].tap()
            XCTAssertTrue(app.staticTexts["Preferences saved"].waitForExistence(timeout: 5))
            app.terminate()
            launch()
            XCTAssertTrue(app.staticTexts["Preferences restored"].waitForExistence(timeout: 15))
            XCTAssertTrue(app.staticTexts["Preferences count: \(count)"].exists)
            XCTAssertTrue(app.staticTexts["Preferences theme: dark"].exists)
            XCTAssertTrue(app.staticTexts["Temporary: session default"].exists)
        }

        for (base, decision) in [(15, "Use device"), (16, "Keep mine")] {
            app.terminate()
            launch(peer: true, hold: decision == "Use device")
            XCTAssertTrue(app.staticTexts["Preferences count: \(base)"].waitForExistence(timeout: 15))
            app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Auto-save'")).firstMatch.tap()
            app.buttons["Edit preferences"].tap()
            if decision == "Use device" {
                XCTAssertTrue(app.staticTexts["Updating preferences"].waitForExistence(timeout: 5))
                let start = ProcessInfo.processInfo.systemUptime
                XCUIDevice.shared.press(.home)
                app.activate()
                XCTAssertTrue(app.staticTexts["Preferences changed elsewhere"].waitForExistence(timeout: 10))
                let elapsed = ProcessInfo.processInfo.systemUptime - start
                XCTAssertLessThan(elapsed, 30)
                print("PASS background flush observed in \(elapsed)s")
            } else {
                XCTAssertTrue(app.staticTexts["Preferences changed elsewhere"].waitForExistence(timeout: 10))
            }
            XCTAssertTrue(app.staticTexts["On device: \(base + 1) / light"].exists)
            XCTAssertTrue(app.staticTexts["Preferences count: \(base + 4)"].exists)
            app.buttons[decision].tap()
            let status = decision == "Use device" ? "Preferences restored" : "Preferences saved"
            XCTAssertTrue(app.staticTexts[status].waitForExistence(timeout: 5))
            let result = decision == "Use device" ? 16 : 20
            XCTAssertTrue(app.staticTexts["Preferences count: \(result)"].exists)
        }
        app.terminate()
        launch()
        XCTAssertTrue(app.staticTexts["Preferences count: 20"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Preferences theme: dark"].exists)
        app.buttons["Save then forget"].tap()
        XCTAssertTrue(app.staticTexts["Preferences cleared"].waitForExistence(timeout: 5))
        app.terminate()
        launch()
        XCTAssertTrue(app.staticTexts["Preferences count: 7"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Preferences ready"].exists)
        XCTAssertTrue(app.staticTexts["Preferences theme: system"].exists)
        app.buttons["Forget preferences"].tap()
        XCTAssertTrue(app.staticTexts["Preferences cleared"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testSwiftUIScrollContainerSizesCardsAndContinuesTheInnerDrag() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--swiftui-scroll"]
        app.launch()
        let expand = app.buttons["Expand XRack content"]
        XCTAssertTrue(expand.waitForExistence(timeout: 15))
        let footer = app.staticTexts["SwiftUI scroll footer"]
        XCTAssertTrue(footer.exists)
        let top = footer.frame.minY
        expand.tap()
        let collapse = app.buttons["Collapse XRack content"]
        XCTAssertTrue(collapse.waitForExistence(timeout: 5))
        XCTAssertGreaterThan(footer.frame.minY, top + 28, app.debugDescription)
        collapse.tap()
        XCTAssertTrue(expand.waitForExistence(timeout: 5))
        XCTAssertEqual(footer.frame.minY, top, accuracy: 2)

        let first = app.staticTexts["Reading scroll area"]
            .coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        first.press(forDuration: 0.05, thenDragTo: first.withOffset(CGVector(dx: 0, dy: -48)),
                    withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertTrue(app.staticTexts["Reading moved"].waitForExistence(timeout: 5))
        XCTAssertEqual(footer.frame.minY, top, accuracy: 2)
        let row = app.staticTexts["Second note"]
        XCTAssertTrue(row.isHittable)
        let start = row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -300)),
                    withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertTrue(app.staticTexts["End of reading"].waitForExistence(timeout: 5))
        XCTAssertTrue(!footer.isHittable || footer.frame.minY < top - 15, app.debugDescription)

        app.launch()
        XCTAssertTrue(expand.waitForExistence(timeout: 15))
        let passiveTop = footer.frame.minY
        let button = expand.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        button.press(forDuration: 0.05, thenDragTo: button.withOffset(CGVector(dx: 0, dy: -46)),
                     withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertLessThan(footer.frame.minY, passiveTop - 15)
        XCTAssertTrue(expand.exists)
    }

    @MainActor
    func testSwiftUIScrollContainerReceivesFlingAfterTheInnerRelease() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--swiftui-scroll"]
        for hold in [0.2, 0.0] {
            app.launch()
            let footer = app.staticTexts["SwiftUI scroll footer"]
            XCTAssertTrue(footer.waitForExistence(timeout: 15))
            let startY = footer.frame.minY
            let first = app.staticTexts["Reading scroll area"]
                .coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
            first.press(forDuration: 0.05, thenDragTo: first.withOffset(CGVector(dx: 0, dy: -26)),
                        withVelocity: .slow, thenHoldForDuration: 0.2)
            XCTAssertTrue(app.staticTexts["Reading moved"].waitForExistence(timeout: 5))
            let row = app.staticTexts["Second note"]
            XCTAssertTrue(row.isHittable)
            let start = row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
            start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -230)),
                        withVelocity: .fast, thenHoldForDuration: hold)
            if hold > 0 {
                XCTAssertEqual(footer.frame.minY, startY, accuracy: 2)
            } else {
                let moved = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                    !footer.isHittable || footer.frame.minY < startY - 15
                }, object: nil)
                XCTAssertEqual(XCTWaiter.wait(for: [moved], timeout: 5), .completed, app.debugDescription)
            }
            app.terminate()
        }
    }

    @MainActor
    func testSwiftUIScrollContainerMeasuresHorizontalContent() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--swiftui-horizontal-scroll"]
        app.launch()
        let left = app.staticTexts["SwiftUI left card"]
        let right = app.staticTexts["SwiftUI right card"]
        XCTAssertTrue(left.waitForExistence(timeout: 15), app.debugDescription)
        XCTAssertTrue(app.staticTexts["SwiftUI locale: fr_FR"].exists, app.debugDescription)
        XCTAssertFalse(right.isHittable)
        left.swipeLeft()
        let shown = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in right.isHittable }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [shown], timeout: 5), .completed, app.debugDescription)
    }

    @MainActor
    func testSwiftUIContentSizeFollowsWrappedXRackContent() {
        verifyContentSize("--content-size")
    }

    @MainActor
    func testUIKitIntrinsicSizeFollowsWrappedXRackContent() {
        verifyContentSize("--uikit-content-size")
    }

    @MainActor
    private func verifyContentSize(_ mode: String) {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = [mode]
        app.launch()
        let expand = app.buttons["Expand XRack content"]
        XCTAssertTrue(expand.waitForExistence(timeout: 15))
        let footer = app.staticTexts["Native sizing footer"]
        XCTAssertTrue(footer.exists, app.debugDescription)
        let collapsed = footer.frame.minY
        XCTAssertLessThan(expand.frame.maxX, 280)
        expand.tap()
        let note = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "A longer note")).firstMatch
        XCTAssertTrue(note.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertGreaterThan(footer.frame.minY, collapsed + 28, app.debugDescription)
        app.buttons["Collapse XRack content"].tap()
        XCTAssertTrue(expand.waitForExistence(timeout: 5))
        XCTAssertEqual(footer.frame.minY, collapsed, accuracy: 2)
    }

    @MainActor
    func testPermissionObservationRefreshesAfterReturningFromSettings() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.resetAuthorizationStatus(for: .microphone)
        app.launchArguments = ["--permission-observation"]
        app.launch()
        XCTAssertTrue(app.staticTexts["Observed microphone: Undetermined"].waitForExistence(timeout: 12))
        app.buttons["Request microphone access"].tap()
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let deny = springboard.alerts.buttons.matching(
            NSPredicate(format: "label IN %@", ["Don’t Allow", "Don't Allow", "不允许"])
        ).firstMatch
        XCTAssertTrue(deny.waitForExistence(timeout: 12))
        deny.tap()
        XCTAssertTrue(app.staticTexts["Observed microphone: Denied"].waitForExistence(timeout: 8))
        app.buttons["Open permission settings"].tap()
        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 12))
        let microphone = settings.switches.matching(
            NSPredicate(format: "label IN %@", ["Microphone", "麦克风", "麥克風"])
        ).firstMatch
        if !microphone.waitForExistence(timeout: 3) {
            // Some simulator runs open the root of Settings.
            let apps = settings.buttons.matching(NSPredicate(
                format: "identifier == %@ OR label IN %@",
                "com.apple.settings.apps", ["Apps", "App", "应用", "應用程式"]
            )).firstMatch
            for _ in 0..<9 where !apps.isHittable { settings.swipeUp() }
            XCTAssertTrue(apps.isHittable, settings.debugDescription)
            apps.tap()
            let row = settings.buttons["XRack Permission Observer"].firstMatch
            for _ in 0..<7 where !row.isHittable { settings.swipeUp() }
            XCTAssertTrue(row.isHittable, settings.debugDescription)
            row.tap()
        }
        XCTAssertTrue(microphone.waitForExistence(timeout: 12), settings.debugDescription)
        microphone.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap()
        let enabled = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", "1"), object: microphone)
        XCTAssertEqual(XCTWaiter.wait(for: [enabled], timeout: 5), .completed, microphone.debugDescription)
        if app.state == .notRunning { app.launch() } else { app.activate() }
        XCTAssertTrue(app.staticTexts["Observed microphone: Granted"].waitForExistence(timeout: 10))
    }

    @MainActor
    func testEmbeddedKeyboardDefersAssistanceChangesUntilPreeditCommits() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-form"]
        app.launch()
        let name = app.descendants(matching: .any)["Contact name"].firstMatch
        XCTAssertTrue(name.waitForExistence(timeout: 15))
        name.tap()
        let probe = app.buttons["Read keyboard"]
        probe.tap()
        XCTAssertTrue(app.staticTexts["Prose keyboard"].waitForExistence(timeout: 5))
        app.buttons["Begin preedit"].tap()
        probe.tap()
        XCTAssertTrue(app.staticTexts["Prose keyboard composing"].waitForExistence(timeout: 5))
        app.buttons["Commit preedit"].tap()
        probe.tap()
        XCTAssertTrue(app.staticTexts["Identifier keyboard"].waitForExistence(timeout: 5))
        XCTAssertEqual(name.value as? String, "Mei")
    }

    @MainActor
    func testEmbeddedScreenPrivacyCoversCaptureAndBackground() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--screen-privacy"]
        app.launch()
        let sample = app.descendants(matching: .any)["Private screen sample"].firstMatch
        XCTAssertTrue(sample.waitForExistence(timeout: 15))
        let point = CGPoint(x: sample.frame.midX, y: sample.frame.midY)
        func samplePixel() throws -> [UInt8] {
            let image = try XCTUnwrap(XCUIScreen.main.screenshot().image.cgImage)
            let pixel = CGRect(x: Int(point.x * CGFloat(image.width) / app.frame.width),
                               y: Int(point.y * CGFloat(image.height) / app.frame.height), width: 1, height: 1)
            let crop = try XCTUnwrap(image.cropping(to: pixel))
            var bytes = [UInt8](repeating: 0, count: 4)
            let copied = bytes.withUnsafeMutableBytes { buffer -> Bool in
                guard let context = CGContext(data: buffer.baseAddress, width: 1, height: 1,
                    bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
                context.draw(crop, in: CGRect(x: 0, y: 0, width: 1, height: 1))
                return true
            }
            XCTAssertTrue(copied)
            return Array(bytes.prefix(3))
        }
        app.buttons["Enable screen privacy"].tap()
        XCTAssertTrue(app.buttons["Disable screen privacy"].waitForExistence(timeout: 5))
        XCTAssertTrue(sample.exists)
        app.buttons["Simulate screen capture"].tap()
        XCTAssertTrue(sample.waitForNonExistence(timeout: 5))
        XCTAssertEqual(try? samplePixel(), [0, 0, 0])
        app.buttons["End simulated capture"].tap()
        XCTAssertTrue(sample.waitForExistence(timeout: 5))
        XCTAssertGreaterThan((try? samplePixel())?.first ?? 0, 160)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 8) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(app.staticTexts["Private screen covered in background"].waitForExistence(timeout: 5))
        XCTAssertTrue(sample.waitForExistence(timeout: 5))
        app.buttons["Disable screen privacy"].tap()
        app.buttons["Simulate screen capture"].tap()
        XCTAssertTrue(sample.exists)
    }

    @MainActor
    func testEmbeddedFormPublishesUIKitAutofillPurposes() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--autofill-form"]
        app.launch()
        let purpose = app.buttons["Read input purpose"]
        let account = app.descendants(matching: .any)["Autofill account"].firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 15))
        account.tap()
        purpose.tap()
        XCTAssertTrue(app.staticTexts["UIKit purpose: username"].waitForExistence(timeout: 5))
        app.descendants(matching: .any)["Autofill password"].firstMatch.tap()
        purpose.tap()
        XCTAssertTrue(app.staticTexts["UIKit purpose: secure password"].waitForExistence(timeout: 5))
        app.buttons["Use new password purpose"].tap()
        purpose.tap()
        XCTAssertTrue(app.staticTexts["UIKit purpose: new secure password"].waitForExistence(timeout: 5))
        app.descendants(matching: .any)["Autofill code"].firstMatch.tap()
        purpose.tap()
        XCTAssertTrue(app.staticTexts["UIKit purpose: one-time code"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testEmbeddedContactFieldsPublishUIKitAutofillPurposes() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--contact-autofill"]
        app.launch()
        let probe = app.buttons["Read input purpose"]
        XCTAssertTrue(probe.waitForExistence(timeout: 15))
        let purposes: [(String, UITextContentType)] = [
            ("Recipient name", .name), ("Given name", .givenName),
            ("Middle name", .middleName), ("Family name", .familyName),
            ("Contact email", .emailAddress), ("Telephone", .telephoneNumber),
            ("Complete street address", .fullStreetAddress), ("Street and number", .streetAddressLine1),
            ("Unit or suite", .streetAddressLine2), ("City", .addressCity),
            ("State or province", .addressState), ("District", .sublocality),
            ("Postal code", .postalCode), ("Country", .countryName),
        ]
        for (label, purpose) in purposes {
            let field = app.descendants(matching: .any)[label].firstMatch
            XCTAssertTrue(field.waitForExistence(timeout: 5), label)
            field.tap()
            probe.tap()
            XCTAssertTrue(app.staticTexts["UIKit purpose: \(purpose.rawValue)"].waitForExistence(timeout: 5), label)
        }
    }

    @MainActor
    func testEmbeddedScrollDismissesKeyboardAndKeepsEditorFocused() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-scroll"]
        app.launch()
        let field = app.descendants(matching: .any)["Reading note"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 15))
        field.tap()
        func visibleKeyboard() -> XCUIElement? {
            app.keyboards.allElementsBoundByIndex.first { !$0.frame.isEmpty && app.frame.contains($0.frame) }
        }
        let shown = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            visibleKeyboard() != nil
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [shown], timeout: 8), .completed)
        let draft = app.staticTexts["Draft: [draft]"]
        XCTAssertTrue(draft.waitForExistence(timeout: 5))

        let reading = app.staticTexts["Reading scroll area"]
        XCTAssertTrue(reading.exists)
        let start = reading.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
        let end = reading.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2))
        start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertTrue(app.staticTexts["Reading moved"].waitForExistence(timeout: 5))
        let hidden = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            visibleKeyboard() == nil
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [hidden], timeout: 8), .completed)
        XCTAssertTrue(draft.exists)
        XCTAssertTrue(app.staticTexts["Editor focused"].exists)

        app.buttons["Append to draft"].tap()
        let updatedDraft = app.staticTexts["Draft: [draft!]"]
        XCTAssertTrue(updatedDraft.waitForExistence(timeout: 5))
        XCTAssertNil(visibleKeyboard())
        field.tap()
        let reopened = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            visibleKeyboard() != nil
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [reopened], timeout: 8), .completed)
        XCTAssertTrue(updatedDraft.exists)
    }

    @MainActor
    func testEmbeddedTapSurvivesUIKitParentScrollCancellation() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-scroll", "--parent-scroll"]
        app.launch()

        let append = app.buttons["Append to draft"]
        XCTAssertTrue(append.waitForExistence(timeout: 15))
        append.tap()
        let draft = app.staticTexts["Draft: [draft!]"]
        XCTAssertTrue(draft.waitForExistence(timeout: 5))
        let startY = append.frame.midY
        let start = append.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -72)),
                    withVelocity: .slow, thenHoldForDuration: 0)
        XCTAssertLessThan(append.frame.midY, startY - 25, "The UIKit scroll view must move the XRack view")
        app.buttons["Reset parent scroll"].tap()
        XCTAssertEqual(append.frame.midY, startY, accuracy: 2)
        XCTAssertTrue(draft.exists, "The canceled drag must not append to the draft")

        let field = app.descendants(matching: .any)["Reading note"].firstMatch
        field.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 8))
    }

    @MainActor
    func testUIKitParentScrollsAfterXRackViewportReachesItsEdge() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-scroll", "--nested-parent-scroll"]
        app.launch()

        let append = app.buttons["Append to draft"]
        XCTAssertTrue(append.waitForExistence(timeout: 15))
        let startY = append.frame.midY
        XCTAssertTrue(app.staticTexts["Reading at start"].exists)
        let reading = app.staticTexts["Reading scroll area"]
            .coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        reading.press(forDuration: 0.05, thenDragTo: reading.withOffset(CGVector(dx: 0, dy: -48)),
                      withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertTrue(app.staticTexts["Reading moved"].waitForExistence(timeout: 5))
        XCTAssertEqual(append.frame.midY, startY, accuracy: 2)

        let row = app.staticTexts["Second note"]
        XCTAssertTrue(row.isHittable)
        let start = row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -300)),
                    withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertTrue(app.staticTexts["End of reading"].waitForExistence(timeout: 5))
        XCTAssertLessThan(append.frame.midY, startY - 15, "Residual XRack drag must move the UIKit parent")

        app.buttons["Reset parent scroll"].tap()
        XCTAssertEqual(append.frame.midY, startY, accuracy: 2)
        append.tap()
        let draft = app.staticTexts["Draft: [draft!]"]
        XCTAssertTrue(draft.waitForExistence(timeout: 5))
        let button = append.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        button.press(forDuration: 0.05, thenDragTo: button.withOffset(CGVector(dx: 0, dy: -52)),
                     withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertLessThan(append.frame.midY, startY - 15, "Passive taps must still yield to UIKit scrolling")
        app.buttons["Reset parent scroll"].tap()
        XCTAssertTrue(draft.exists)
        app.descendants(matching: .any)["Reading note"].firstMatch.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 8))
    }

    @MainActor
    func testUIKitParentContinuesXRackFlingUntilNextTouch() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-scroll", "--parent-scroll-momentum"]
        app.launch()
        let firstRow = app.staticTexts["Reading scroll area"]
        XCTAssertTrue(firstRow.waitForExistence(timeout: 15))
        let warmup = firstRow.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        warmup.press(forDuration: 0.05, thenDragTo: warmup.withOffset(CGVector(dx: 0, dy: -48)),
                     withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertTrue(app.staticTexts["Reading moved"].waitForExistence(timeout: 5))

        let row = app.staticTexts["Second note"]
        XCTAssertTrue(row.waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Parent momentum ready"].exists)
        let start = row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -325)),
                    withVelocity: .fast, thenHoldForDuration: 0)

        let advanced = app.staticTexts["Parent momentum advanced"]
        XCTAssertTrue(advanced.exists || advanced.waitForExistence(timeout: 3), app.debugDescription)
        let parent = app.scrollViews["Native parent scroll"]
        XCTAssertTrue(advanced.exists, "Momentum must still be running when the next touch starts")
        parent.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.staticTexts["Parent momentum stopped"].waitForExistence(timeout: 3))
        app.buttons["Reset parent scroll"].tap()
        XCTAssertTrue(app.buttons["Append to draft"].isHittable)
    }

    @MainActor
    func testUIKitParentReceivesFlingWhenXRackReachesEdgeAfterRelease() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-scroll", "--parent-scroll-momentum"]

        for hold in [0.2, 0.0] {
            app.launch()
            let append = app.buttons["Append to draft"]
            XCTAssertTrue(append.waitForExistence(timeout: 15))
            let parentY = append.frame.midY
            let first = app.staticTexts["Reading scroll area"]
                .coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
            first.press(forDuration: 0.05, thenDragTo: first.withOffset(CGVector(dx: 0, dy: -26)),
                        withVelocity: .slow, thenHoldForDuration: 0.2)
            XCTAssertTrue(app.staticTexts["Reading moved"].waitForExistence(timeout: 5))
            let row = app.staticTexts["Second note"]
            XCTAssertTrue(row.isHittable)
            let start = row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
            start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -230)),
                        withVelocity: .fast, thenHoldForDuration: hold)

            if hold > 0 {
                XCTAssertEqual(append.frame.midY, parentY, accuracy: 2,
                               "The drag endpoint must be inside the XRack scroll range")
                XCTAssertTrue(app.staticTexts["Parent momentum ready"].exists)
            } else {
                let advanced = app.staticTexts["Parent momentum advanced"]
                XCTAssertTrue(advanced.exists || advanced.waitForExistence(timeout: 3), app.debugDescription)
            }
            app.terminate()
        }
    }

    @MainActor
    func testEmbeddedKeyboardSearchGoPreviousAndRepeatedSend() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-actions"]
        app.launch()
        let keyboard = app.keyboards.firstMatch
        func tapField(_ name: String) {
            let field = app.descendants(matching: .any)[name].firstMatch
            XCTAssertTrue(field.waitForExistence(timeout: 15), app.debugDescription)
            field.tap()
        }
        func pressKey(_ name: String, _ translated: String) {
            let match = NSPredicate(format: "identifier IN %@ OR label IN %@",
                                    [name, name + ":"], [name, translated])
            let button = keyboard.buttons.matching(match).firstMatch
            XCTAssertTrue(button.waitForExistence(timeout: 8), app.debugDescription)
            button.tap()
        }
        tapField("Find a conversation")
        pressKey("Search", "搜索")
        XCTAssertTrue(app.staticTexts["Search submitted"].waitForExistence(timeout: 5))
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))

        tapField("Room number")
        // XRack exposes a virtual editor. Drive the system keyboard itself.
        XCTAssertTrue(keyboard.keys["4"].waitForExistence(timeout: 5))
        keyboard.keys["4"].tap()
        keyboard.keys["7"].tap()
        let previous = app.buttons["Previous"].firstMatch
        XCTAssertTrue(previous.waitForExistence(timeout: 5))
        previous.tap()
        XCTAssertTrue(app.staticTexts["Room confirmed"].waitForExistence(timeout: 5))
        pressKey("Go", "前往")
        XCTAssertTrue(app.staticTexts["Link submitted"].waitForExistence(timeout: 5))
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))

        tapField("Message")
        pressKey("Send", "发送")
        XCTAssertTrue(app.staticTexts["Link submitted"].exists)
        for count in 1...2 {
            for letter in ["o", "k"] {
                let key = NSPredicate(format: "label ==[c] %@", letter)
                keyboard.keys.matching(key).firstMatch.tap()
            }
            pressKey("Send", "发送")
            let sent = NSPredicate(format: "label ==[c] %@", "Sent \(count) / ok")
            XCTAssertTrue(app.staticTexts.matching(sent).firstMatch.waitForExistence(timeout: 5))
            XCTAssertTrue(keyboard.exists)
        }
    }

    @MainActor
    func testEmbeddedKeyboardValidatesAndAdvancesTheForm() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--keyboard-form"]
        app.launch()
        let name = app.descendants(matching: .any)["Contact name"].firstMatch
        XCTAssertTrue(name.waitForExistence(timeout: 15))
        name.tap()
        let next = app.keyboards.buttons.matching(
            NSPredicate(format: "identifier IN %@ OR label IN %@", ["Next:", "Next"], ["Next", "下一项"])
        ).firstMatch
        XCTAssertTrue(next.waitForExistence(timeout: 10))
        next.tap()
        XCTAssertTrue(app.staticTexts["Submissions: none"].exists)
        XCTAssertTrue(next.exists)
        app.buttons["Enter valid contact"].tap()
        next.tap()
        XCTAssertTrue(app.staticTexts["Submissions: Mei"].waitForExistence(timeout: 5))
        let done = app.buttons["Done"].firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: 5))
        done.tap()
        XCTAssertTrue(app.staticTexts["Submissions: Mei / 123"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
    }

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
    func testEmbeddedDeclarativeDialogsStayQueuedAcrossUIKitPresentation() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--native-dialogs", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        defer { app.terminate() }
        let queue = app.buttons["Queue confirmations"]
        XCTAssertTrue(queue.waitForExistence(timeout: 20), app.debugDescription)
        queue.tap()
        let first = app.alerts["Save these changes?"]
        XCTAssertTrue(first.waitForExistence(timeout: 8), app.debugDescription)
        first.buttons["No"].tap()
        let second = app.alerts["Queued confirmation"]
        XCTAssertTrue(second.waitForExistence(timeout: 8), app.debugDescription)
        second.buttons["OK"].tap()
        XCTAssertTrue(app.staticTexts["Replies: No OK"].waitForExistence(timeout: 8), app.debugDescription)
        app.buttons["Choose document"].tap()
        let cancel = app.buttons.matching(NSPredicate(format: "label IN %@", ["Cancel", "取消"])).firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 8), app.debugDescription)
        cancel.tap()
        XCTAssertTrue(app.staticTexts["Document selection canceled"].waitForExistence(timeout: 8), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Replies: No OK"].exists)
    }

    @MainActor
    func testEmbeddedDeclarativeExportCancelsAndReopensThePicker() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--native-dialogs", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        defer { app.terminate() }
        let export = app.buttons["Export report"]
        XCTAssertTrue(export.waitForExistence(timeout: 20), app.debugDescription)
        for _ in 0..<2 {
            export.tap()
            let recents = app.tabBars.buttons["Recents"]
            XCTAssertTrue(recents.waitForExistence(timeout: 8), app.debugDescription)
            if !recents.isSelected { recents.tap() }
            let cancel = app.navigationBars.buttons["Cancel"].firstMatch
            XCTAssertTrue(cancel.waitForExistence(timeout: 8), app.debugDescription)
            cancel.tap()
            XCTAssertTrue(app.staticTexts["Report export canceled"].waitForExistence(timeout: 8), app.debugDescription)
            let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: export)
            XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 8), .completed)
        }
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
        XCTAssertTrue(app.staticTexts["XRack rendered in UIKit"].waitForExistence(timeout: 30), app.debugDescription)
        XCTAssertTrue(inherited.exists)
        let canTapToggle = NSPredicate(format: "hittable == true")
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: canTapToggle, object: toggle)], timeout: 10),
                       .completed, app.debugDescription)
        toggle.tap()
        XCTAssertTrue(app.staticTexts["Dark appearance"].waitForExistence(timeout: 5))
        toggle.tap()
        XCTAssertTrue(app.staticTexts["Light appearance"].waitForExistence(timeout: 5))
        let initial = inherited.frame
        let explicitStart = explicit.frame.minX
        app.buttons["Change width"].tap()
        toggle.tap()
        XCTAssertTrue(app.staticTexts["Dark appearance"].waitForExistence(timeout: 5))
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
    func testPredictionFollowsUTF16CaretWithoutMovingMarkedResponder() {
        verifyMarkedTextCommit(arguments: ["--ime-prediction"])
    }

    @MainActor
    func testEmbeddedEditorCommitsWhileUIKitMarkedBufferIsCleared() {
        verifyMarkedTextCommit(arguments: ["--ime-cleared-mark"])
    }

    @MainActor
    func testEmbeddedAccessibilityActivationCommitsMarkedTextBeforeClick() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--consumer", "--ime-accessibility-submit"]
        app.launch()
        XCTAssertTrue(app.staticTexts["XRack rendered in UIKit"].waitForExistence(timeout: 30))
        let editor = app.descendants(matching: .any)["Embedded input"].firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 5))
        editor.tap()
        app.buttons["Probe XRack input method"].tap()
        XCTAssertTrue(app.staticTexts["XRack composition activation requested"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Count: 1"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["a你好cd"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(editor.value as? String, "a你好cd")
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
    func testEmbeddedFramePacingAfterReactivation() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--frame-pacing"]
        app.launch()
        let start = app.buttons["Start frame sample"]
        XCTAssertTrue(start.waitForExistence(timeout: 30))
        for run in 1...4 {
            let prefix = "Frame sample \(run): "
            let status = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
            if run == 3 {
                XCUIDevice.shared.press(.home)
                app.activate()
                let ready = XCTNSPredicateExpectation(
                    predicate: NSPredicate { _, _ in start.exists && start.isHittable },
                    object: nil
                )
                XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 10), .completed)
            }
            if run == 2 {
                app.buttons["Cap at 15 FPS"].tap()
            } else if run == 4 {
                app.buttons["Use display rate"].tap()
            }
            start.tap()
            XCTAssertTrue(status.waitForExistence(timeout: 5))
            let frameCount = Int(status.label.dropFirst(prefix.count)) ?? 0
            print("XRack UIKit frame sample \(run): \(frameCount) callbacks in one second")
            let expected = run == 2 || run == 3 ? 8...18 : 20...240
            XCTAssertTrue(expected.contains(frameCount), status.label)
            let submissionPrefix = "Submissions before result: "
            let submitted = app.staticTexts.matching(
                NSPredicate(format: "label BEGINSWITH %@", submissionPrefix)
            ).firstMatch
            XCTAssertTrue(submitted.waitForExistence(timeout: 5))
            let submissions = Int(submitted.label.dropFirst(submissionPrefix.count)) ?? 0
            print("XRack UIKit frame sample \(run): \(submissions) submissions before result")
            XCTAssertTrue((1...4).contains(submissions), submitted.label)
            XCTAssertTrue(start.isEnabled)
        }
    }

    @MainActor
    func testEmbeddedFlickSettlesAfterDisplayFrames() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--frame-pacing"]
        app.launch()
        let scroll = app.descendants(matching: .any)["Flick sample"]
        XCTAssertTrue(scroll.waitForExistence(timeout: 30))
        XCTAssertTrue(app.staticTexts["Kinetic frames: 0"].exists)
        scroll.swipeUp(velocity: .fast)
        let samplePrefix = "Kinetic frames: "
        let coasting = NSPredicate(format: "label BEGINSWITH %@ AND label != %@", samplePrefix, samplePrefix + "0")
        let samples = app.staticTexts.matching(coasting).firstMatch
        XCTAssertTrue(samples.waitForExistence(timeout: 5))
        let prefix = "Scroll settled "
        let position = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
        XCTAssertTrue(position.waitForExistence(timeout: 5))
        let offset = Double(position.label.dropFirst(prefix.count).prefix { "0123456789.-".contains($0) })
        let frames = Int(samples.label.dropFirst(samplePrefix.count)) ?? 0
        print("XRack embedded iOS flick settled at \(offset ?? 0) logical pixels after \(frames) kinetic frames")
        XCTAssertGreaterThanOrEqual(frames, 2)
        XCTAssertGreaterThan(offset ?? 0, 0)
    }

    @MainActor
    func testRenderMemoryWarningKeepsComponentMounted() {
        let app = XCUIApplication()
        app.launchArguments = ["--render-memory-warning"]
        app.launch()
        let initial = app.buttons["Presses: 0"]
        XCTAssertTrue(initial.waitForExistence(timeout: 30))
        initial.tap()
        let incremented = app.buttons["Presses: 1"]
        XCTAssertTrue(incremented.waitForExistence(timeout: 5))
        app.buttons["System rotation"].tap()
        XCTAssertTrue(incremented.exists)
        incremented.tap()
        let afterWarning = app.buttons["Presses: 2"]
        XCTAssertTrue(afterWarning.waitForExistence(timeout: 5))
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertTrue(afterWarning.waitForExistence(timeout: 10))
        afterWarning.tap()
        XCTAssertTrue(app.buttons["Presses: 3"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testScreenOrientationPolicyKeepsStateAcrossRotation() {
        let app = XCUIApplication()
        app.launchArguments = ["--screen-orientation"]
        checkScreenOrientation(in: app)
    }

    @MainActor
    func testStandaloneScreenOrientationKeepsStateAcrossRotation() {
        checkScreenOrientation(in: XCUIApplication(bundleIdentifier: "dev.xrack.mobile-orientation"))
    }

    @MainActor
    private func checkScreenOrientation(in app: XCUIApplication) {
        continueAfterFailure = false
        let device = XCUIDevice.shared
        let original = device.orientation
        defer {
            app.terminate()
            device.orientation = original == .unknown ? .portrait : original
        }
        device.orientation = .portrait
        app.launch()
        let portrait = app.buttons["Portrait"]
        let landscape = app.buttons["Landscape"]
        let counter = app.buttons["Presses: 0"]
        XCTAssertTrue(counter.waitForExistence(timeout: 30))
        portrait.tap()
        let originalFrame = counter.frame
        counter.tap()
        XCTAssertTrue(app.buttons["Presses: 1"].waitForExistence(timeout: 5))

        landscape.tap()
        let afterRotation = app.buttons["Presses: 1"]
        let rotated = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            afterRotation.exists && afterRotation.frame.midX > originalFrame.midX + 80
                && afterRotation.frame.midY < originalFrame.midY - 80
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [rotated], timeout: 15), .completed,
                       "Landscape counter: \(originalFrame) → \(afterRotation.frame)")
        afterRotation.tap()
        XCTAssertTrue(app.buttons["Presses: 2"].waitForExistence(timeout: 5))

        portrait.tap()
        let afterPortrait = app.buttons["Presses: 2"]
        let upright = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            afterPortrait.exists && abs(afterPortrait.frame.midX - originalFrame.midX) < 4
                && abs(afterPortrait.frame.midY - originalFrame.midY) < 4
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [upright], timeout: 15), .completed)

        app.buttons["System rotation"].tap()
        device.orientation = .landscapeLeft
        let automatic = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            afterPortrait.exists && afterPortrait.frame.midX > originalFrame.midX + 80
                && afterPortrait.frame.midY < originalFrame.midY - 80
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [automatic], timeout: 15), .completed)
        afterPortrait.tap()
        XCTAssertTrue(app.buttons["Presses: 3"].waitForExistence(timeout: 5))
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
        XCTAssertTrue(app.staticTexts["Keyboard clear of view"].exists)
        let safeArea = app.descendants(matching: .any)["uikit-safe-area"].firstMatch
        XCTAssertTrue(safeArea.waitForExistence(timeout: 5))
        let topBefore = top.frame
        let bottomBefore = bottom.frame
        XCTAssertEqual(topBefore.minY, safeArea.frame.minY + 8, accuracy: 2)
        XCTAssertEqual(bottomBefore.maxY, safeArea.frame.maxY - 8, accuracy: 2)

        app.descendants(matching: .any)["Geometry input"].firstMatch.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        let aboveKeyboard = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            let keyboardTop = app.keyboards.allElementsBoundByIndex.map(\.frame)
                .filter { app.frame.intersects($0) }.map(\.minY).min()
            guard let keyboardTop else { return false }
            return bottom.frame.maxY <= keyboardTop + 2 && bottom.frame.maxY < bottomBefore.maxY - 80
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [aboveKeyboard], timeout: 8), .completed, app.debugDescription)
        XCTAssertTrue(app.staticTexts["Keyboard overlaps view"].waitForExistence(timeout: 5))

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
    func testStandaloneViewportSamplesKeyboardAnimation() {
        continueAfterFailure = false
        let device = XCUIDevice.shared
        let originalOrientation = device.orientation
        defer { device.orientation = originalOrientation == .unknown ? .portrait : originalOrientation }
        device.orientation = .portrait
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.keyboard-scroll")
        app.launchArguments = ["--geometry"]
        app.launch()
        let bottom = app.buttons["Safe bottom"]
        let samples = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Viewport steps: ")).firstMatch
        XCTAssertTrue(samples.waitForExistence(timeout: 20))
        XCTAssertTrue(bottom.waitForExistence(timeout: 5))
        func counts() -> [Int] {
            samples.label.dropFirst("Viewport steps: ".count).split(separator: "/").compactMap { Int($0) }
        }
        let before = bottom.frame.maxY
        let initial = counts()
        XCTAssertEqual(initial.count, 2)
        app.descendants(matching: .any)["Geometry input"].firstMatch.tap()
        let opened = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            let current = counts()
            return current.count == 2 && current[0] >= initial[0] + 2
                && bottom.frame.maxY < before - 80
                && app.keyboards.allElementsBoundByIndex.contains { app.frame.contains($0.frame) && !$0.frame.isEmpty }
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [opened], timeout: 12), .completed, app.debugDescription)
        let opening = counts()
        let focusedBottom = bottom.frame.maxY
        bottom.tap()
        let closed = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            let current = counts()
            return current.count == 2 && current[1] >= opening[1] + 2
                && abs(bottom.frame.maxY - before) <= 3
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [closed], timeout: 12), .completed, app.debugDescription)
        print("Standalone viewport steps: \(initial) → \(opening) → \(counts()), bottom \(before) → \(focusedBottom) → \(bottom.frame.maxY)")

        let portrait = app.frame
        device.orientation = .landscapeLeft
        let rotated = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            app.frame.width > portrait.width + 20 && bottom.isHittable && app.frame.contains(bottom.frame)
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [rotated], timeout: 12), .completed, app.debugDescription)
    }

    @MainActor
    func testStandaloneDeclarativeWindowGeometryFollowsKeyboard() {
        continueAfterFailure = false
        let device = XCUIDevice.shared
        let original = device.orientation
        defer { device.orientation = original == .unknown ? .portrait : original }
        device.orientation = .portrait
        let app = XCUIApplication(bundleIdentifier: "dev.xrack.mobile-window-geometry")
        app.launch()
        let clear = app.staticTexts["Keyboard clear of view"]
        XCTAssertTrue(clear.waitForExistence(timeout: 25), app.debugDescription)
        let bottom = app.buttons["Safe bottom"]
        let before = bottom.frame.maxY
        app.descendants(matching: .any)["Geometry input"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Keyboard overlaps view"].waitForExistence(timeout: 12), app.debugDescription)
        let aboveKeyboard = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            bottom.frame.maxY < before - 80
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [aboveKeyboard], timeout: 6), .completed)
        bottom.tap()
        XCTAssertTrue(clear.waitForExistence(timeout: 12), app.debugDescription)
        XCTAssertEqual(bottom.frame.maxY, before, accuracy: 3)
    }

    @MainActor
    func testNativeHostKeyboardInsetsAreNotAppliedTwice() {
        continueAfterFailure = false
        let device = XCUIDevice.shared
        let original = device.orientation
        defer { device.orientation = original == .unknown ? .portrait : original }
        device.orientation = .portrait
        let app = XCUIApplication()
        var positions: [(before: CGFloat, opened: CGFloat)] = []
        for hostPadsKeyboard in [false, true] {
            app.launchArguments = hostPadsKeyboard
                ? ["--geometry", "--geometry-safe-host", "--geometry-keyboard-host", "--geometry-test-occlusion"]
                : ["--geometry", "--geometry-test-occlusion"]
            app.launch()
            let bottom = app.buttons["Safe bottom"]
            XCTAssertTrue(bottom.waitForExistence(timeout: 20))
            let before = bottom.frame.maxY
            app.buttons["Apply keyboard occlusion"].tap()
            let keyboard = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                abs(bottom.frame.maxY - (app.frame.maxY - 280 - 8)) <= 3
            }, object: nil)
            XCTAssertEqual(XCTWaiter.wait(for: [keyboard], timeout: 12), .completed, app.debugDescription)
            let label = hostPadsKeyboard ? "Keyboard clear of view" : "Keyboard overlaps view"
            XCTAssertTrue(app.staticTexts[label].waitForExistence(timeout: 5), app.debugDescription)
            positions.append((before, bottom.frame.maxY))
            app.terminate()
        }
        XCTAssertEqual(positions[0].before, positions[1].before, accuracy: 2)
        XCTAssertEqual(positions[0].opened, positions[1].opened, accuracy: 3)
        print("Synthetic keyboard bounds without and with UIKit layout: \(positions)")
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
        app.buttons["Order history"].tap()
        XCTAssertTrue(app.staticTexts["Restoration history"].waitForExistence(timeout: 5))
        app.buttons["Jump to order 40"].tap()
        let row = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Order 41'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5), app.debugDescription)
        let readingY = row.frame.midY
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
        let restoredProcess = restored.identifier
        XCTAssertTrue(restoredProcess.hasPrefix("xrack-restoration-"))
        XCTAssertNotEqual(originalProcess, restoredProcess)
        XCTAssertTrue(app.staticTexts["Draft: [草稿🚀]"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Saved count: 17"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 0"].exists)
        XCTAssertTrue(app.staticTexts["Orders: 1"].exists)
        XCTAssertTrue(app.staticTexts["Restoration details"].exists)
        XCTAssertTrue(app.staticTexts["Order ID: 42"].exists)
        app.buttons["Back from details"].tap()
        XCTAssertTrue(app.staticTexts["Restoration history"].waitForExistence(timeout: 5))
        XCTAssertTrue(row.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(row.frame.midY, readingY, accuracy: 1)
        app.buttons["Back to home"].tap()
        XCTAssertTrue(app.staticTexts["Restoration home"].waitForExistence(timeout: 5))

        func verifyClearedDraft(transient: Int) {
            XCTAssertTrue(app.staticTexts["Restoration home"].waitForExistence(timeout: 5))
            XCTAssertTrue(app.staticTexts["Draft: []"].exists)
            XCTAssertTrue(app.staticTexts["Saved count: 18"].exists)
            XCTAssertTrue(app.staticTexts["Orders: 0"].exists)
            XCTAssertTrue(app.staticTexts["Transient: \(transient)"].exists)
        }

        app.buttons["Clear draft"].tap()
        verifyClearedDraft(transient: 1)
        background(app)
        app.activate()
        XCTAssertTrue(restored.waitForExistence(timeout: 15))
        XCTAssertEqual(restored.identifier, restoredProcess)
        verifyClearedDraft(transient: 1)

        background(app)
        app.terminate()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        app.launch()
        XCTAssertTrue(restored.waitForExistence(timeout: 30))
        let clearedProcess = restored.identifier
        XCTAssertTrue(clearedProcess.hasPrefix("xrack-restoration-"))
        XCTAssertNotEqual(clearedProcess, restoredProcess)
        XCTAssertNotEqual(clearedProcess, originalProcess)
        verifyClearedDraft(transient: 0)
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
    func testEdgeBackUsesXRackUntilTheNativeNavigationRoot() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["--edge-back"]
        app.launch()
        let details = app.buttons["Open details"]
        XCTAssertTrue(details.waitForExistence(timeout: 30), app.debugDescription)
        details.tap()
        XCTAssertTrue(app.staticTexts["Navigation details"].waitForExistence(timeout: 5))

        func drag(to x: CGFloat) {
            let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.008, dy: 0.53))
            let end = app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: 0.53))
            start.press(forDuration: 0.1, thenDragTo: end)
        }
        drag(to: 0.11)
        XCTAssertTrue(app.staticTexts["Navigation details"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertFalse(app.staticTexts["Navigation home"].exists)
        XCTAssertTrue(app.staticTexts["Leave attempts: 0"].exists)
        app.buttons["Open notice"].tap()
        XCTAssertTrue(app.buttons["Close notice"].waitForExistence(timeout: 5))
        drag(to: 0.55)
        XCTAssertTrue(app.buttons["Open notice"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Leave attempts: 0"].exists)
        drag(to: 0.55)
        XCTAssertTrue(app.staticTexts["Leave attempts: 1"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Navigation details"].exists)
        app.buttons["Allow leaving"].tap()
        XCTAssertTrue(app.buttons["Ready to leave"].waitForExistence(timeout: 5))
        drag(to: 0.55)
        XCTAssertTrue(app.staticTexts["Navigation home"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Leave attempts: 2"].exists)
        drag(to: 0.80)
        XCTAssertTrue(app.navigationBars["Native navigation home"].waitForExistence(timeout: 5), app.debugDescription)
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
