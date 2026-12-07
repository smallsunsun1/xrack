import AVFAudio
import ConsumerUI
import ImageIO
import UIKit
import XRackMobile
import UniformTypeIdentifiers
import UserNotifications

@MainActor
private final class FileDropFixtureSession: NSObject, UIDropSession {
    let items: [UIDragItem]
    let allowsMoveOperation = false
    let isRestrictedToDraggingApplication = false
    let localDragSession: UIDragSession? = nil
    let progress = Progress(totalUnitCount: 0)
    var progressIndicatorStyle: UIDropSessionProgressIndicatorStyle = .none

    init(_ providers: [NSItemProvider]) {
        items = providers.map { UIDragItem(itemProvider: $0) }
    }

    func location(in view: UIView) -> CGPoint {
        CGPoint(x: view.bounds.midX, y: view.bounds.height * 0.70)
    }

    func hasItemsConforming(toTypeIdentifiers identifiers: [String]) -> Bool {
        items.contains { item in
            identifiers.contains { item.itemProvider.hasItemConformingToTypeIdentifier($0) }
        }
    }

    func canLoadObjects(ofClass type: NSItemProviderReading.Type) -> Bool {
        items.contains { $0.itemProvider.canLoadObject(ofClass: type) }
    }

    func loadObjects(ofClass type: NSItemProviderReading.Type,
                     completion: @escaping ([any NSItemProviderReading]) -> Void) -> Progress {
        completion([])
        return progress
    }
}

@MainActor
private func audioInterruptionFixture(component: XRackComponent) -> UIViewController {
    let host = UIViewController()
    let button = UIButton(type: .system)
    button.setTitle("Interrupt audio", for: .normal)
    button.addAction(UIAction { _ in
        let session = AVAudioSession.sharedInstance()
        let events = NotificationCenter.default
        events.post(name: AVAudioSession.interruptionNotification, object: session, userInfo: [
            AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue,
        ])
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
            events.post(name: AVAudioSession.interruptionNotification, object: session, userInfo: [
                AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue,
            ])
        }
    }, for: .touchUpInside)
    let layout = UIStackView(arrangedSubviews: [button, XRackView(component: component)])
    layout.axis = .vertical
    layout.translatesAutoresizingMaskIntoConstraints = false
    host.view.addSubview(layout)
    let safe = host.view.safeAreaLayoutGuide
    NSLayoutConstraint.activate([
        layout.topAnchor.constraint(equalTo: safe.topAnchor),
        layout.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
        layout.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
        layout.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
    ])
    return host
}

@main
final class ConsumerApp: UIResponder, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    fileprivate static let remindersFixture =
        Bundle.main.object(forInfoDictionaryKey: "XRackLocalNotificationsFixture") as? Bool == true
    fileprivate var reminderActivation: XRackLocalNotifications.Activation?
    fileprivate var onReminderActivation: ((XRackLocalNotifications.Activation) -> Void)?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        if Self.remindersFixture { UNUserNotificationCenter.current().delegate = self }
        return true
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        guard let activation = XRackLocalNotifications.activation(from: response) else { return }
        await MainActor.run { self.openReminder(activation) }
    }

    fileprivate func openReminder(_ activation: XRackLocalNotifications.Activation) {
        reminderActivation = activation
        onReminderActivation?(activation)
    }
}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    private static let activityType = "dev.xrack.consumer.restoration"
    private static let stateKey = "dev.xrack.consumer.screen-state"
    private static let workspaceKey = "dev.xrack.consumer.workspace"
    private static let savedProperties = ["draft", "save-count", "orders", "route-path"]

    var window: UIWindow?
    private weak var restorationView: XRackView?
    private var networkMonitor: XRackNetworkMonitor?
    private var networkUpdates: Task<Void, Never>?
    private var documentImport: Task<Void, Never>?
    private var deviceAuthentication: Task<Void, Never>?
    private var fileDropFixtureDirectory: URL?
    private var photoTask: Task<Void, Never>?
    private var selectedPhotos: XRackPhotoSelection?
    private var shareTask: Task<Void, Never>?
    private var fileTask: Task<Void, Never>?
    private var pickedDocuments: XRackOpenedDocuments?
    private var reminderTask: Task<Void, Never>?
    private var documentSender: UIDocumentInteractionController?
    private weak var restorationStatus: UILabel?
    private var awaitingRestoration = false
    private var workspace: String?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let windowScene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: windowScene)
        self.window = window
        let acceptsSavedState = !ProcessInfo.processInfo.arguments.contains("--fresh-scene-state")
        awaitingRestoration = acceptsSavedState
        let activity = session.stateRestorationActivity
        let saved = acceptsSavedState ? activity : nil
        workspace = options.userActivities.first(where: { $0.activityType == Self.workspaceKey })?
            .userInfo?[Self.workspaceKey] as? String
            ?? session.userInfo?[Self.workspaceKey] as? String
            ?? activity?.userInfo?[Self.workspaceKey] as? String
        if workspace == nil, ProcessInfo.processInfo.arguments.contains("--windows") {
            workspace = "A"
        }
        if let workspace { session.userInfo = [Self.workspaceKey: workspace] }
        configure(window, saved: saved)
        window.makeKeyAndVisible()
        if let response = options.notificationResponse,
           let activation = XRackLocalNotifications.activation(from: response) {
            (UIApplication.shared.delegate as? ConsumerApp)?.openReminder(activation)
        }
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        reminderTask?.cancel()
        fileTask?.cancel()
        pickedDocuments = nil
        shareTask?.cancel()
        photoTask?.cancel()
        selectedPhotos = nil
        if let fileDropFixtureDirectory { try? FileManager.default.removeItem(at: fileDropFixtureDirectory) }
        deviceAuthentication?.cancel()
        documentImport?.cancel()
        stopNetwork()
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        // Once the user can interact, a late activity must not replace live edits.
        awaitingRestoration = false
    }

    func sceneWillResignActive(_ scene: UIScene) {
        guard let component = restorationView?.component else { return }
        do {
            let activity = NSUserActivity(activityType: Self.activityType)
            if let workspace {
                let data = try component.saveState(["draft", "count"])
                activity.addUserInfoEntries(from: [Self.stateKey: data, Self.workspaceKey: workspace])
                activity.requiredUserInfoKeys = [Self.stateKey, Self.workspaceKey]
            } else {
                activity.addUserInfoEntries(from: [Self.stateKey: try component.saveState(Self.savedProperties)])
                activity.requiredUserInfoKeys = [Self.stateKey]
            }
            scene.userActivity = activity
        } catch {
            NSLog("XRack scene save failed: %@", error.localizedDescription)
        }
    }

    func stateRestorationActivity(for scene: UIScene) -> NSUserActivity? {
        if scene.userActivity != nil { NSLog("XRACK_IOS_SCENE_SAVED") }
        return scene.userActivity
    }

    func scene(_ scene: UIScene, restoreInteractionStateWith activity: NSUserActivity) {
        guard awaitingRestoration, let view = restorationView, let status = restorationStatus,
              let saved = Self.payload(activity), let module = UIResources.module,
              let interface = UIResources.interface else { return }
        awaitingRestoration = false
        do {
            if let workspace {
                view.setComponent(try makeWorkspace(workspace, module: module, interface: interface, saved: saved))
            } else {
                let component = try restorationComponent(module: module, interface: interface, saved: saved)
                view.setComponent(component)
                status.text = "iOS scene restored"
            }
            NSLog("XRACK_IOS_SCENE_RESTORED")
        } catch {
            NSLog("XRack scene restore failed: %@", error.localizedDescription)
        }
    }

    private func configure(_ window: UIWindow, saved: NSUserActivity?) {
        let host = UIViewController()
        host.view.backgroundColor = .systemBackground
        window.rootViewController = host

        let status = UILabel()
        status.text = "Native iOS host"
        let content = UIStackView(arrangedSubviews: [status])
        content.translatesAutoresizingMaskIntoConstraints = false
        content.axis = .vertical
        content.spacing = 12
        host.view.addSubview(content)
        let safe = host.view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 16),
            content.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -16),
            content.topAnchor.constraint(equalTo: safe.topAnchor, constant: 12),
        ])
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                status.text = "Missing XRack resources"
                return
            }
            let arguments = ProcessInfo.processInfo.arguments
            if ConsumerApp.remindersFixture {
                try showLocalNotifications(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--document-picker") {
                try showDocumentPicker(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--share-sheet") {
                try showShareSheet(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--photo-picker") {
                try showPhotoPicker(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--file-drop") {
                try showFileDrop(in: host, module: module, interface: interface)
                return
            }
            if arguments.contains("--device-authentication") {
                try showDeviceAuthentication(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--sound-effect") || arguments.contains("--media-player") {
                let name = arguments.contains("--media-player") ? "MobileVideo" : "SoundDemo"
                let component = try XRackComponent(module: module, interface: interface, exportedName: name)
                if arguments.contains("--audio-interruption") {
                    window.rootViewController = audioInterruptionFixture(component: component)
                } else {
                    window.rootViewController = XRackViewController(component: component)
                }
                return
            }
            if arguments.contains("--system-bars") {
                try showSystemBars(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--send-document") {
                try showDocumentSender(in: content, status: status)
                return
            }
            if arguments.contains("--document-import") {
                try showDocumentImport(in: content, module: module, interface: interface)
                return
            }
            if arguments.contains("--network") {
                try showNetwork(in: content, module: module, interface: interface)
                return
            }
            if arguments.contains("--locales") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "LocalizedConsumer")
                try component.on("use-english") { owner, _ in
                    try owner.setLocale("en-US")
                    return nil
                }
                try component.on("follow-system") { owner, _ in
                    try owner.setLocale(nil)
                    return nil
                }
                let view = XRackView(component: component)
                view.heightAnchor.constraint(equalToConstant: 300).isActive = true
                content.addArrangedSubview(view)
                return
            }
            if let workspace {
                try showWorkspace(workspace, in: content, status: status, window: window,
                                  module: module, interface: interface, saved: Self.payload(saved))
                return
            }
            if arguments.contains("--back") {
                try showNavigation(in: window, module: module, interface: interface)
                return
            }
            let appearance = arguments.contains("--appearance")
            let haptics = arguments.contains("--haptics")
            let keyboard = arguments.contains("--keyboard")
            let gestures = arguments.contains("--gestures")
            let geometry = arguments.contains("--geometry")
            let padded = arguments.contains("--geometry-safe-host")
            let textMenuOnly = arguments.contains("--edit-menu")
            let savedState = Self.payload(saved)
            let hasRequestedDemo = haptics || appearance || keyboard || geometry || gestures || textMenuOnly || arguments.contains("--consumer")
            if arguments.contains("--restore-state") || (savedState != nil && !hasRequestedDemo) {
                try showRestoration(in: content, status: status, module: module, interface: interface, saved: savedState)
                return
            }
            let exportedName = switch (haptics, appearance, keyboard, geometry, gestures, textMenuOnly) {
                case (true, _, _, _, _, _): "HapticConsumer"
                case (_, true, _, _, _, _): "AppearanceConsumer"
                case (_, _, true, _, _, _): "HardwareKeyboardConsumer"
                case (_, _, _, true, _, _): "GeometryConsumer"
                case (_, _, _, _, true, _): "GestureConsumer"
                case (_, _, _, _, _, true): "TextMenuConsumer"
                default: "Consumer"
            }
            let component = try XRackComponent(module: module, interface: interface,
                exportedName: exportedName)
            let view = XRackView(component: component)
            view.accessibilityIdentifier = "xrack-embedded-surface"
            if haptics {
                assert(!view.performHapticFeedback(.selection))
                try component.on("feedback") { [weak view] owner, values in
                    guard case let .int(code)? = values.first,
                          let raw = UInt32(exactly: code),
                          let feedback = XRackHapticFeedback(rawValue: raw) else { return nil }
                    let result = view?.performHapticFeedback(feedback) == true ? "requested" : "unavailable"
                    try owner.set("feedback-status", to: .string("Feedback \(result): \(code)"))
                    return nil
                }
            }
            if geometry {
                content.removeFromSuperview()
                view.translatesAutoresizingMaskIntoConstraints = false
                host.view.addSubview(view)
                NSLayoutConstraint.activate([
                    view.leadingAnchor.constraint(equalTo: padded ? safe.leadingAnchor : host.view.leadingAnchor),
                    view.trailingAnchor.constraint(equalTo: padded ? safe.trailingAnchor : host.view.trailingAnchor),
                    view.topAnchor.constraint(equalTo: padded ? safe.topAnchor : host.view.topAnchor),
                    view.bottomAnchor.constraint(equalTo: padded ? safe.bottomAnchor : host.view.bottomAnchor),
                ])
                addGeometryTestViews(to: host.view)
                return
            }
            let height = view.heightAnchor.constraint(equalToConstant: 300)
            height.isActive = true
            view.onFirstFrame = {
                status.text = "XRack rendered in UIKit"
                NSLog("XRACK_IOS_CONSUMER_RENDERED")
            }
            view.onRenderError = { error in status.text = error.localizedDescription }
            content.addArrangedSubview(view)
            if appearance {
                let change = UIButton(type: .system)
                change.setTitle("Change host traits", for: .normal)
                change.addAction(UIAction { [weak view] _ in
                    guard let view else { return }
                    let alternate = view.semanticContentAttribute != .forceRightToLeft
                    view.overrideUserInterfaceStyle = alternate ? .dark : .light
                    view.traitOverrides.preferredContentSizeCategory = alternate ? .accessibilityLarge : .large
                    view.semanticContentAttribute = alternate ? .forceRightToLeft : .forceLeftToRight
                }, for: .touchUpInside)
                content.addArrangedSubview(change)
                return
            }
            if haptics || keyboard || gestures || textMenuOnly { return }
            let read = UIButton(type: .system)
            read.setTitle("Read XRack count", for: .normal)
            read.addAction(UIAction { _ in
                do { status.text = "XRack count: \(try component.int("count"))" }
                catch { status.text = error.localizedDescription }
            }, for: .touchUpInside)
            let set = UIButton(type: .system)
            set.setTitle("Set XRack count to 10", for: .normal)
            set.addAction(UIAction { [weak view] _ in
                do {
                    try component.setInt("count", to: 10)
                    view?.requestFrame()
                    status.text = "XRack count set to 10"
                } catch { status.text = error.localizedDescription }
            }, for: .touchUpInside)
            let resize = UIButton(type: .system)
            resize.setTitle("Resize XRack view", for: .normal)
            resize.addAction(UIAction { _ in
                height.constant = height.constant == 300 ? 240 : 300
                status.text = "XRack resized"
            }, for: .touchUpInside)
            let reattach = UIButton(type: .system)
            reattach.setTitle("Reattach XRack view", for: .normal)
            reattach.addAction(UIAction { [weak content, weak view] _ in
                guard let content, let view, let index = content.arrangedSubviews.firstIndex(of: view) else { return }
                view.removeFromSuperview()
                content.insertArrangedSubview(view, at: index)
                status.text = "XRack reattached"
            }, for: .touchUpInside)
            let activate = UIButton(type: .system)
            activate.setTitle("Activate XRack increment", for: .normal)
            activate.addAction(UIAction { [weak view] _ in
                guard let view else { return }
                let increment = self.element(named: "Increment", in: view.subviews)
                status.text = increment?.accessibilityActivate() == true
                    ? "XRack accessibility action accepted" : "Missing XRack accessibility action"
            }, for: .touchUpInside)
            let compose = UIButton(type: .system)
            compose.setTitle("Probe XRack input method", for: .normal)
            compose.addAction(UIAction { [weak view] _ in
                guard let input = view?.subviews.compactMap({ $0 as? UITextView })
                    .first(where: { $0.isFirstResponder }) else {
                    status.text = "XRack editor has no UIKit first responder"
                    return
                }
                Task { @MainActor in
                    do {
                        if input.markedTextRange != nil { input.unmarkText() }
                        let before = try component.int("text-edits")
                        input.selectedRange = NSRange(location: 1, length: 3)
                        for preedit in ["ni", "nihao", "你好"] {
                            input.setMarkedText(preedit, selectedRange: NSRange(location: preedit.utf16.count, length: 0))
                            let pending = try component.int("text-edits")
                            guard before == pending, input.markedTextRange != nil else {
                                status.text = "XRack preedit failed at \(preedit): edits \(before)→\(pending), marked \(input.markedTextRange != nil)"
                                return
                            }
                            // Simulate separate input events so UIKit can lay out each marked range.
                            try await Task.sleep(for: .milliseconds(32))
                        }
                        if ProcessInfo.processInfo.arguments.contains("--ime-cleared-mark") {
                            // Reproduce the temporary buffer UIKit can report between mark updates.
                            if input.text == "a你好cd" {
                                input.textStorage.deleteCharacters(in: NSRange(location: 1, length: 2))
                                input.selectedRange = NSRange(location: 1, length: 0)
                            }
                            guard input.text == "acd" else {
                                status.text = "XRack IME probe did not produce the cleared buffer"
                                return
                            }
                        }
                        input.unmarkText()
                        let exactSelection = input.selectedRange == NSRange(location: 3, length: 0)
                        let edits = try component.int("text-edits")
                        status.text = exactSelection && input.text == "a你好cd" && edits == before + 1
                            ? "XRack input method passed"
                            : "XRack input method failed: selection \(input.selectedRange), edits \(edits), text \(input.text ?? "")"
                    } catch { status.text = error.localizedDescription }
                }
            }, for: .touchUpInside)
            content.insertArrangedSubview(compose, at: 1)
            let bridge = UIButton(type: .system)
            bridge.setTitle("Probe XRack host bridge", for: .normal)
            bridge.addAction(UIAction { _ in
                do {
                    try component.set("query", to: .string("订单🚀"))
                    try component.set("requests-enabled", to: .bool(true))
                    try component.set("level", to: .float(37.5))
                    try component.on("resolve") { owner, values in
                        let expected = try [owner.value("query"), owner.value("requests-enabled"),
                                            owner.value("count"), owner.value("level")]
                        guard values == expected else {
                            throw XRackErrorProbe.mismatchedArguments
                        }
                        try owner.set("host-note", to: .string("Native Swift"))
                        return .string("Host confirmed 订单🚀")
                    }
                    let result = try component.invoke("send", [component.value("query"),
                        component.value("requests-enabled"), component.value("count"), component.value("level")])
                    let note = try component.value("host-note")
                    let rejected = (try? component.invoke("send", [.int(1)])) == nil
                    try self.verifyModel(component)
                    status.text = result == .string("Host confirmed 订单🚀") && note == .string("Native Swift") && rejected
                        ? "XRack host bridge passed" : "XRack host bridge returned unexpected values"
                } catch { status.text = error.localizedDescription }
            }, for: .touchUpInside)
            content.addArrangedSubview(bridge)
            content.addArrangedSubview(read)
            content.addArrangedSubview(set)
            content.addArrangedSubview(resize)
            content.addArrangedSubview(reattach)
            content.addArrangedSubview(activate)
        } catch {
            status.text = error.localizedDescription
        }
    }

    private func addGeometryTestViews(to host: UIView) {
        let reference = UIView()
        reference.translatesAutoresizingMaskIntoConstraints = false
        reference.isUserInteractionEnabled = false
        reference.isAccessibilityElement = true
        reference.accessibilityIdentifier = "uikit-safe-area"
        reference.accessibilityLabel = "UIKit safe area"
        host.insertSubview(reference, at: 0)
        let safeArea = host.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            reference.leadingAnchor.constraint(equalTo: safeArea.leadingAnchor),
            reference.trailingAnchor.constraint(equalTo: safeArea.trailingAnchor),
            reference.topAnchor.constraint(equalTo: safeArea.topAnchor),
            reference.bottomAnchor.constraint(equalTo: safeArea.bottomAnchor),
        ])
        let rotate = UIButton(type: .system)
        rotate.setTitle("Rotate UIKit scene", for: .normal)
        rotate.translatesAutoresizingMaskIntoConstraints = false
        rotate.addAction(UIAction { [weak host, weak rotate] _ in
            let preferences = UIWindowScene.GeometryPreferences.iOS(interfaceOrientations: .landscapeLeft)
            host?.window?.windowScene?.requestGeometryUpdate(preferences) { error in
                rotate?.accessibilityValue = error.localizedDescription
            }
        }, for: .touchUpInside)
        host.addSubview(rotate)
        NSLayoutConstraint.activate([
            rotate.topAnchor.constraint(equalTo: safeArea.topAnchor, constant: 4),
            rotate.trailingAnchor.constraint(equalTo: safeArea.trailingAnchor, constant: -8),
        ])
    }

    private func showSystemBars(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "SystemBarsConsumer")
        let controller = XRackViewController(component: component, systemBars: XRackSystemBars(content: .dark))
        window.rootViewController = controller
        controller.xrackView.onFirstFrame = { [weak controller, weak component] in
            guard let controller, let component else { return }
            Self.reportStatusBar(of: controller, in: component)
        }
        try component.on("system-bars") { [weak controller] owner, arguments in
            guard let controller, arguments.count == 2,
                  case let .bool(dark) = arguments[0],
                  case let .bool(immersive) = arguments[1] else { return nil }
            controller.systemBars = XRackSystemBars(statusBarVisible: !immersive,
                navigationBarVisible: !immersive, content: dark ? .light : .dark)
            Self.reportStatusBar(of: controller, in: owner)
            return nil
        }
    }

    private static func reportStatusBar(of controller: XRackViewController, in component: XRackComponent) {
        let options = controller.systemBars
        Task { @MainActor [weak controller, weak component] in
            for _ in 0..<60 {
                guard let controller, let component, controller.systemBars == options else { return }
                if let manager = controller.view.window?.windowScene?.statusBarManager,
                   manager.isStatusBarHidden == !options.statusBarVisible,
                   manager.isStatusBarHidden || manager.statusBarStyle == controller.preferredStatusBarStyle {
                    let icons = manager.statusBarStyle == .lightContent ? "light" : "dark"
                    let status = manager.isStatusBarHidden ? "hidden" : "visible, \(icons) icons"
                    try? component.set("native-status", to: .string("Native status bar: \(status)"))
                    return
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
    }

    private func showDocumentSender(in parent: UIStackView, status: UILabel) throws {
        let note = FileManager.default.temporaryDirectory.appendingPathComponent("shared note.xrnote")
        try Data("Hello from UIKit".utf8).write(to: note, options: .atomic)
        let send = UIButton(type: .system)
        send.setTitle("Open note in another app", for: .normal)
        send.addAction(UIAction { [weak self, weak send] _ in
            guard let self, let send else { return }
            let interaction = UIDocumentInteractionController(url: note)
            interaction.uti = "dev.xrack.xrnote"
            self.documentSender = interaction
            if !interaction.presentOpenInMenu(from: send.bounds, in: send, animated: true) {
                status.text = "No document handler is installed"
            }
        }, for: .touchUpInside)
        parent.addArrangedSubview(send)
    }

    private func showDocumentImport(in parent: UIStackView, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "DocumentConsumer")
        let view = XRackView(component: component)
        view.heightAnchor.constraint(equalToConstant: 280).isActive = true
        parent.addArrangedSubview(view)

        let folder = FileManager.default.temporaryDirectory
        let first = folder.appendingPathComponent("sdk-first.xrnote")
        let second = folder.appendingPathComponent("sdk-second.xrnote")
        let large = folder.appendingPathComponent("sdk-large.xrnote")
        try Data("Hello once".utf8).write(to: first, options: .atomic)
        try Data("收到第二份文档".utf8).write(to: second, options: .atomic)
        try Data(repeating: 0, count: 8192).write(to: large, options: .atomic)
        let importButton = UIButton(type: .system)
        importButton.setTitle("Import SDK batch", for: .normal)
        importButton.addAction(UIAction { [weak self, weak component] _ in
            if let component { self?.receiveDocuments([first, second], into: component) }
        }, for: .touchUpInside)
        let overflow = UIButton(type: .system)
        overflow.setTitle("Import over limit", for: .normal)
        overflow.addAction(UIAction { [weak self, weak component] _ in
            if let component { self?.receiveDocuments([first, large], into: component) }
        }, for: .touchUpInside)
        parent.addArrangedSubview(importButton)
        parent.addArrangedSubview(overflow)
    }

    private func receiveDocuments(_ urls: [URL], into component: XRackComponent) {
        documentImport?.cancel()
        documentImport = Task { @MainActor [weak component] in
            guard let component else { return }
            do {
                let batch = try await XRackOpenedDocuments.copy(from: urls, maxTotalBytes: 4096)
                let text = try batch.files.map {
                    try String(contentsOf: $0, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
                }.joined(separator: " | ")
                try component.set("document-status", to: .string("Documents received"))
                try component.set("contents", to: .string(text))
                try component.setInt("deliveries", to: component.int("deliveries") + 1)
            } catch is CancellationError {
                return
            } catch {
                try? component.set("document-status", to: .string("Could not open documents: \(error.localizedDescription)"))
            }
        }
    }

    private func showNetwork(in parent: UIStackView, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "NetworkConsumer")
        let view = XRackView(component: component)
        view.heightAnchor.constraint(equalToConstant: 300).isActive = true
        let monitor = XRackNetworkMonitor()
        networkMonitor = monitor
        networkUpdates = Task { @MainActor [weak component] in
            for await status in monitor.updates {
                guard !Task.isCancelled, let component else { break }
                do {
                    let name = switch status.availability {
                    case .available: "Available"
                    case .unavailable: "Unavailable"
                    case .unknown: "Unknown"
                    }
                    try component.set("network-status", to: .string(name))
                    try component.set("metered", to: .string(Self.describe(status.metered)))
                    try component.set("low-data", to: .string(Self.describe(status.constrained)))
                    try component.setInt("samples", to: component.int("samples") + 1)
                } catch {
                    NSLog("XRack network display: %@", error.localizedDescription)
                    break
                }
            }
        }
        try component.on("stop-monitoring") { [weak self] owner, _ in
            self?.stopNetwork()
            try owner.set("monitoring", to: .bool(false))
            return nil
        }
        parent.addArrangedSubview(view)
    }

    private static func describe(_ value: Bool?) -> String {
        switch value {
        case true?: "Yes"
        case false?: "No"
        case nil: "Unknown"
        }
    }

    private func stopNetwork() {
        networkUpdates?.cancel()
        networkUpdates = nil
        networkMonitor?.cancel()
        networkMonitor = nil
    }

    private func showLocalNotifications(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(
            module: module, interface: interface, exportedName: "LocalNotificationsConsumer"
        )
        let app = UIApplication.shared.delegate as? ConsumerApp
        app?.onReminderActivation = { [weak component] activation in
            try? component?.set("activation", to: .string("Opened \(activation.id): \(activation.route)"))
        }
        if let activation = app?.reminderActivation { app?.onReminderActivation?(activation) }
        window.rootViewController = XRackViewController(component: component)

        try component.on("authorize") { [weak self] owner, _ in
            self?.submitReminderOperation(on: owner) { [weak owner] in
                _ = try await XRackLocalNotifications.requestAuthorization()
                return try await Self.updateReminderAuthorization(on: owner)
            }
            return nil
        }
        try component.on("schedule-reminder") { [weak self] owner, _ in
            self?.submitReminderOperation(on: owner) {
                try await XRackLocalNotifications.schedule(.init(
                    id: "field-trip", title: "XRack field trip", body: "Review the itinerary",
                    route: "itinerary/42", delay: 4
                ))
                return "Reminder scheduled"
            }
            return nil
        }
        try component.on("schedule-cancelable") { [weak self] owner, _ in
            self?.submitReminderOperation(on: owner) {
                try await XRackLocalNotifications.schedule(.init(
                    id: "discard", title: "XRack canceled reminder", body: "This reminder will be canceled",
                    delay: 60
                ))
                let requests = await UNUserNotificationCenter.current().pendingNotificationRequests()
                return requests.contains { $0.identifier == "discard" } ? "Cancelable reminder scheduled" : "Reminder missing"
            }
            return nil
        }
        try component.on("cancel-reminder") { [weak self] owner, _ in
            self?.submitReminderOperation(on: owner) {
                XRackLocalNotifications.cancel(id: "discard")
                let requests = await UNUserNotificationCenter.current().pendingNotificationRequests()
                return requests.contains { $0.identifier == "discard" } ? "Reminder still pending" : "Reminder canceled"
            }
            return nil
        }
        submitReminderOperation(on: component) { [weak component] in
            try await Self.updateReminderAuthorization(on: component)
        }
    }

    private static func updateReminderAuthorization(on component: XRackComponent?) async throws -> String {
        let status = await XRackLocalNotifications.authorizationStatus()
        let enabled = [.authorized, .provisional, .ephemeral].contains(status)
        try component?.set("authorized", to: .bool(enabled))
        return enabled ? "Reminders enabled" : "Permission required"
    }

    private func submitReminderOperation(
        on component: XRackComponent?, _ operation: @escaping @MainActor () async throws -> String
    ) {
        guard reminderTask == nil else { return }
        reminderTask = Task { [weak self, weak component] in
            defer { self?.reminderTask = nil }
            do {
                let status = try await operation()
                guard !Task.isCancelled else { return }
                try component?.set("status", to: .string(status))
            } catch {
                guard !Task.isCancelled else { return }
                try? component?.set("status", to: .string(error.localizedDescription))
            }
        }
    }

    private func showDocumentPicker(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "DocumentPickerConsumer")
        let host = XRackViewController(component: component)
        let fixtures = URL.documentsDirectory.appendingPathComponent("SDK Document Fixtures", isDirectory: true)
        try FileManager.default.createDirectory(at: fixtures, withIntermediateDirectories: true)
        try "Imported field report".write(to: fixtures.appendingPathComponent("xrack-sdk-input.txt"), atomically: true, encoding: .utf8)
        for (callback, save) in [("open-document", false), ("save-document", true)] {
            try component.on(callback) { [weak self, weak host] owner, _ in
                if let self, let host { try self.runDocumentPicker(from: host, owner: owner, save: save) }
                return nil
            }
        }
        window.rootViewController = host
    }

    private func runDocumentPicker(from host: UIViewController, owner: XRackComponent, save: Bool) throws {
        guard fileTask == nil else { return }
        try owner.set("busy", to: .bool(true))
        fileTask = Task { @MainActor [weak self, weak owner] in
            defer {
                self?.fileTask = nil
                if !Task.isCancelled { try? owner?.set("busy", to: .bool(false)) }
            }
            do {
                if save {
                    guard let original = self?.pickedDocuments?.files.first else { return }
                    let staging = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                    try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
                    defer { try? FileManager.default.removeItem(at: staging) }
                    let output = staging.appendingPathComponent("xrack-sdk-export.txt")
                    try FileManager.default.copyItem(at: original, to: output)
                    let saved = try await XRackDocumentPicker.exportFile(output, from: host)
                    try owner?.set("document-status", to: .string(saved ? "Document exported" : "Save canceled"))
                } else if let batch = try await XRackDocumentPicker.pickFiles(from: host, contentTypes: [.plainText], maxTotalBytes: 16_384),
                          let file = batch.files.first {
                    let text = try String(contentsOf: file, encoding: .utf8)
                    try owner?.set("contents", to: .string(text))
                    try owner?.set("has-document", to: .bool(true))
                    self?.pickedDocuments = batch
                    try owner?.set("document-status", to: .string("Document imported"))
                } else {
                    try owner?.set("document-status", to: .string("Open canceled"))
                }
            } catch is CancellationError {
                return
            } catch {
                try? owner?.set("document-status", to: .string(error.localizedDescription))
            }
        }
    }

    private func showShareSheet(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "ShareSheetConsumer")
        let host = XRackViewController(component: component)
        let actions: [(String, UInt64?)] = [("share-text", nil), ("share-files", 64 * 1024 * 1024), ("share-small-budget", 1)]
        for (callback, budget) in actions {
            try component.on(callback) { [weak self, weak host] owner, _ in
                if let self, let host { try self.share(from: host, owner: owner, budget: budget) }
                return nil
            }
        }
        window.rootViewController = host
    }

    private func share(from host: XRackViewController, owner: XRackComponent, budget: UInt64?) throws {
        guard shareTask == nil else { return }
        try owner.set("busy", to: .bool(true))
        try owner.set("share-status", to: .string("Sharing"))
        shareTask = Task { @MainActor [weak self, weak owner] in
            defer {
                self?.shareTask = nil
                if !Task.isCancelled { try? owner?.set("busy", to: .bool(false)) }
            }
            do {
                let confirmed: Bool
                let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                defer { try? FileManager.default.removeItem(at: directory) }
                let documents = [("report.txt", "Inspection passed"), ("audit.txt", "Checklist saved")]
                let clipboardBefore = UIPasteboard.general.changeCount
                if let budget {
                    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                    let urls = try documents.map { name, contents in
                        let url = directory.appendingPathComponent(name)
                        try contents.write(to: url, atomically: true, encoding: .utf8)
                        return url
                    }
                    confirmed = try await XRackShareSheet.shareFiles(urls, from: host, anchor: host.xrackView, maxTotalBytes: budget)
                } else {
                    confirmed = try await XRackShareSheet.shareText("XRack share note", from: host, anchor: host.xrackView)
                }
                var status = confirmed ? "Share confirmed" : "Share canceled"
                if confirmed, budget != nil, UIPasteboard.general.changeCount != clipboardBefore {
                    do {
                        let items = try await Self.copiedDocuments(UIPasteboard.general.itemProviders)
                        status = items == documents.map(\.1) ? "Copied both documents" : "Copied unexpected documents"
                    } catch {
                        status = "Could not read copied documents: \(error.localizedDescription)"
                    }
                }
                try owner?.set("share-status", to: .string(status))
            } catch is CancellationError {
                return
            } catch {
                try? owner?.set("share-status", to: .string("Share failed"))
            }
        }
    }

    private static func copiedDocuments(_ items: [NSItemProvider]) async throws -> [String] {
        var texts: [String] = []
        for item in items {
            let fileURL = item.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
            let type = fileURL ? UTType.fileURL.identifier : UTType.plainText.identifier
            let text = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<String, any Error>) in
                item.loadDataRepresentation(forTypeIdentifier: type) { data, error in
                    continuation.resume(with: Result {
                        if let error { throw error }
                        guard let data else { throw CocoaError(.fileReadCorruptFile) }
                        if fileURL {
                            guard let url = URL(dataRepresentation: data, relativeTo: nil) else {
                                throw CocoaError(.fileReadCorruptFile)
                            }
                            return try String(contentsOf: url, encoding: .utf8)
                        }
                        return String(decoding: data, as: UTF8.self)
                    })
                }
            }
            texts.append(text)
        }
        return texts
    }

    private func showPhotoPicker(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "PhotoPickerConsumer")
        let host = XRackViewController(component: component)
        for (callback, budget) in [("pick-photos", UInt64(64 * 1024 * 1024)), ("pick-small-budget", 1)] {
            try component.on(callback) { [weak self, weak host] owner, _ in
                if let self, let host { try self.pickPhotos(from: host, owner: owner, budget: budget) }
                return nil
            }
        }
        window.rootViewController = host
    }

    private func pickPhotos(from host: UIViewController, owner: XRackComponent, budget: UInt64) throws {
        guard photoTask == nil else { return }
        try owner.set("busy", to: .bool(true))
        try owner.set("photo-status", to: .string("Picking photos"))
        photoTask = Task { @MainActor [weak self, weak owner] in
            defer {
                self?.photoTask = nil
                if !Task.isCancelled { try? owner?.set("busy", to: .bool(false)) }
            }
            do {
                guard let photos = try await XRackPhotoPicker.pickImages(from: host, limit: 2, maxTotalBytes: budget) else {
                    try owner?.set("photo-status", to: .string("Photo selection canceled"))
                    return
                }
                let sizes = try await Task.detached { try Self.imageSizes(photos.files) }.value
                try Task.checkCancellation()
                try owner?.set("photo-sizes", to: .string(sizes))
                self?.selectedPhotos = photos
                try owner?.set("photo-status", to: .string("Imported \(photos.files.count) photos"))
            } catch is CancellationError {
                return
            } catch {
                try? owner?.set("photo-status", to: .string("Photo import failed"))
            }
        }
    }

    private nonisolated static func imageSizes(_ files: [URL]) throws -> String {
        try files.map { file in
            guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
                  let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as NSDictionary?,
                  let width = properties[kCGImagePropertyPixelWidth] as? Int,
                  let height = properties[kCGImagePropertyPixelHeight] as? Int else {
                throw CocoaError(.fileReadCorruptFile)
            }
            return "\(width)x\(height)"
        }.joined(separator: " | ")
    }

    private func showFileDrop(in host: UIViewController, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "FileDropConsumer")
        let view = XRackView(component: component)
        try component.on("imported") { owner, values in
            guard case .list(_, let items)? = values.first else { return nil }
            let contents = try items.compactMap { item -> String? in
                guard case .string(let path) = item else { return nil }
                let url = URL(fileURLWithPath: path)
                return "\(url.lastPathComponent): \(try String(contentsOf: url, encoding: .utf8))"
            }
            try owner.set("contents", to: .string(contents.joined(separator: " | ")))
            return nil
        }
        let controls = UIStackView()
        controls.axis = .vertical
        let status = UILabel()
        status.text = "No native drop yet"
        controls.addArrangedSubview(status)
        let stack = UIStackView(arrangedSubviews: [controls, view])
        stack.axis = .vertical
        stack.translatesAutoresizingMaskIntoConstraints = false
        host.view.addSubview(stack)
        let safe = host.view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: safe.topAnchor),
            stack.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
        ])
        let sources = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: sources, withIntermediateDirectories: true)
        fileDropFixtureDirectory = sources
        func sample(_ name: String, _ text: String, delay: Double = 0) throws -> NSItemProvider {
            let url = sources.appendingPathComponent(name)
            try text.write(to: url, atomically: true, encoding: .utf8)
            let provider = NSItemProvider()
            provider.suggestedName = name
            provider.registerFileRepresentation(forTypeIdentifier: UTType.plainText.identifier,
                                                fileOptions: [], visibility: .all) { completion in
                DispatchQueue.main.asyncAfter(deadline: .now() + delay) { completion(url, false, nil) }
                return nil
            }
            return provider
        }
        let first = try sample("巡检.TXT", "first", delay: 0.3)
        let second = try sample("next.md", "second")
        let wrong = try sample("wrong.png", "second")
        for (label, providers, invalidate) in [
            ("Drop two documents", [first, second], false),
            ("Drop mixed batch", [first, wrong], false),
            ("Disable target during copy", [first, second], true),
        ] {
            let button = UIButton(type: .system)
            button.setTitle(label, for: .normal)
            button.addAction(UIAction { [weak view] _ in
                guard let view,
                      let interaction = view.interactions.compactMap({ $0 as? UIDropInteraction }).first,
                      let delegate = interaction.delegate else { return }
                try? component.set("accepting", to: .bool(true))
                view.requestFrame()
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.10) {
                    let session = FileDropFixtureSession(providers)
                    guard delegate.dropInteraction?(interaction, canHandle: session) == true,
                          delegate.dropInteraction?(interaction, sessionDidUpdate: session).operation == .copy
                    else {
                        status.text = "Native drop rejected"
                        return
                    }
                    delegate.dropInteraction?(interaction, performDrop: session)
                    delegate.dropInteraction?(interaction, sessionDidEnd: session)
                    if invalidate { try? component.set("accepting", to: .bool(false)) }
                    status.text = "Native copy requested"
                }
            }, for: .touchUpInside)
            controls.addArrangedSubview(button)
        }
    }

    private func showDeviceAuthentication(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "DeviceLock")
        try component.on("lock") { owner, _ in
            try owner.set("unlocked", to: .bool(false))
            try owner.set("status", to: .string("Locked"))
            return nil
        }
        try component.on("verify") { [weak self] owner, _ in
            guard let self, self.deviceAuthentication == nil else { return nil }
            try owner.set("busy", to: .bool(true))
            try owner.set("status", to: .string("Waiting for system verification"))
            self.deviceAuthentication = Task { @MainActor [weak self, weak owner] in
                defer { self?.deviceAuthentication = nil }
                do {
                    let result = try await XRackDeviceAuthentication.authenticate(reason: "Unlock the private note")
                    let status = switch result {
                    case .authenticated: "Verified"
                    case .canceled: "Verification canceled"
                    case .unavailable: "Set a device screen lock first"
                    }
                    try owner?.set("unlocked", to: .bool(result == .authenticated))
                    try owner?.set("status", to: .string(status))
                    try owner?.set("busy", to: .bool(false))
                } catch is CancellationError {
                    return
                } catch {
                    try? owner?.set("status", to: .string(error.localizedDescription))
                    try? owner?.set("busy", to: .bool(false))
                }
            }
            return nil
        }
        window.rootViewController = XRackViewController(component: component)
    }

    private static func payload(_ activity: NSUserActivity?) -> Data? {
        guard activity?.activityType == activityType else { return nil }
        return activity?.userInfo?[stateKey] as? Data
    }

    private func restorationComponent(module: URL, interface: URL, saved: Data?) throws -> XRackComponent {
        let component = try XRackComponent(module: module, interface: interface,
            exportedName: "RestorationConsumer", restoring: saved)
        if saved != nil { _ = try component.invoke("restore-navigation") }
        return component
    }

    private func showRestoration(
        in content: UIStackView, status: UILabel, module: URL, interface: URL, saved: Data?
    ) throws {
        let component: XRackComponent
        if let saved {
            awaitingRestoration = false
            do {
                component = try restorationComponent(module: module, interface: interface, saved: saved)
                status.text = "iOS scene restored"
                NSLog("XRACK_IOS_SCENE_RESTORED")
            } catch {
                NSLog("XRack scene restore failed: %@", error.localizedDescription)
                component = try restorationComponent(module: module, interface: interface, saved: nil)
                status.text = "Fresh iOS scene"
            }
        } else {
            component = try restorationComponent(module: module, interface: interface, saved: nil)
            status.text = "Fresh iOS scene"
        }
        status.accessibilityIdentifier = "xrack-restoration-\(ProcessInfo.processInfo.processIdentifier)"
        let view = XRackView(component: component)
        view.heightAnchor.constraint(equalToConstant: 310).isActive = true
        restorationView = view
        restorationStatus = status
        content.addArrangedSubview(view)
    }

    private func makeWorkspace(
        _ name: String, module: URL, interface: URL, saved: Data?
    ) throws -> XRackComponent {
        let component = try XRackComponent(module: module, interface: interface,
            exportedName: "WorkspaceConsumer", restoring: saved)
        try component.set("workspace", to: .string(name))
        return component
    }

    private func showWorkspace(
        _ name: String, in content: UIStackView, status: UILabel, window: UIWindow,
        module: URL, interface: URL, saved: Data?
    ) throws {
        let component: XRackComponent
        do {
            component = try makeWorkspace(name, module: module, interface: interface, saved: saved)
        } catch {
            guard saved != nil else { throw error }
            NSLog("XRack workspace restore failed: %@", error.localizedDescription)
            component = try makeWorkspace(name, module: module, interface: interface, saved: nil)
        }
        if saved != nil { awaitingRestoration = false }
        status.text = "Workspace \(name)"
        status.accessibilityIdentifier = "xrack-workspace-\(window.windowScene?.session.persistentIdentifier ?? name)"
        let peer = name == "A" ? "B" : "A"
        let open = UIButton(type: .system)
        open.setTitle("Show window \(peer)", for: .normal)
        open.isEnabled = UIApplication.shared.supportsMultipleScenes
        open.addAction(UIAction { [weak window, weak status] _ in
            let peerSession = UIApplication.shared.openSessions.first {
                $0.userInfo?[Self.workspaceKey] as? String == peer
            }
            window?.endEditing(true)
            let options = UIWindowScene.ActivationRequestOptions()
            options.requestingScene = window?.windowScene
            let activity = NSUserActivity(activityType: Self.workspaceKey)
            activity.addUserInfoEntries(from: [Self.workspaceKey: peer])
            UIApplication.shared.requestSceneSessionActivation(
                peerSession, userActivity: peerSession == nil ? activity : nil, options: options
            ) { error in status?.text = error.localizedDescription }
        }, for: .touchUpInside)
        let view = XRackView(component: component)
        view.heightAnchor.constraint(equalToConstant: 180).isActive = true
        let draft = UIButton(type: .system)
        draft.setTitle("Commit \(name) draft", for: .normal)
        draft.addAction(UIAction { [weak view, weak status] _ in
            guard let view, view.window?.isKeyWindow == true,
                  let editor = view.subviews.compactMap({ $0 as? UITextView }).first(where: { $0.isFirstResponder }) else {
                status?.text = "Workspace \(name) has no active text responder"
                return
            }
            editor.insertText(name == "A" ? "alpha" : "beta")
            view.window?.endEditing(true)
        }, for: .touchUpInside)
        restorationView = view
        restorationStatus = status
        content.addArrangedSubview(open)
        content.addArrangedSubview(draft)
        content.addArrangedSubview(view)
    }

    private func showNavigation(in window: UIWindow, module: URL, interface: URL) throws {
        let home = UIViewController()
        home.title = "Native navigation home"
        home.view.backgroundColor = .systemBackground

        let component = try XRackComponent(module: module, interface: interface, exportedName: "BackConsumer")
        let surface = XRackView(component: component)
        let screen = UIViewController()
        screen.title = "XRack navigation"
        screen.view = surface
        screen.navigationItem.hidesBackButton = true
        screen.navigationItem.leftBarButtonItem = UIBarButtonItem(
            title: "Native Back", primaryAction: UIAction { [weak screen, weak surface] _ in
                if surface?.handleBack() != true { screen?.navigationController?.popViewController(animated: true) }
            })
        screen.navigationItem.rightBarButtonItem = UIBarButtonItem(
            title: "Escape probe", primaryAction: UIAction { [weak surface] _ in
                _ = surface?.accessibilityPerformEscape()
            })
        let navigation = UINavigationController(rootViewController: home)
        window.rootViewController = navigation
        navigation.pushViewController(screen, animated: false)
    }

    private func element(named label: String, in elements: [Any]) -> UIAccessibilityElement? {
        for case let object as NSObject in elements {
            if let element = object as? UIAccessibilityElement, element.accessibilityLabel == label {
                return element
            }
            if let result = element(named: label, in: object.accessibilityElements ?? []) {
                return result
            }
        }
        return nil
    }

    private func verifyModel(_ component: XRackComponent) throws {
        let snapshot = try component.value("orders")
        guard case .list("MobileOrder", let rows) = snapshot,
              let first = rows.first,
              case .record("MobileOrder", let firstFields) = first,
              firstFields["tags"] == .list(elementType: "string", values: [.string("待发")]),
              firstFields["identifiers"] == .list(elementType: "int", values: [.int(3), .int(7)]) else {
            throw XRackErrorProbe.mismatchedModel
        }
        try component.on("choose") { _, inputs in
            guard case .list("MobileOrder", let rows)? = inputs.first else { throw XRackErrorProbe.mismatchedArguments }
            return rows.first
        }
        guard try component.invoke("choose", [snapshot]) == first else { throw XRackErrorProbe.mismatchedArguments }
        let model = try component.recordModel("orders")
        try component.set("orders", to: snapshot)
        guard case .record("MobileOrder", var secondFields) = try model.row(at: 1) else {
            throw XRackErrorProbe.mismatchedModel
        }
        secondFields["title"] = .string("第二")
        var addedFields = firstFields
        addedFields["title"] = .string("第三🚀")
        let updated = XRackValue.record(type: "MobileOrder", fields: secondFields)
        let added = XRackValue.record(type: "MobileOrder", fields: addedFields)
        try model.replace(at: 1, with: updated)
        try model.append(added)
        try model.move(from: 2, to: 0)
        try model.remove(at: 1)
        let invalid = XRackValue.record(type: "MobileOrder", fields: ["title": .string("Invalid")])
        let invalidRejected = (try? model.replace(at: 0, with: invalid)) == nil
        let readOnlyRejected = (try? component.recordModel("order-view").move(from: 0, to: 1)) == nil
        guard invalidRejected, readOnlyRejected,
              try model.count() == 2, try model.row(at: 0) == added, try model.row(at: 1) == updated else {
            throw XRackErrorProbe.mismatchedModel
        }
    }

    private enum XRackErrorProbe: Error { case mismatchedArguments, mismatchedModel }
}
