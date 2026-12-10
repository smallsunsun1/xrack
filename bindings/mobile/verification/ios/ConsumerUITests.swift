import UIKit
import XCTest

final class ConsumerUITests: XCTestCase {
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
        for run in 1...3 {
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
            start.tap()
            XCTAssertTrue(status.waitForExistence(timeout: 5))
            let frameCount = Int(status.label.dropFirst(prefix.count)) ?? 0
            print("XRack UIKit frame sample \(run): \(frameCount) callbacks in one second")
            XCTAssertTrue((20...240).contains(frameCount), status.label)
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
        let restoredProcess = restored.identifier
        XCTAssertTrue(restoredProcess.hasPrefix("xrack-restoration-"))
        XCTAssertNotEqual(originalProcess, restoredProcess)
        XCTAssertTrue(app.staticTexts["Draft: [草稿🚀]"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Saved count: 17"].exists)
        XCTAssertTrue(app.staticTexts["Transient: 0"].exists)
        XCTAssertTrue(app.staticTexts["Orders: 1"].exists)
        XCTAssertTrue(app.staticTexts["Restoration details"].exists)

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
        XCTAssertTrue(app.staticTexts["Navigation details"].exists)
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
