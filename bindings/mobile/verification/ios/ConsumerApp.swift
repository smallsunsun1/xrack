import ConsumerUI
import UIKit
import XRackMobile

@main
final class ConsumerApp: UIResponder, UIApplicationDelegate {}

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
    }

    func sceneDidDisconnect(_ scene: UIScene) {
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
            if arguments.contains("--sound-effect") || arguments.contains("--media-player") {
                let name = arguments.contains("--media-player") ? "MobileVideo" : "SoundDemo"
                let component = try XRackComponent(module: module, interface: interface, exportedName: name)
                window.rootViewController = XRackViewController(component: component)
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
