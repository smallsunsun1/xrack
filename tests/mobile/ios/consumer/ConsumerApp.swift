import AVFAudio
import ConsumerUI
import ImageIO
import SwiftUI
import UIKit
import XRackMobile
import UniformTypeIdentifiers
import UserNotifications

@MainActor
private func verifyPredictionAnchor(_ input: UITextView) async throws -> Bool {
    guard let host = input.superview else { return false }
    let frame = input.frame
    var previous: CGFloat?
    // Use UTF-16 stops either side of a supplementary character. The same
    // marked buffer must stay live as the suggestion caret moves.
    for offset in [1, 3, 1] {
        input.setMarkedText("拼🚀音", selectedRange: NSRange(location: offset, length: 0))
        var matched = false
        for _ in 0..<90 {
            try await Task.sleep(for: .milliseconds(16))
            guard input.frame == frame, input.text == "a拼🚀音cd",
                  input.selectedRange == NSRange(location: 1 + offset, length: 0),
                  let mark = input.markedTextRange, let selection = input.selectedTextRange else { return false }
            let caret = input.convert(input.caretRect(for: selection.end), to: host)
            let candidate = input.convert(input.firstRect(for: mark), to: host)
            guard host.bounds.intersects(caret), !caret.isEmpty,
                  abs(candidate.minX - caret.minX) < 1, abs(candidate.minY - caret.minY) < 1 else { continue }
            if let previous, offset == 3 ? caret.minX <= previous : caret.minX >= previous { continue }
            previous = caret.minX
            matched = true
            break
        }
        if !matched { return false }
    }
    return true
}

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
private func audioLifecycleFixture(component: XRackComponent, routeChanges: Bool = false) -> UIViewController {
    let host = UIViewController()
    let controls: [UIButton]
    if routeChanges {
        let change = UIButton(type: .system)
        change.setTitle("Keep audio output", for: .normal)
        change.addAction(UIAction { _ in
            let session = AVAudioSession.sharedInstance()
            for reason in [AVAudioSession.RouteChangeReason.newDeviceAvailable, .override, .oldDeviceUnavailable] {
                NotificationCenter.default.post(name: AVAudioSession.routeChangeNotification, object: session, userInfo: [
                    AVAudioSessionRouteChangeReasonKey: reason.rawValue,
                    AVAudioSessionRouteChangePreviousRouteKey: session.currentRoute,
                ])
            }
        }, for: .touchUpInside)
        let unplug = UIButton(type: .system)
        unplug.setTitle("Disconnect audio output", for: .normal)
        unplug.addAction(UIAction { _ in
            NotificationCenter.default.post(name: AVAudioSession.routeChangeNotification,
                object: AVAudioSession.sharedInstance(), userInfo: [
                    AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue,
                ])
        }, for: .touchUpInside)
        controls = [change, unplug]
    } else {
        let interrupt = UIButton(type: .system)
        interrupt.setTitle("Interrupt audio", for: .normal)
        interrupt.addAction(UIAction { _ in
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
        controls = [interrupt]
    }
    // XRackView fills the remaining space and has no intrinsic height.
    // Size the native controls so they cannot expand to cover the surface.
    let layout = UIStackView(arrangedSubviews: controls)
    for control in controls {
        control.heightAnchor.constraint(equalToConstant: 44).isActive = true
    }
    layout.addArrangedSubview(XRackView(component: component))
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

@MainActor
private final class ScreenAwakeFixture: UIViewController {
    private let primary: XRackView
    private let secondary: XRackView
    private var first: XRackScreenAwakeRequest?
    private var extra: XRackScreenAwakeRequest?
    private var other: XRackScreenAwakeRequest?
    private let timer = UILabel()
    private let background = UILabel()

    init(primary: XRackComponent, secondary: XRackComponent) {
        self.primary = XRackView(component: primary)
        self.secondary = XRackView(component: secondary)
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        let panels = UIStackView(arrangedSubviews: [primary, secondary])
        panels.distribution = .fillEqually
        panels.heightAnchor.constraint(equalToConstant: 160).isActive = true
        let controls = UIStackView()
        controls.axis = .vertical
        func button(_ title: String, _ handler: @escaping @MainActor () -> Void) {
            let button = UIButton(type: .system)
            button.setTitle(title, for: .normal)
            button.addAction(UIAction { _ in handler() }, for: .touchUpInside)
            controls.addArrangedSubview(button)
        }
        button("Hold primary") { [weak self] in
            if let self, self.first == nil { self.first = self.primary.keepScreenAwake() }
        }
        button("Hold extra") { [weak self] in
            if let self, self.extra == nil { self.extra = self.primary.keepScreenAwake() }
        }
        button("Hold secondary") { [weak self] in
            if let self, self.other == nil { self.other = self.secondary.keepScreenAwake() }
        }
        button("Release primary") { [weak self] in
            self?.first?.cancel()
            self?.first = nil
        }
        button("Release extra") { [weak self] in
            self?.extra?.cancel()
            self?.extra = nil
        }
        button("Release secondary") { [weak self] in
            self?.other?.cancel()
            self?.other = nil
        }
        button("Toggle primary attachment") { [weak self, weak panels] in
            guard let self, let panels else { return }
            if self.primary.superview == nil { panels.insertArrangedSubview(self.primary, at: 0) }
            else { self.primary.removeFromSuperview() }
        }
        button("Toggle host awake flag") { [weak self] in
            guard let self, self.first == nil, self.extra == nil, self.other == nil else { return }
            UIApplication.shared.isIdleTimerDisabled.toggle()
        }
        button("Drop primary request") { [weak self] in self?.first = nil }
        button("Read idle timer") { [weak self] in
            self?.timer.text = UIApplication.shared.isIdleTimerDisabled ? "Idle timer disabled" : "Idle timer enabled"
        }
        controls.addArrangedSubview(timer)
        controls.addArrangedSubview(background)
        controls.addArrangedSubview(panels)
        controls.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(controls)
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            controls.topAnchor.constraint(equalTo: safe.topAnchor),
            controls.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 16),
            controls.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -16),
        ])
        NotificationCenter.default.addObserver(self, selector: #selector(recordBackground(_:)),
            name: UIScene.didEnterBackgroundNotification, object: nil)
    }

    @objc private func recordBackground(_ notification: Notification) {
        guard let scene = view.window?.windowScene, notification.object as? UIScene === scene else { return }
        background.text = UIApplication.shared.isIdleTimerDisabled
            ? "Background idle timer disabled" : "Background idle timer enabled"
    }
}

@MainActor
private final class CompositionLifecycle: ObservableObject {
    @Published private(set) var summary = "Mounts: 0, releases: 0"
    private var mounts = 0
    private var releases = 0

    func mount() {
        mounts += 1
        publish()
    }

    func release() {
        releases += 1
        publish()
    }

    private func publish() {
        let summary = "Mounts: \(mounts), releases: \(releases)"
        DispatchQueue.main.async { self.summary = summary }
    }
}

@MainActor
private struct SwiftUICompositionFixture: View {
    let first: XRackComponent
    let second: XRackComponent
    @StateObject private var lifecycle = CompositionLifecycle()
    @State private var alternateLabel = false
    @State private var alternateComponent = false
    @State private var shown = true

    private var component: XRackComponent { alternateComponent ? second : first }

    var body: some View {
        VStack {
            Text(lifecycle.summary)
            Button("Update host label") { alternateLabel.toggle() }
            Button("Replace XRack component") { alternateComponent.toggle() }
            Button("Toggle XRack view") { shown.toggle() }
            if shown {
                XRackContent(component, onMount: { _ in
                    lifecycle.mount()
                    return { lifecycle.release() }
                }).frame(height: 210)
            }
        }
        .onChange(of: alternateLabel) {
            let label = alternateLabel ? "Host label B" : "Host label A"
            try? first.set("host-label", to: .string(label))
            try? second.set("host-label", to: .string(label))
        }
    }
}

@MainActor
private struct SwiftUIScrollLocaleProbe: View {
    @Environment(\.locale) private var locale

    var body: some View {
        Text("SwiftUI locale: \(locale.identifier)")
    }
}

@MainActor
private struct SwiftUICompositionKeyboardFixture: View {
    let component: XRackComponent
    @State private var showHeader = false

    var body: some View {
        VStack {
            Button("Toggle host header") { showHeader.toggle() }
            if showHeader {
                Text("Host header visible").frame(height: 48)
            }
            XRackContent(component)
        }
    }
}

@MainActor
private struct SwiftUIFileDragFixture: View {
    let component: XRackComponent
    let files: [URL]
    @State private var mounted = true

    var body: some View {
        VStack {
            Button("Toggle file drag view") { mounted.toggle() }
            if mounted {
                XRackContent(component, onMount: { view in
                    try? component.set("drag-ready", to: .bool(false))
                    let preparation = Task { @MainActor [weak view] in
                        guard let view else { return }
                        do {
                            _ = try await view.attachFileDrag(anchor: "file-drag-handle", files: files)
                            try component.set("drag-ready", to: .bool(true))
                        } catch is CancellationError {
                            return
                        } catch {
                            try? component.set("contents", to: .string(error.localizedDescription))
                        }
                    }
                    return { preparation.cancel() }
                })
            }
        }
    }
}

@MainActor
private struct SwiftUIAwakeFixture: View {
    let component: XRackComponent
    @State private var awake = false
    @State private var shown = true
    @State private var timer = ""

    var body: some View {
        VStack {
            Button("Toggle SwiftUI request") { awake.toggle() }
            Button("Toggle SwiftUI view") { shown.toggle() }
            Button("Read idle timer") {
                timer = UIApplication.shared.isIdleTimerDisabled ? "Idle timer disabled" : "Idle timer enabled"
            }
            Text(timer)
            if shown {
                XRackContent(component, keepsScreenAwake: awake).frame(height: 220)
            }
        }
    }
}

@MainActor
private final class ScreenPrivacyFixture: UIViewController {
    private let screen: XRackView
    private let status = UILabel()

    init(component: XRackComponent) {
        screen = XRackView(component: component)
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        let capture = UIButton(type: .system)
        capture.setTitle("Simulate screen capture", for: .normal)
        capture.addAction(UIAction { [weak screen, weak capture] _ in
            guard let screen else { return }
            let active = screen.traitCollection.sceneCaptureState == .active
            screen.traitOverrides.sceneCaptureState = active ? .inactive : .active
            capture?.setTitle(active ? "Simulate screen capture" : "End simulated capture", for: .normal)
        }, for: .touchUpInside)
        let panels = UIStackView(arrangedSubviews: [status, capture, screen])
        panels.axis = .vertical
        panels.translatesAutoresizingMaskIntoConstraints = false
        screen.heightAnchor.constraint(equalToConstant: 280).isActive = true
        view.addSubview(panels)
        NSLayoutConstraint.activate([
            panels.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            panels.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 12),
            panels.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -12),
        ])
        do {
            try screen.component.on("privacy-changed") { [weak screen] _, arguments in
                if case let .bool(enabled)? = arguments.first {
                    try screen?.setScreenPrivacyEnabled(enabled)
                }
                return nil
            }
        } catch { status.text = error.localizedDescription }
        NotificationCenter.default.addObserver(self, selector: #selector(recordBackground(_:)),
            name: UIScene.didEnterBackgroundNotification, object: nil)
    }

    @objc private func recordBackground(_ notification: Notification) {
        guard let scene = view.window?.windowScene, notification.object as? UIScene === scene else { return }
        let covered = screen.subviews.contains { $0.accessibilityIdentifier == "xrack-screen-privacy" && !$0.isHidden }
        status.text = covered ? "Private screen covered in background" : "Private screen exposed in background"
    }
}

@main
final class ConsumerApp: UIResponder, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    fileprivate static let remindersFixture =
        Bundle.main.object(forInfoDictionaryKey: "XRackLocalNotificationsFixture") as? Bool == true
    fileprivate let reminderActivations = XRackLocalNotifications.ActivationQueue()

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
        didReceive response: UNNotificationResponse,
        withCompletionHandler completion: @escaping @Sendable () -> Void
    ) {
        Task { @MainActor in
            self.receiveReminder(response)
            // A foreground action can make UIKit update its scene snapshot on completion.
            completion()
        }
    }

    fileprivate func receiveReminder(_ response: UNNotificationResponse, in scene: UIScene? = nil) {
        guard let activation = XRackLocalNotifications.activation(from: response) else { return }
        let application = UIApplication.shared
        let target = scene ?? response.targetScene
        if application.supportsMultipleScenes,
           let sceneID = activation.targetContentIdentifier, sceneID != target?.session.persistentIdentifier,
           let requested = application.openSessions.first(where: { $0.persistentIdentifier == sceneID }) {
            guard reminderActivations.enqueue(activation, forScene: sceneID) else { return }
            if let mounted = requested.scene {
                (mounted.delegate as? ConsumerSceneDelegate)?.deliverReminders(in: mounted)
            }
            application.requestSceneSessionActivation(requested, userActivity: nil, options: nil) { error in
                NSLog("Could not activate the reminder window: %@", error.localizedDescription)
            }
            return
        }
        if let target {
            reminderActivations.enqueue(activation, forScene: target.session.persistentIdentifier)
            (target.delegate as? ConsumerSceneDelegate)?.deliverReminders(in: target)
            return
        }
        reminderActivations.enqueue(activation)
        let activeScenes = application.connectedScenes.filter { $0.activationState == .foregroundActive }
        if activeScenes.count == 1, let active = activeScenes.first {
            (active.delegate as? ConsumerSceneDelegate)?.deliverReminders(in: active, includingUntargeted: true)
        }
    }
}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    private static let activityType = "dev.xrack.consumer.restoration"
    private static let restorationHomeLink = "xrack-sdk-restore://home"
    private static let stateKey = "dev.xrack.consumer.screen-state"
    private static let workspaceKey = "dev.xrack.consumer.workspace"
    private static let savedProperties = ["draft", "save-count", "orders", "route-path", "route-arguments", "history-y"]

    var window: UIWindow?
    private weak var restorationView: XRackView?
    private var networkMonitor: XRackNetworkMonitor?
    private var networkUpdates: Task<Void, Never>?
    private var stateWriter: XRackStateWriter?
    private var stateUpdate: Task<Void, Never>?
    private var documentImport: Task<Void, Never>?
    private var deviceAuthentication: Task<Void, Never>?
    private var fileDropFixtureDirectory: URL?
    private var photoTask: Task<Void, Never>?
    private var selectedPhotos: XRackPhotoSelection?
    private var shareTask: Task<Void, Never>?
    private var fileTask: Task<Void, Never>?
    private var pickedDocuments: XRackOpenedDocuments?
    private var pastedClipboardImage: XRackOpenedDocuments?
    private var webOverlay: XRackAnchoredWebView?
    private var webUpdates: Task<Void, Never>?
    private var voiceCapture: XRackVoiceCapture?
    private var voicePlayback: XRackVoicePlayback?
    private var reportedPlayback = false
    private var voiceTask: Task<Void, Never>?
    private var voiceRecorder: XRackVoiceRecorder?
    private var voiceNote: URL?
    private var voiceNoteTask: Task<Void, Never>?
    private var voiceNoteExport: Task<Void, Never>?
    private var applicationLifecycle: XRackApplicationLifecycle?
    private var applicationLifecycleUpdates: Task<Void, Never>?
    private var mediaPermissionObservation: XRackMediaPermissions.Observation?
    private var mediaPermissionUpdates: Task<Void, Never>?
    private var reminderTask: Task<Void, Never>?
    private var credentialTask: Task<Void, Never>?
    private var locationTask: Task<Void, Never>?
    private var locationAuthorization: XRackSceneObservation<XRackLocationClient.Authorization>?
    private var locationAuthorizationUpdates: Task<Void, Never>?
    private var reminderSettings: XRackSceneObservation<XRackLocalNotifications.Settings>?
    private var reminderSettingsUpdates: Task<Void, Never>?
    private weak var reminderComponent: XRackComponent?
    private var reminderDeliveryCount = 0
    private weak var appLinksComponent: XRackComponent?
    private var cameraPhoto: XRackCapturedPhoto?
    private var mediaTask: Task<Void, Never>?
    private var selectedDirectory: XRackDocumentDirectory?
    private var documentSender: UIDocumentInteractionController?
    private weak var restorationStatus: UILabel?
    private var awaitingRestoration = false
    private var pendingRestorationHomeLink = false
    private var workspace: String?
    private var motionFixture: MotionFixture?
    private var scrollMomentumProbe: ScrollMomentumProbe?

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
        XRackAppLinks.incomingURLs(from: options).forEach(receiveAppLink)
        if let response = options.notificationResponse {
            (UIApplication.shared.delegate as? ConsumerApp)?.receiveReminder(response, in: scene)
        }
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        stateUpdate?.cancel()
        stateWriter?.close()
        stateWriter = nil
        mediaPermissionUpdates?.cancel()
        mediaPermissionObservation?.cancel()
        webUpdates?.cancel()
        webOverlay?.close()
        voicePlayback?.stop()
        voiceCapture?.stop()
        voiceTask?.cancel()
        voiceNoteTask?.cancel()
        voiceNoteExport?.cancel()
        voiceRecorder = nil
        if let voiceNote { try? FileManager.default.removeItem(at: voiceNote) }
        voiceNote = nil
        applicationLifecycle?.cancel()
        applicationLifecycleUpdates?.cancel()
        selectedDirectory = nil
        mediaTask?.cancel()
        cameraPhoto = nil
        appLinksComponent = nil
        locationTask?.cancel()
        credentialTask?.cancel()
        reminderTask?.cancel()
        reminderComponent = nil
        reminderSettingsUpdates?.cancel()
        reminderSettings?.cancel()
        locationAuthorizationUpdates?.cancel()
        locationAuthorization?.cancel()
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
        openRestorationHomeIfReady()
        deliverReminders(in: scene, includingUntargeted: true)
    }

    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        XRackAppLinks.incomingURLs(from: contexts).forEach(receiveAppLink)
    }

    func windowScene(_ windowScene: UIWindowScene, performActionFor shortcutItem: UIApplicationShortcutItem,
                     completionHandler: @escaping (Bool) -> Void) {
        guard let route = XRackAppShortcuts.route(from: shortcutItem) else {
            completionHandler(false)
            return
        }
        receiveAppLink(route)
        completionHandler(true)
    }

    func scene(_ scene: UIScene, continue activity: NSUserActivity) {
        if let url = XRackAppLinks.incomingURL(from: activity) {
            receiveAppLink(url)
        }
    }

    func sceneWillResignActive(_ scene: UIScene) {
        try? stateWriter?.requestFlush()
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
        defer { openRestorationHomeIfReady() }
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
            if arguments.contains("--field-library") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "Library")
                window.overrideUserInterfaceStyle = .light
                host.view = XRackView(component: component)
                return
            }
            if arguments.contains("--adaptive-reports") {
                let component = try XRackComponent(
                    module: module, interface: interface, exportedName: "FieldReports"
                )
                let surface = XRackView(component: component)
                surface.edgeBackEnabled = true
                host.view = surface
                return
            }
            if arguments.contains("--motion"), let scene = window.windowScene {
                let component = try XRackComponent(module: module, interface: interface,
                                                   exportedName: "MotionConsumer")
                motionFixture = try MotionFixture(component: component, scene: scene)
                window.rootViewController = XRackViewController(component: component)
                return
            }
            if arguments.contains("--state-store") {
                showStateStore(in: window, module: module, interface: interface,
                               reset: arguments.contains("--state-store-reset"), status: status)
                return
            }
            if arguments.contains("--swiftui-scroll") {
                let sizing = try XRackComponent(module: module, interface: interface,
                    exportedName: "EmbeddedSizingConsumer")
                let reading = try XRackComponent(module: module, interface: interface,
                    exportedName: "KeyboardScrollConsumer")
                window.rootViewController = UIHostingController(rootView:
                    XRackScrollContainer {
                        VStack(alignment: .leading, spacing: 8) {
                            XRackContent(sizing, sizeToContent: true)
                            Text("SwiftUI scroll footer")
                            XRackContent(reading).frame(height: 620)
                            ForEach(1...16, id: \.self) { index in
                                Text("SwiftUI list row \(index)").frame(height: 44)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                )
                return
            }
            if arguments.contains("--swiftui-horizontal-scroll") {
                window.rootViewController = UIHostingController(rootView:
                    XRackScrollContainer(.horizontal, showsIndicators: false) {
                        HStack {
                            VStack {
                                Text("SwiftUI left card")
                                SwiftUIScrollLocaleProbe()
                            }
                            .frame(width: 440, height: 100)
                            VStack { Text("SwiftUI right card") }
                                .frame(width: 360, height: 100)
                        }
                    }
                    .frame(height: 100)
                    .environment(\.locale, Locale(identifier: "fr_FR"))
                )
                return
            }
            if arguments.contains("--content-size") || arguments.contains("--uikit-content-size") {
                let component = try XRackComponent(module: module, interface: interface,
                    exportedName: "EmbeddedSizingConsumer")
                if arguments.contains("--uikit-content-size") {
                    content.removeFromSuperview()
                    let view = XRackView(component: component)
                    view.sizeToContent = true
                    view.translatesAutoresizingMaskIntoConstraints = false
                    let footer = UILabel()
                    footer.text = "Native sizing footer"
                    footer.translatesAutoresizingMaskIntoConstraints = false
                    host.view.addSubview(view)
                    host.view.addSubview(footer)
                    let safe = host.view.safeAreaLayoutGuide
                    NSLayoutConstraint.activate([
                        view.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
                        view.trailingAnchor.constraint(lessThanOrEqualTo: safe.trailingAnchor),
                        view.topAnchor.constraint(equalTo: safe.topAnchor),
                        footer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
                        footer.topAnchor.constraint(equalTo: view.bottomAnchor, constant: 8),
                        footer.bottomAnchor.constraint(lessThanOrEqualTo: safe.bottomAnchor),
                    ])
                } else {
                    window.rootViewController = UIHostingController(rootView:
                        VStack(alignment: .leading, spacing: 8) {
                            XRackContent(component, sizeToContent: true)
                                .fixedSize(horizontal: false, vertical: true)
                            Text("Native sizing footer")
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    )
                }
                return
            }
            if arguments.contains("--keyboard-scroll") {
                let component = try XRackComponent(module: module, interface: interface,
                    exportedName: "KeyboardScrollConsumer")
                let momentum = arguments.contains("--parent-scroll-momentum")
                let nested = momentum || arguments.contains("--nested-parent-scroll")
                if nested || arguments.contains("--parent-scroll") {
                    content.removeFromSuperview()
                    showParentScroll(component: component, in: host, nested: nested, momentum: momentum)
                } else {
                    window.rootViewController = XRackViewController(component: component)
                }
                return
            }
            if Bundle.main.object(forInfoDictionaryKey: "XRackRestorationLinksFixture") as? Bool == true {
                try showRestoration(in: content, status: status, module: module, interface: interface,
                                    saved: Self.payload(saved))
                return
            }
            if arguments.contains("--permission-observation"), let scene = window.windowScene {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "PermissionObservationConsumer")
                let xrack = XRackView(component: component)
                xrack.heightAnchor.constraint(equalToConstant: 216).isActive = true
                content.addArrangedSubview(xrack)
                try component.on("open-settings") { _, _ in
                    Task { @MainActor in _ = await XRackAppLinks.openAppSettings() }
                    return nil
                }
                func label(_ value: XRackMediaPermissions.Status) -> String {
                    switch value {
                        case .notDetermined: "Undetermined"
                        case .restricted: "Restricted"
                        case .denied: "Denied"
                        case .granted: "Granted"
                    }
                }
                try component.on("request-microphone") { [weak component] _, _ in
                    Task { @MainActor in
                        if let value = try? await XRackMediaPermissions.request(.microphone) {
                            try? component?.set("microphone-status", to: .string(label(value)))
                        }
                    }
                    return nil
                }
                let observation = try XRackMediaPermissions.observe(.microphone, in: scene)
                mediaPermissionObservation = observation
                mediaPermissionUpdates = Task { @MainActor [weak component] in
                    for await value in observation.updates {
                        guard let component else { break }
                        try? component.set("microphone-status", to: .string(label(value)))
                    }
                }
                return
            }
            if arguments.contains("--screen-privacy") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "ScreenPrivacyConsumer")
                window.rootViewController = ScreenPrivacyFixture(component: component)
                return
            }
            if Bundle.main.object(forInfoDictionaryKey: "XRackDirectoryFixture") as? Bool == true {
                try showDirectory(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--screen-awake") || arguments.contains("--screen-awake-swiftui") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "Consumer")
                if arguments.contains("--screen-awake-swiftui") {
                    window.rootViewController = UIHostingController(rootView: SwiftUIAwakeFixture(component: component))
                } else {
                    let secondary = try XRackComponent(module: module, interface: interface, exportedName: "Consumer")
                    window.rootViewController = ScreenAwakeFixture(primary: component, secondary: secondary)
                }
                return
            }
            if Bundle.main.object(forInfoDictionaryKey: "XRackPhotoLibraryFixture") as? Bool == true {
                try showPhotoLibrary(in: window, module: module, interface: interface)
                return
            }
            if Bundle.main.object(forInfoDictionaryKey: "XRackCameraFixture") as? Bool == true {
                try showCamera(in: window, module: module, interface: interface)
                return
            }
            if Bundle.main.object(forInfoDictionaryKey: "XRackAppLinksFixture") as? Bool == true {
                try showAppLinks(in: window, module: module, interface: interface)
                return
            }
            if Bundle.main.object(forInfoDictionaryKey: "XRackLocationFixture") as? Bool == true {
                try showLocation(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--credentials") {
                try showCredentials(in: window, module: module, interface: interface)
                return
            }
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
            if arguments.contains("--application-lifecycle") {
                try showApplicationLifecycle(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--live-status") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "LiveStatusConsumer")
                window.rootViewController = XRackViewController(component: component)
                return
            }
            if arguments.contains("--composition-host") {
                let first = try XRackComponent(module: module, interface: interface, exportedName: "CompositionHost")
                let second = try XRackComponent(module: module, interface: interface, exportedName: "CompositionHost")
                window.rootViewController = UIHostingController(rootView: SwiftUICompositionFixture(first: first, second: second))
                return
            }
            if arguments.contains("--composition-keyboard") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "CompositionKeyboardForm")
                window.rootViewController = UIHostingController(rootView: SwiftUICompositionKeyboardFixture(component: component))
                return
            }
            if let flag = arguments.firstIndex(of: "--sdk-web-view"), arguments.indices.contains(flag + 1),
               let url = URL(string: arguments[flag + 1]) {
                try showAnchoredWebView(in: window, module: module, interface: interface, url: url)
                return
            }
            if arguments.contains("--voice-capture") {
                try showVoiceCapture(in: window, module: module, interface: interface)
                return
            }
            if arguments.contains("--image-clipboard") {
                try showImageClipboard(in: window, module: module, interface: interface)
                return
            }
            let swiftUIFileDrag = arguments.contains("--swiftui-file-drag")
            if arguments.contains("--file-drag") || swiftUIFileDrag {
                try showAnchoredFileDrag(in: window, module: module, interface: interface, swiftUI: swiftUIFileDrag)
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
                if arguments.contains("--audio-interruption") || arguments.contains("--audio-route") {
                    window.rootViewController = audioLifecycleFixture(component: component,
                        routeChanges: arguments.contains("--audio-route"))
                } else {
                    window.rootViewController = XRackViewController(component: component)
                }
                return
            }
            if arguments.contains("--frame-pacing") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "FramePacingConsumer")
                let controller = XRackViewController(component: component)
                try component.set("frame-rate-control", to: .bool(true))
                try component.on("update-frame-rate") { [weak controller] _, arguments in
                    if case .int(let value)? = arguments.first, let rate = UInt16(exactly: value) {
                        controller?.xrackView.animationFrameRate = rate
                    }
                    return nil
                }
                try component.set("observe-submissions", to: .bool(true))
                try component.on("read-submissions") { [weak controller] _, _ in
                    .int(controller?.xrackView.submittedFrameCount ?? 0)
                }
                window.rootViewController = controller
                return
            }
            if arguments.contains("--native-dialogs") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "NativeDialogConsumer")
                let source = FileManager.default.temporaryDirectory.appendingPathComponent("xrack-report-source.txt")
                try "XRack export report 巡检".write(to: source, atomically: true, encoding: .utf8)
                try component.set("export-source", to: .string(source.path))
                try component.on("describe-paths") { _, values in
                    guard case .list(_, let items)? = values.first else { return nil }
                    let contents = try items.compactMap { item -> String? in
                        guard case .string(let path) = item else { return nil }
                        let url = URL(fileURLWithPath: path)
                        let directory = try url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true
                        let source = directory ? url.appendingPathComponent("notes/field-note.txt") : url
                        return try String(contentsOf: source, encoding: .utf8)
                    }
                    return .string(contents.joined(separator: " | "))
                }
                window.rootViewController = XRackViewController(component: component)
                return
            }
            if arguments.contains("--render-memory-warning") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "OrientationConsumer")
                try component.on("orientation-policy") { _, _ in
                    // UIKit delivers this notification on the main thread, between draws.
                    DispatchQueue.main.async {
                        NotificationCenter.default.post(name: UIApplication.didReceiveMemoryWarningNotification,
                                                        object: UIApplication.shared)
                    }
                    return nil
                }
                window.rootViewController = XRackViewController(component: component)
                return
            }
            if arguments.contains("--screen-orientation") {
                let component = try XRackComponent(module: module, interface: interface, exportedName: "OrientationConsumer")
                let controller = XRackViewController(component: component)
                try component.on("orientation-policy") { [weak controller] _, arguments in
                    guard case .int(let policy) = arguments.first else { return nil }
                    let orientation: XRackScreenOrientation
                    switch policy {
                    case 0: orientation = .system
                    case 1: orientation = .portrait
                    case 2: orientation = .landscape
                    default: return nil
                    }
                    controller?.setScreenOrientation(orientation) { error in
                        NSLog("XRack orientation request rejected: %@", error.localizedDescription)
                    }
                    return nil
                }
                window.rootViewController = controller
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
            if arguments.contains("--back") || arguments.contains("--edge-back") {
                try showNavigation(in: window, module: module, interface: interface,
                                   edgeBack: arguments.contains("--edge-back"))
                return
            }
            let appearance = arguments.contains("--appearance")
            let haptics = arguments.contains("--haptics")
            let keyboard = arguments.contains("--keyboard")
            let keyboardActions = arguments.contains("--keyboard-actions")
            let keyboardForm = arguments.contains("--keyboard-form") || keyboardActions
            let contactAutofill = arguments.contains("--contact-autofill")
            let autofillForm = arguments.contains("--autofill-form") || contactAutofill
            let gestures = arguments.contains("--gestures")
            let geometry = arguments.contains("--geometry")
            let padded = arguments.contains("--geometry-safe-host")
            let textMenuOnly = arguments.contains("--edit-menu")
            let savedState = Self.payload(saved)
            let hasRequestedDemo = haptics || appearance || keyboard || keyboardForm || autofillForm || geometry || gestures || textMenuOnly || arguments.contains("--consumer")
            if arguments.contains("--restore-state") || (savedState != nil && !hasRequestedDemo) {
                try showRestoration(in: content, status: status, module: module, interface: interface, saved: savedState)
                return
            }
            let exportedName = switch (haptics, appearance, keyboard, geometry, gestures, textMenuOnly, keyboardForm, autofillForm) {
                case (true, _, _, _, _, _, _, _): "HapticConsumer"
                case (_, true, _, _, _, _, _, _): "AppearanceConsumer"
                case (_, _, true, _, _, _, _, _): "HardwareKeyboardConsumer"
                case (_, _, _, true, _, _, _, _): "GeometryConsumer"
                case (_, _, _, _, true, _, _, _): "GestureConsumer"
                case (_, _, _, _, _, true, _, _): "TextMenuConsumer"
                case (_, _, _, _, _, _, true, _): keyboardActions ? "KeyboardActionsConsumer" : "KeyboardFormConsumer"
                case (_, _, _, _, _, _, _, true): contactAutofill ? "ContactAutofillConsumer" : "AutofillConsumer"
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
                let bottom = arguments.contains("--geometry-keyboard-host")
                    ? host.view.keyboardLayoutGuide.topAnchor
                    : (padded ? safe.bottomAnchor : host.view.bottomAnchor)
                let bottomConstraint = view.bottomAnchor.constraint(equalTo: bottom)
                NSLayoutConstraint.activate([
                    view.leadingAnchor.constraint(equalTo: padded ? safe.leadingAnchor : host.view.leadingAnchor),
                    view.trailingAnchor.constraint(equalTo: padded ? safe.trailingAnchor : host.view.trailingAnchor),
                    view.topAnchor.constraint(equalTo: padded ? safe.topAnchor : host.view.topAnchor),
                    bottomConstraint,
                ])
                addGeometryTestViews(to: host.view)
                if arguments.contains("--geometry-test-occlusion") {
                    addKeyboardOcclusionProbe(to: host.view, view: view, bottom: bottomConstraint,
                        hostOwnsInsets: arguments.contains("--geometry-keyboard-host"))
                }
                return
            }
            let packagedSDK = Bundle.main.object(forInfoDictionaryKey: "XRackPackagedSDKFixture") as? Bool == true
            let formHeight: CGFloat = keyboardForm && !keyboardActions ? 244 : 300
            let height = view.heightAnchor.constraint(equalToConstant: packagedSDK ? 200 : (contactAutofill ? 400 : formHeight))
            height.isActive = true
            view.onFirstFrame = {
                status.text = "XRack rendered in UIKit"
                NSLog("XRACK_IOS_CONSUMER_RENDERED")
            }
            view.onRenderError = { error in status.text = error.localizedDescription }
            content.addArrangedSubview(view)
            if packagedSDK || appearance || keyboardForm {
                status.heightAnchor.constraint(equalToConstant: status.intrinsicContentSize.height).isActive = true
            }
            if keyboardActions { return }
            if appearance {
                let change = UIButton(type: .system)
                change.setTitle("Change host traits", for: .normal)
                change.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
                change.addAction(UIAction { [weak view] _ in
                    guard let view else { return }
                    let alternate = view.semanticContentAttribute != .forceRightToLeft
                    view.overrideUserInterfaceStyle = alternate ? .dark : .light
                    view.traitOverrides.preferredContentSizeCategory = alternate ? .accessibilityLarge : .large
                    view.semanticContentAttribute = alternate ? .forceRightToLeft : .forceLeftToRight
                }, for: .touchUpInside)
                content.insertArrangedSubview(change, at: 1)
                return
            }
            if keyboardForm {
                let fill = UIButton(type: .system)
                fill.setTitle("Enter valid contact", for: .normal)
                fill.addAction(UIAction { [weak view] _ in
                    view?.subviews.compactMap { $0 as? UITextView }
                        .first(where: \.isFirstResponder)?.insertText("Mei")
                }, for: .touchUpInside)
                content.addArrangedSubview(fill)
                let controls = UIStackView()
                controls.distribution = .fillEqually
                func addProbe(_ title: String, run: @escaping @MainActor (UITextView) -> Void) {
                    let button = UIButton(type: .system)
                    button.setTitle(title, for: .normal)
                    button.addAction(UIAction { [weak view] _ in
                        if let editor = view?.subviews.compactMap({ $0 as? UITextView }).first(where: \.isFirstResponder) {
                            run(editor)
                        }
                    }, for: .touchUpInside)
                    controls.addArrangedSubview(button)
                }
                addProbe("Begin preedit") { [weak view] editor in
                    editor.setMarkedText("Mei", selectedRange: NSRange(location: 3, length: 0))
                    do {
                        try component.set("identifier-mode", to: .bool(true))
                        view?.requestFrame()
                    } catch { status.text = error.localizedDescription }
                }
                addProbe("Read keyboard") { editor in
                    switch (editor.autocapitalizationType, editor.autocorrectionType, editor.spellCheckingType) {
                        case (.words, .yes, .yes):
                            status.text = editor.markedTextRange == nil ? "Prose keyboard" : "Prose keyboard composing"
                        case (.allCharacters, .no, .no):
                            status.text = editor.markedTextRange == nil ? "Identifier keyboard" : "Identifier keyboard composing"
                        default: status.text = "Unexpected keyboard traits"
                    }
                }
                addProbe("Commit preedit") { $0.unmarkText() }
                content.addArrangedSubview(controls)
                return
            }
            if autofillForm {
                let probe = UIButton(type: .system)
                probe.setTitle("Read input purpose", for: .normal)
                probe.addAction(UIAction { [weak view] _ in
                    let editor = view?.subviews.compactMap { $0 as? UITextView }.first(where: \.isFirstResponder)
                    if contactAutofill {
                        status.text = "UIKit purpose: \(editor?.textContentType?.rawValue ?? "unavailable")"
                        return
                    }
                    status.text = switch editor?.textContentType {
                        case .username: "UIKit purpose: username"
                        case .password where editor?.isSecureTextEntry == true: "UIKit purpose: secure password"
                        case .newPassword where editor?.isSecureTextEntry == true: "UIKit purpose: new secure password"
                        case .oneTimeCode where editor?.autocorrectionType == .no: "UIKit purpose: one-time code"
                        default: "UIKit purpose: unavailable"
                    }
                }, for: .touchUpInside)
                if contactAutofill {
                    content.insertArrangedSubview(probe, at: 0)
                    return
                }
                content.addArrangedSubview(probe)
                let createPassword = UIButton(type: .system)
                createPassword.setTitle("Use new password purpose", for: .normal)
                createPassword.addAction(UIAction { [weak view] _ in
                    do {
                        try component.set("new-password", to: .bool(true))
                        view?.requestFrame()
                    } catch { status.text = error.localizedDescription }
                }, for: .touchUpInside)
                content.addArrangedSubview(createPassword)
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
            if packagedSDK {
                let check = voiceOutputButton(status: status)
                for button in [read, set, check] {
                    button.heightAnchor.constraint(equalToConstant: 44).isActive = true
                    content.addArrangedSubview(button)
                }
                return
            }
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
                        if ProcessInfo.processInfo.arguments.contains("--ime-prediction") {
                            guard try await verifyPredictionAnchor(input) else {
                                status.text = "XRack prediction did not follow the marked caret"
                                return
                            }
                        }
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
                        if ProcessInfo.processInfo.arguments.contains("--ime-accessibility-submit") {
                            try component.set("requests-enabled", to: .bool(true))
                            try component.on("resolve") { owner, _ in
                                guard try owner.int("text-edits") == before + 1 else {
                                    return .string("XRack accessibility submit expected one edited callback")
                                }
                                return try owner.value("draft")
                            }
                            guard let view, let submit = self.element(named: "Increment", in: view.subviews) else {
                                status.text = "Missing XRack accessibility action"
                                return
                            }
                            submit.accessibilityElementDidBecomeFocused()
                            status.text = submit.accessibilityActivate()
                                ? "XRack composition activation requested" : "XRack accessibility action rejected"
                            return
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

    private func voiceOutputButton(status: UILabel) -> UIButton {
        let check = UIButton(type: .system)
        check.setTitle("Check voice output", for: .normal)
        check.addAction(UIAction { [weak check] _ in
            guard let check, let scene = check.window?.windowScene else { return }
            check.isEnabled = false
            Task { @MainActor in
                defer { check.isEnabled = true }
                do {
                    let output = try XRackVoicePlayback.start(in: scene)
                    defer { output.stop() }
                    let silence = [Float](repeating: 0, count: XRackVoiceCapture.samplesPerFrame)
                    let deadline = ContinuousClock.now + .seconds(5)
                    var sequence: UInt64 = 0
                    while try output.playedSamples() == 0 {
                        let frame = XRackVoiceFrame(sequence: sequence, samples: silence)
                        if try output.enqueue(frame) == .stopped {
                            status.text = "Voice output stopped"
                            return
                        }
                        if ContinuousClock.now >= deadline {
                            status.text = "No voice samples played"
                            return
                        }
                        sequence += 1
                        try await Task.sleep(for: .milliseconds(10))
                    }
                    status.text = "Voice samples played"
                } catch {
                    status.text = error.localizedDescription
                }
            }
        }, for: .touchUpInside)
        return check
    }

    private func addKeyboardOcclusionProbe(
        to host: UIView, view: XRackView, bottom: NSLayoutConstraint, hostOwnsInsets: Bool
    ) {
        let panel = UIView()
        panel.translatesAutoresizingMaskIntoConstraints = false
        panel.isUserInteractionEnabled = false
        panel.backgroundColor = .secondarySystemBackground
        panel.isHidden = true
        host.addSubview(panel)
        NSLayoutConstraint.activate([
            panel.leadingAnchor.constraint(equalTo: host.leadingAnchor),
            panel.trailingAnchor.constraint(equalTo: host.trailingAnchor),
            panel.bottomAnchor.constraint(equalTo: host.bottomAnchor),
            panel.heightAnchor.constraint(equalToConstant: 280),
        ])
        let activate = UIButton(type: .system)
        activate.translatesAutoresizingMaskIntoConstraints = false
        activate.setTitle("Apply keyboard occlusion", for: .normal)
        activate.addAction(UIAction { [weak host, weak panel, weak view] _ in
            guard let host, let panel, let view, let window = host.window,
                  let screen = window.windowScene?.screen else { return }
            panel.isHidden = false
            if hostOwnsInsets {
                bottom.isActive = false
                view.bottomAnchor.constraint(equalTo: panel.topAnchor).isActive = true
            }
            host.layoutIfNeeded()
            // The test supplies a deterministic screen-space keyboard frame without relying on simulator keyboard settings.
            let frame = host.convert(panel.frame, to: screen.coordinateSpace)
            NotificationCenter.default.post(name: UIResponder.keyboardDidChangeFrameNotification,
                object: screen, userInfo: [UIResponder.keyboardFrameEndUserInfoKey: NSValue(cgRect: frame)])
        }, for: .touchUpInside)
        host.addSubview(activate)
        NSLayoutConstraint.activate([
            activate.leadingAnchor.constraint(equalTo: host.safeAreaLayoutGuide.leadingAnchor, constant: 8),
            activate.topAnchor.constraint(equalTo: host.safeAreaLayoutGuide.topAnchor, constant: 32),
        ])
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

    private func showDirectory(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "DirectoryConsumer")
        let controller = XRackViewController(component: component)
        let key = "xrack-fixture-folder-bookmark"
        try component.set("remembered", to: .bool(UserDefaults.standard.data(forKey: key) != nil))
        let writableKey = "xrack-fixture-folder-writable"
        for (callback, writable) in [("choose-folder", false), ("choose-writable-folder", true)] {
            try component.on(callback) { [weak self, weak controller] owner, _ in
                try self?.runMediaOperation(on: owner, status: "status") { [weak self, weak controller, weak owner] in
                    guard let controller else { return "No folder presenter" }
                    guard let directory = try await XRackDocumentPicker.pickDirectory(from: controller, writable: writable) else {
                        return "Folder selection canceled"
                    }
                    let bookmark = try await directory.bookmarkData()
                    UserDefaults.standard.set(bookmark, forKey: key)
                    UserDefaults.standard.set(directory.isWritable, forKey: writableKey)
                    self?.selectedDirectory = directory
                    try owner?.set("remembered", to: .bool(true))
                    try owner?.set("opened", to: .bool(true))
                    return "Folder remembered"
                }
                return nil
            }
        }
        try component.on("restore-folder") { [weak self] owner, _ in
            try self?.runMediaOperation(on: owner, status: "status") { [weak self, weak owner] in
                guard let bookmark = UserDefaults.standard.data(forKey: key) else { return "No folder remembered" }
                let writable = UserDefaults.standard.bool(forKey: writableKey)
                self?.selectedDirectory = try await XRackDocumentDirectory.restore(bookmark, writable: writable)
                try owner?.set("opened", to: .bool(true))
                return "Folder restored"
            }
            return nil
        }
        let reads = [("read-note", 4096), ("read-limited", 1)]
        for (callback, limit) in reads {
            try component.on(callback) { [weak self] owner, _ in
                try self?.runMediaOperation(on: owner, status: "status") { [weak self] in
                    guard let directory = self?.selectedDirectory,
                          let notes = try await directory.entries().first(where: { $0.isDirectory && $0.name == "notes" }),
                          let note = try await notes.entries().first(where: { !$0.isDirectory && $0.name == "field-note.txt" })
                    else { return "The nested test note is missing" }
                    let bytes = try await note.read(maxBytes: limit)
                    return String(decoding: bytes, as: UTF8.self)
                }
                return nil
            }
        }
        try component.on("save-report") { [weak self] owner, _ in
            try self?.runMediaOperation(on: owner, status: "status") { [weak self] in
                guard let destination = self?.selectedDirectory else { return "No folder opened" }
                let exports: XRackDocumentDirectory.Entry
                if let existing = try await destination.entries().first(where: { $0.name == "exports" }) {
                    exports = existing
                } else {
                    exports = try await destination.createDirectory(named: "exports")
                }
                let data = Data("Saved report in authorized directory".utf8)
                _ = try await exports.createFile(named: "report.txt", contents: data)
                return "Report saved"
            }
            return nil
        }
        try component.on("read-report") { [weak self] owner, _ in
            try self?.runMediaOperation(on: owner, status: "status") { [weak self] in
                guard let directory = self?.selectedDirectory,
                      let exports = try await directory.entries().first(where: { $0.name == "exports" }),
                      let report = try await exports.entries().first(where: { $0.name == "report.txt" })
                else { return "The saved report is missing" }
                let bytes = try await report.read(maxBytes: 4096)
                return String(decoding: bytes, as: UTF8.self)
            }
            return nil
        }
        try component.on("forget-folder") { [weak self] owner, _ in
            UserDefaults.standard.removeObject(forKey: key)
            UserDefaults.standard.removeObject(forKey: writableKey)
            self?.selectedDirectory = nil
            try owner.set("remembered", to: .bool(false))
            try owner.set("opened", to: .bool(false))
            try owner.set("status", to: .string("Folder forgotten"))
            return nil
        }
        window.rootViewController = controller
    }

    private func showPhotoLibrary(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "PhotoLibraryConsumer")
        let controller = XRackViewController(component: component)
        try component.on("save-image") { [weak self] owner, _ in
            try self?.runMediaOperation(on: owner, status: "status") { [weak owner] in
                let format = UIGraphicsImageRendererFormat()
                format.scale = 1
                let size = CGSize(width: 37, height: 23)
                let png = UIGraphicsImageRenderer(size: size, format: format).pngData { context in
                    UIColor.systemTeal.setFill()
                    context.fill(CGRect(origin: .zero, size: size))
                }
                let source = FileManager.default.temporaryDirectory.appendingPathComponent("xrack-export-\(UUID()).png")
                try png.write(to: source, options: .atomic)
                defer { try? FileManager.default.removeItem(at: source) }
                _ = try await XRackPhotoLibrary.saveImage(source)
                try owner?.set("saved", to: .bool(true))
                return "Image saved to Photos"
            }
            return nil
        }
        try component.on("check-image") { [weak self, weak controller] owner, _ in
            try self?.runMediaOperation(on: owner, status: "status") { [weak controller] in
                guard let controller else { return "Gallery check unavailable" }
                guard let photos = try await XRackPhotoPicker.pickImages(from: controller),
                      let file = photos.files.first else { return "Gallery check canceled" }
                guard let image = UIImage(contentsOfFile: file.path)?.cgImage,
                      image.width == 37, image.height == 23 else {
                    return "The selected image differs from the exported image"
                }
                return "Gallery copy verified"
            }
            return nil
        }
        window.rootViewController = controller
    }

    private func showCamera(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "CameraConsumer")
        let controller = XRackViewController(component: component)
        let captures: [(String, UInt64)] = [("capture", 64 * 1024 * 1024), ("capture-with-limit", 1)]
        for (callback, limit) in captures {
            try component.on(callback) { [weak self, weak controller] owner, _ in
                try self?.runMediaOperation(on: owner, status: "status") { [weak self, weak controller, weak owner] in
                    guard let controller else { throw XRackCamera.Error.inactivePresenter }
                    guard let photo = try await XRackCamera.capturePhoto(from: controller, maxBytes: limit) else {
                        return "Capture canceled"
                    }
                    self?.cameraPhoto = photo
                    try owner?.set("has-photo", to: .bool(true))
                    return "Photo captured"
                }
                return nil
            }
        }
        try component.on("release") { [weak self] owner, _ in
            let file = self?.cameraPhoto?.file
            self?.cameraPhoto = nil
            try owner.set("has-photo", to: .bool(false))
            let gone = file.map { !FileManager.default.fileExists(atPath: $0.path) } ?? false
            try owner.set("status", to: .string(gone ? "Photo released" : "Photo cleanup failed"))
            return nil
        }
        try component.on("request-microphone") { [weak self] owner, _ in
            try self?.runMediaOperation(on: owner, status: "microphone-status") {
                let granted = try await XRackMediaPermissions.request(.microphone) == .granted
                return granted ? "Microphone access granted" : "Microphone access denied"
            }
            return nil
        }
        window.rootViewController = controller
    }

    private func runMediaOperation(
        on component: XRackComponent, status: String, _ operation: @escaping @MainActor () async throws -> String
    ) throws {
        guard mediaTask == nil else { return }
        try component.set("busy", to: .bool(true))
        mediaTask = Task { [weak self, weak component] in
            defer {
                self?.mediaTask = nil
                try? component?.set("busy", to: .bool(false))
            }
            do {
                let result = try await operation()
                guard !Task.isCancelled else { return }
                try component?.set(status, to: .string(result))
            } catch {
                guard !Task.isCancelled else { return }
                try? component?.set(status, to: .string(error.localizedDescription))
            }
        }
    }

    private func showAppLinks(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "AppLinksConsumer")
        let targets: [(String, () async throws -> Bool)] = [
            ("open-browser", { try await XRackAppLinks.openExternalURL("http://127.0.0.1:9/") }),
            ("open-settings", { await XRackAppLinks.openAppSettings() }),
            ("open-unhandled", { try await XRackAppLinks.openExternalURL("xrack-unhandled-link://test") }),
            ("open-blocked", { try await XRackAppLinks.openExternalURL("file:///xrack-test") }),
        ]
        for (callback, launch) in targets {
            try component.on(callback) { owner, _ in
                try owner.set("busy", to: .bool(true))
                Task { [weak owner] in
                    let status: String
                    do {
                        status = try await launch() ? "System accepted the request" : "No app could open the link"
                    } catch {
                        status = "Link was rejected"
                    }
                    try? owner?.set("status", to: .string(status))
                    try? owner?.set("busy", to: .bool(false))
                }
                return nil
            }
        }
        if Bundle.main.object(forInfoDictionaryKey: "XRackAppShortcutsFixture") as? Bool == true {
            try component.set("show-shortcuts", to: .bool(true))
            try component.set("show-link-actions", to: .bool(false))
            try component.on("install-shortcuts") { owner, _ in
                try XRackAppShortcuts.replace([
                    XRackAppShortcut(id: "order-42", title: "Review order 42", route: "xrack-sdk-links://orders/42?note=quick%20review"),
                    XRackAppShortcut(id: "order-43", title: "Review order 43", route: "xrack-sdk-links://orders/43?note=next%20order"),
                ])
                try owner.set("status", to: .string("Quick actions installed"))
                return nil
            }
            try component.on("clear-shortcuts") { owner, _ in
                try XRackAppShortcuts.replace([])
                try owner.set("status", to: .string("Quick actions cleared"))
                return nil
            }
        }
        appLinksComponent = component
        window.rootViewController = XRackViewController(component: component)
    }

    private func receiveAppLink(_ url: URL) {
        if url.absoluteString == Self.restorationHomeLink, restorationView != nil, workspace == nil {
            pendingRestorationHomeLink = true
            openRestorationHomeIfReady()
            return
        }
        guard let component = appLinksComponent,
              url.scheme == "xrack-sdk-links", url.host() == "orders",
              url.pathComponents.count == 2, let order = Int(url.lastPathComponent)
        else { return }
        let note = URLComponents(url: url, resolvingAgainstBaseURL: false)?
            .queryItems?.first(where: { $0.name == "note" })?.value ?? ""
        do {
            let count = try component.int("deliveries")
            try component.set("route", to: .string("Order \(order): \(note)"))
            try component.setInt("deliveries", to: count + 1)
        } catch {
            NSLog("Could not apply demo route: %@", error.localizedDescription)
        }
    }

    private func openRestorationHomeIfReady() {
        guard !awaitingRestoration, pendingRestorationHomeLink, let component = restorationView?.component else {
            return
        }
        pendingRestorationHomeLink = false
        do {
            _ = try component.invoke("open-home-from-link")
        } catch {
            NSLog("Could not open the restored page: %@", error.localizedDescription)
        }
    }

    private func showLocation(in window: UIWindow, module: URL, interface: URL) throws {
        guard let scene = window.windowScene else { throw XRackLocationClient.Error.inactiveScene }
        let component = try XRackComponent(module: module, interface: interface, exportedName: "LocationDemo")
        let client = XRackLocationClient(scene: scene)
        let observation = client.observeAuthorization()
        locationAuthorization = observation
        locationAuthorizationUpdates = Task { @MainActor [weak component] in
            for await authorization in observation.updates {
                guard let component else { break }
                let detail = switch authorization {
                    case .precise: "Location accuracy: Precise"
                    case .approximate: "Location accuracy: Approximate"
                    default: "Location accuracy: Unavailable"
                }
                try? component.set("permission-detail", to: .string(detail))
                try? component.set("allowed", to: .bool(authorization == .precise || authorization == .approximate))
            }
        }
        try component.on("open-location-settings") { _, _ in
            Task { @MainActor in _ = await XRackAppLinks.openAppSettings() }
            return nil
        }
        try component.on("check-access") { [weak self] owner, _ in
            try self?.runLocation(on: owner, tracking: false) { [weak owner] in
                let authorization = try await client.requestAuthorization()
                let allowed = authorization == .approximate || authorization == .precise
                try owner?.set("allowed", to: .bool(allowed))
                return allowed ? "Location access granted" : "Location access is unavailable"
            }
            return nil
        }
        try component.on("get-location") { [weak self] owner, _ in
            try self?.runLocation(on: owner, tracking: false) { [weak owner] in
                let fix = try await client.current()
                try Self.showFix(fix, on: owner)
                return "Location received"
            }
            return nil
        }
        try component.on("toggle-tracking") { [weak self] owner, _ in
            guard let self else { return nil }
            if let task = self.locationTask {
                task.cancel()
                try owner.set("status", to: .string("Location tracking stopped"))
            } else {
                try owner.set("status", to: .string("Tracking location"))
                try self.runLocation(on: owner, tracking: true) { [weak owner] in
                    for try await fix in try client.updates() {
                        try Task.checkCancellation()
                        try Self.showFix(fix, on: owner)
                    }
                    return "Location tracking stopped"
                }
            }
            return nil
        }
        window.rootViewController = XRackViewController(component: component)
    }

    private static func showFix(_ fix: XRackLocationClient.Fix, on component: XRackComponent?) throws {
        let coordinates = String(format: "%.6f, %.6f", fix.latitude, fix.longitude)
        let accuracy = String(format: "Horizontal accuracy %.1f m", fix.horizontalAccuracyMeters)
        try component?.set("coordinates", to: .string(coordinates))
        try component?.set("accuracy", to: .string(accuracy))
    }

    private func runLocation(
        on component: XRackComponent, tracking: Bool, _ operation: @escaping @MainActor () async throws -> String
    ) throws {
        guard locationTask == nil else { return }
        let flag = tracking ? "tracking" : "busy"
        try component.set(flag, to: .bool(true))
        locationTask = Task { [weak self, weak component] in
            defer {
                self?.locationTask = nil
                try? component?.set(flag, to: .bool(false))
            }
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

    private func showCredentials(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "CredentialsDemo")
        let store = XRackCredentialStore()
        let name = "sample-session"
        let sample = Data()
        let replacement = Data([0x79, 0, 0xfe])
        let actions: [(String, () async throws -> String)] = [
            ("save-sample", {
                try await store.write(name, value: sample)
                return "Sample saved"
            }),
            ("replace-sample", {
                try await store.write(name, value: replacement)
                return "Replacement saved"
            }),
            ("read-credential", {
                switch try await store.read(name) {
                case nil: return "No credential saved"
                case sample: return "Sample credential found"
                case replacement: return "Replacement credential found"
                default: return "Stored credential differs from the sample"
                }
            }),
            ("remove-credential", {
                try await store.remove(name)
                return "Credential removed"
            }),
        ]
        for (callback, operation) in actions {
            try component.on(callback) { [weak self] owner, _ in
                guard let self, self.credentialTask == nil else { return nil }
                try owner.set("busy", to: .bool(true))
                self.credentialTask = Task { [weak self, weak owner] in
                    defer {
                        self?.credentialTask = nil
                        try? owner?.set("busy", to: .bool(false))
                    }
                    do {
                        let status = try await operation()
                        guard !Task.isCancelled else { return }
                        try owner?.set("status", to: .string(status))
                    } catch {
                        guard !Task.isCancelled else { return }
                        try? owner?.set("status", to: .string(error.localizedDescription))
                    }
                }
                return nil
            }
        }
        window.rootViewController = XRackViewController(component: component)
    }

    private func showLocalNotifications(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(
            module: module, interface: interface, exportedName: "LocalNotificationsConsumer"
        )
        reminderComponent = component
        reminderDeliveryCount = 0
        let sceneID = window.windowScene?.session.persistentIdentifier
        let controller = XRackViewController(component: component)
        window.rootViewController = controller
        if let scene = window.windowScene {
            if UIApplication.shared.supportsMultipleScenes, let sceneID {
                scene.activationConditions.prefersToActivateForTargetContentIdentifierPredicate =
                    NSPredicate(format: "SELF == %@", sceneID)
                controller.navigationItem.title = "Reminders"
                let open = UIAction(title: "Open another reminder window") { [weak scene] _ in
                    let options = UIWindowScene.ActivationRequestOptions()
                    options.requestingScene = scene
                    UIApplication.shared.requestSceneSessionActivation(nil, userActivity: nil, options: options)
                }
                controller.navigationItem.rightBarButtonItem = UIBarButtonItem(primaryAction: open)
                let navigation = UINavigationController(rootViewController: controller)
                navigation.navigationBar.accessibilityIdentifier = "xrack-reminder-window-\(sceneID)"
                window.rootViewController = navigation
            }
            let observation = XRackLocalNotifications.observeSettings(in: scene)
            reminderSettings = observation
            reminderSettingsUpdates = Task { @MainActor [weak component] in
                for await settings in observation.updates {
                    guard let component else { break }
                    try? component.set("authorized", to: .bool(settings.remindersEnabled))
                    try? component.set("settings-detail", to: .string(
                        settings.sounds == .enabled ? "Notification sounds on" : "Notification sounds off"
                    ))
                }
            }
        }
        try component.on("open-notification-settings") { _, _ in
            Task { @MainActor in _ = await XRackLocalNotifications.openSettings() }
            return nil
        }

        try component.on("authorize") { [weak self] owner, _ in
            self?.submitReminderOperation(on: owner) { [weak owner] in
                _ = try await XRackLocalNotifications.requestAuthorization()
                return try await Self.updateReminderAuthorization(on: owner)
            }
            return nil
        }
        try component.on("schedule-reminder") { [weak self] owner, _ in
            self?.submitReminderOperation(on: owner) {
                let center = UNUserNotificationCenter.current()
                let hostCategory = UNNotificationCategory(
                    identifier: "consumer-host-owned", actions: [], intentIdentifiers: []
                )
                let existing = await center.notificationCategories()
                center.setNotificationCategories(existing.union([hostCategory]))
                try await XRackLocalNotifications.schedule(.init(
                    id: "field-trip", title: "XRack field trip", body: "Review the itinerary",
                    route: "itinerary/42", delay: 4, targetContentIdentifier: sceneID
                ), actions: [
                    .init(title: "Review details", route: "itinerary/42/details"),
                    .init(title: "Open map", route: "itinerary/42/map"),
                ])
                let registered = await center.notificationCategories()
                return registered.contains { $0.identifier == hostCategory.identifier }
                    ? "Reminder scheduled" : "Unrelated category lost"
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

    fileprivate func deliverReminders(in scene: UIScene, includingUntargeted: Bool = false) {
        guard let component = reminderComponent, let app = UIApplication.shared.delegate as? ConsumerApp else {
            return
        }
        let activations = app.reminderActivations.take(
            forScene: scene.session.persistentIdentifier, includingUntargeted: includingUntargeted
        )
        for activation in activations {
            reminderDeliveryCount += 1
            let opened = "Opened \(activation.id): \(activation.route)"
            let label = reminderDeliveryCount == 1 ? opened : "\(opened) (\(reminderDeliveryCount))"
            do {
                try component.set("activation", to: .string(label))
            } catch {
                NSLog("Could not open the reminder: %@", error.localizedDescription)
            }
        }
    }

    private static func updateReminderAuthorization(on component: XRackComponent?) async throws -> String {
        let settings = await XRackLocalNotifications.settings()
        let enabled = settings.remindersEnabled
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

    private func showApplicationLifecycle(in window: UIWindow, module: URL, interface: URL) throws {
        guard let scene = window.windowScene else {
            throw NSError(
                domain: "XRackConsumer", code: 1, userInfo: [NSLocalizedDescriptionKey: "Expected a window scene."]
            )
        }
        let component = try XRackComponent(
            module: module, interface: interface, exportedName: "ApplicationLifecycleConsumer"
        )
        window.rootViewController = XRackViewController(component: component)
        let observer = XRackApplicationLifecycle(scene: scene)
        applicationLifecycle = observer
        var starts: Int64 = 0
        var stops: Int64 = 0
        let watch = observer.repeatWhileActive { [weak component] in
            let monitor = XRackPowerMonitor()
            starts += 1
            try? component?.set("watch-starts", to: .int(starts))
            defer {
                monitor.cancel()
                stops += 1
                try? component?.set("watch-stops", to: .int(stops))
            }
            for await policy in monitor.updates {
                guard let component, !Task.isCancelled else { return }
                try? component.set("power-status", to: .string(policy.lowPowerMode ? "Saving" : "Normal"))
            }
        }
        try component.on("stop-watching") { _, _ in
            watch.cancel()
            return nil
        }
        try component.on("check-initial-state") { [weak scene] owner, _ in
            guard let scene else { return nil }
            let lateObserver = XRackApplicationLifecycle(scene: scene)
            defer { lateObserver.cancel() }
            try owner.set("initial-observation", to: .string("Initial state: \(lateObserver.state.rawValue.capitalized)"))
            return nil
        }
        applicationLifecycleUpdates = Task { [weak component] in
            var activations: Int64 = 0
            for await state in observer.updates {
                guard let component else { return }
                try? component.set("native-state", to: .string(state.rawValue.capitalized))
                switch state {
                case .active:
                    activations += 1
                    try? component.set("activations", to: .int(activations))
                case .inactive:
                    if activations > 0 { try? component.set("observed-inactive", to: .bool(true)) }
                case .background:
                    if activations > 0 { try? component.set("observed-background", to: .bool(true)) }
                }
            }
        }
    }

    private func showAnchoredWebView(in window: UIWindow, module: URL, interface: URL, url: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "AnchoredWebConsumer")
        let controller = XRackViewController(component: component)
        window.rootViewController = controller
        let web = try controller.xrackView.attachWebView(anchor: "portal", url: url, enableMessages: true)
        webOverlay = web
        try component.on("send-to-web") { [weak web] _, _ in
            try web?.postMessage("你好 🌐")
            return nil
        }
        try component.on("close-web") { [weak self] owner, _ in
            self?.webUpdates?.cancel()
            self?.webOverlay?.close()
            self?.webOverlay = nil
            try owner.set("portal-visible", to: .bool(false))
            try owner.set("web-status", to: .string("Webpage closed"))
            return nil
        }
        webUpdates = Task { [weak web, weak component] in
            var visible = false
            while !Task.isCancelled {
                guard let web, let component else { return }
                if web.isVisible != visible {
                    visible = web.isVisible
                    try? component.set("portal-visible", to: .bool(visible))
                }
                if let message = try? web.takeMessage() {
                    try? component.set("web-status", to: .string(message))
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
    }

    private func showVoiceCapture(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "VoiceDemo")
        let arguments = ProcessInfo.processInfo.arguments
        let controller: UIViewController
        if arguments.contains("--audio-interruption") || arguments.contains("--audio-route") {
            controller = audioLifecycleFixture(component: component, routeChanges: arguments.contains("--audio-route"))
        } else {
            controller = XRackViewController(component: component)
        }
        window.rootViewController = controller
        try attachVoiceNotes(component, window: window, controller: controller)
        try component.on("start-input") { [weak self, weak window] owner, _ in
            guard let self, let scene = window?.windowScene, self.voiceTask == nil else { return nil }
            self.voiceTask = Task { [weak self, weak owner] in
                defer {
                    self?.voicePlayback?.stop()
                    self?.voicePlayback = nil
                    self?.voiceCapture?.stop()
                    self?.voiceCapture = nil
                    self?.voiceTask = nil
                    try? owner?.set("active", to: .bool(false))
                    try? owner?.set("loopback", to: .bool(false))
                    try? owner?.set("playback-status", to: .string("Playback stopped"))
                }
                do {
                    let before = try XRackMediaPermissions.status(.microphone)
                    if before != .granted {
                        let granted = try await XRackMediaPermissions.request(.microphone) == .granted
                        try owner?.set("status", to: .string(granted ? "Tap Start microphone" : "Microphone access is unavailable"))
                        return
                    }
                    let capture = try XRackVoiceCapture.start(in: scene)
                    self?.voiceCapture = capture
                    try owner?.set("active", to: .bool(true))
                    try owner?.set("status", to: .string("Opening microphone"))
                    try owner?.set("packet-count", to: .int(0))
                    try owner?.set("playback-status", to: .string("Playback idle"))
                    var count: Int64 = 0
                    while let frame = try await capture.nextFrame() {
                        guard let owner else { return }
                        count += 1
                        if let playback = self?.voicePlayback {
                            do {
                                if try playback.enqueue(frame) == .stopped {
                                    playback.stop()
                                    self?.voicePlayback = nil
                                    try owner.set("loopback", to: .bool(false))
                                    try owner.set("playback-status", to: .string("Playback interrupted"))
                                } else if self?.reportedPlayback == false, try playback.playedSamples() > 0 {
                                    self?.reportedPlayback = true
                                    try owner.set("playback-status", to: .string("Playing PCM"))
                                }
                            } catch {
                                playback.stop()
                                self?.voicePlayback = nil
                                try owner.set("loopback", to: .bool(false))
                                try owner.set("playback-status", to: .string(error.localizedDescription))
                            }
                        }
                        if count == 1 || count.isMultiple(of: 10) {
                            let peak = frame.samples.reduce(Float.zero) { max($0, abs($1)) }
                            try owner.set("status", to: .string("Receiving PCM"))
                            try owner.set("packet-count", to: .int(count))
                            try owner.set("input-level", to: .int(Int64((min(peak, 1) * 100).rounded())))
                        }
                    }
                    try owner?.set("status", to: .string("Stopped"))
                } catch is CancellationError {
                    return
                } catch {
                    try? owner?.set("status", to: .string(error.localizedDescription))
                }
            }
            return nil
        }
        try component.on("start-loopback") { [weak self, weak window] owner, _ in
            guard let self, let scene = window?.windowScene, self.voiceCapture != nil, self.voicePlayback == nil else {
                return nil
            }
            do {
                self.voicePlayback = try XRackVoicePlayback.start(in: scene)
                self.reportedPlayback = false
                try owner.set("loopback", to: .bool(true))
                try owner.set("playback-status", to: .string("Opening playback"))
            } catch {
                try owner.set("playback-status", to: .string(error.localizedDescription))
            }
            return nil
        }
        try component.on("stop-loopback") { [weak self] owner, _ in
            self?.voicePlayback?.stop()
            self?.voicePlayback = nil
            try owner.set("loopback", to: .bool(false))
            try owner.set("playback-status", to: .string("Playback stopped"))
            return nil
        }
        try component.on("stop-input") { [weak self] _, _ in
            self?.voicePlayback?.stop()
            self?.voiceCapture?.stop()
            return nil
        }
    }

    private func attachVoiceNotes(
        _ component: XRackComponent, window: UIWindow, controller: UIViewController
    ) throws {
        try component.on("start-note") { [weak self, weak window] owner, _ in
            guard let self, let scene = window?.windowScene, voiceNoteTask == nil, voiceCapture == nil
            else { return nil }
            try owner.set("note-active", to: .bool(true))
            try owner.set("note-status", to: .string("Opening recorder"))
            voiceNoteTask = Task { [weak self, weak owner] in
                defer {
                    self?.voiceRecorder = nil
                    self?.voiceNoteTask = nil
                    try? owner?.set("note-active", to: .bool(false))
                }
                do {
                    guard try await XRackMediaPermissions.request(.microphone) == .granted else {
                        try owner?.set("note-status", to: .string("Microphone access is unavailable"))
                        return
                    }
                    let file = FileManager.default.temporaryDirectory.appendingPathComponent(
                        "voice-note-\(UUID().uuidString).wav"
                    )
                    let recorder = try XRackVoiceRecorder.start(in: scene, to: file)
                    self?.voiceRecorder = recorder
                    try owner?.set("note-status", to: .string("Recording voice note"))
                    let recording = try await recorder.awaitRecording()
                    guard let self, let owner else { return }
                    try owner.set("note-source", to: .string(recording.path))
                    if let voiceNote { try? FileManager.default.removeItem(at: voiceNote) }
                    voiceNote = recording
                    let milliseconds = try recorder.status().samples * 1000 / UInt64(XRackVoiceCapture.sampleRate)
                    try owner.set("note-duration", to: .int(Int64(milliseconds)))
                    try owner.set("note-status", to: .string("Recording ready"))
                } catch is CancellationError {
                    return
                } catch {
                    try? owner?.set("note-status", to: .string(error.localizedDescription))
                }
            }
            return nil
        }
        try component.on("stop-note") { [weak self] owner, _ in
            self?.voiceRecorder?.stop()
            try owner.set("note-status", to: .string("Finishing recording"))
            return nil
        }
        try component.on("export-note") { [weak self, weak controller] owner, _ in
            guard let self, let file = voiceNote, let controller, voiceNoteExport == nil else { return nil }
            try owner.set("note-exporting", to: .bool(true))
            voiceNoteExport = Task { [weak self, weak owner] in
                defer {
                    self?.voiceNoteExport = nil
                    try? owner?.set("note-exporting", to: .bool(false))
                }
                do {
                    let exported = try await XRackDocumentPicker.exportFile(file, from: controller)
                    try owner?.set("note-status", to: .string(exported ? "Recording exported" : "Export canceled"))
                } catch is CancellationError {
                    return
                } catch {
                    try? owner?.set("note-status", to: .string(error.localizedDescription))
                }
            }
            return nil
        }
    }

    private func showImageClipboard(in window: UIWindow, module: URL, interface: URL) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "ImageClipboardConsumer")
        let controller = UIViewController()
        let paste = ImagePasteView()
        let surface = XRackView(component: component)
        let stack = UIStackView(arrangedSubviews: [paste, surface])
        stack.axis = .vertical
        stack.translatesAutoresizingMaskIntoConstraints = false
        controller.view.backgroundColor = .systemBackground
        controller.view.addSubview(stack)
        let safe = controller.view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
            stack.topAnchor.constraint(equalTo: safe.topAnchor),
            stack.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
        ])
        try component.on("copy-image") { [weak self] owner, _ in
            try self?.runMediaOperation(on: owner, status: "clipboard-status") {
                let format = UIGraphicsImageRendererFormat()
                format.scale = 1
                let size = CGSize(width: 37, height: 23)
                let bytes = UIGraphicsImageRenderer(size: size, format: format).pngData { context in
                    UIColor.systemGreen.setFill()
                    context.fill(CGRect(origin: .zero, size: size))
                }
                let file = FileManager.default.temporaryDirectory.appendingPathComponent("clipboard-\(UUID().uuidString).png")
                defer { try? FileManager.default.removeItem(at: file) }
                try bytes.write(to: file)
                try await XRackImageClipboard.copy(file)
                return "Image copied"
            }
            return nil
        }
        paste.receive = { [weak self, weak component] providers in
            guard let self, let component else { return }
            try? self.runMediaOperation(on: component, status: "clipboard-status") { [weak self, weak component] in
                guard let batch = try await XRackImageClipboard.paste(from: providers), let image = batch.files.first else {
                    return "Clipboard has no image"
                }
                self?.pastedClipboardImage = batch
                try component?.set("image-path", to: .string(image.path))
                _ = try component?.invoke("load-preview")
                return "Image pasted"
            }
        }
        window.rootViewController = controller
    }

    private static func verifyWriteQueue(_ store: XRackStateStore) async throws {
        let key = "verification/write-order"
        let writer = try store.writer(key, intervalMillis: 60_000)
        defer { writer.close() }
        let first = try writer.stage(nil)
        var bytes = Data([3, 5])
        let latest = try writer.stage(bytes)
        bytes[0] = 0
        try writer.requestFlush()
        guard try await first.value == .superseded, try await latest.value == .applied,
              try await store.load(key) == Data([3, 5]) else {
            throw CocoaError(.fileWriteUnknown)
        }
        let empty = try writer.stage(Data())
        try writer.requestFlush()
        guard try await empty.value == .applied, try await store.load(key) == Data() else {
            throw CocoaError(.fileWriteUnknown)
        }
        let removal = try writer.stage(nil)
        writer.close()
        guard try await removal.value == .applied, try await store.load(key) == nil else {
            throw CocoaError(.fileWriteUnknown)
        }
        do {
            try writer.stage(nil)
            throw CocoaError(.fileWriteUnknown)
        } catch is XRackError { }
        let other = XRackStateStore()
        let changed = Data([0, 42, 255])
        guard try await store.compareExchange(key, expected: nil, replacement: Data()),
              try await !other.compareExchange(key, expected: nil, replacement: changed),
              try await other.compareExchange(key, expected: Data(), replacement: changed),
              try await !store.compareExchange(key, expected: Data(), replacement: nil),
              try await store.load(key) == changed,
              try await store.compareExchange(key, expected: changed, replacement: nil),
              try await other.load(key) == nil else {
            throw CocoaError(.fileWriteUnknown)
        }
        do {
            _ = try await store.compareExchange("", expected: nil, replacement: changed)
            throw CocoaError(.fileWriteUnknown)
        } catch is XRackError { }
        var base = Data([7])
        try await store.save(base, for: key)
        let guarded = try store.guardedWriter(key, expected: base, intervalMillis: 60_000)
        defer { guarded.close() }
        base[0] = 0
        let obsolete = try guarded.stage(nil)
        let replacement = try guarded.stage(Data())
        try guarded.requestFlush()
        guard try await obsolete.value == .superseded, try await replacement.value == .applied else {
            throw CocoaError(.fileWriteUnknown)
        }
        let next = try guarded.stage(changed)
        try guarded.requestFlush()
        guard try await next.value == .applied, try await other.remove(key) else {
            throw CocoaError(.fileWriteUnknown)
        }
        let stale = try guarded.stage(Data([9]))
        try guarded.requestFlush()
        do {
            _ = try await stale.value
            throw CocoaError(.fileWriteUnknown)
        } catch is XRackStateWriteConflict { }
        try await other.save(changed, for: key)
        do {
            _ = try await guarded.stage(nil).value
            throw CocoaError(.fileWriteUnknown)
        } catch is XRackStateWriteConflict { }
        guard try await other.load(key) == changed, try await store.remove(key) else {
            throw CocoaError(.fileWriteUnknown)
        }
    }

    private func queuePreferences(_ snapshot: Data?, for component: XRackComponent,
                                  store: XRackStateStore, key: String, module: URL, interface: URL) throws {
        guard let stateWriter else { return }
        stateUpdate?.cancel()
        let receipt = try stateWriter.stage(snapshot)
        let message = snapshot == nil ? "Preferences cleared" : "Preferences saved"
        try component.set("writing", to: .bool(true))
        try component.set("storage-status", to: .string("Updating preferences"))
        stateUpdate = Task { [weak self, weak component] in
            do {
                do {
                    guard try await receipt.value == .applied, !Task.isCancelled else { return }
                    try component?.set("conflict", to: .bool(false))
                    try component?.set("storage-status", to: .string(message))
                } catch is XRackStateWriteConflict {
                    let latest = try await store.load(key)
                    guard let self, let component, !Task.isCancelled else { return }
                    let peer = try XRackComponent(module: module, interface: interface,
                        exportedName: "StoredSettingsConsumer", restoring: latest)
                    try component.set("saved-count", to: peer.value("item-count"))
                    try component.set("saved-theme", to: peer.value("theme-choice"))
                    let writer = try store.guardedWriter(key, expected: latest)
                    self.stateWriter?.close()
                    self.stateWriter = writer
                    try component.set("saved-exists", to: .bool(latest != nil))
                    try component.set("storage-status", to: .string("Preferences changed elsewhere"))
                    try component.set("conflict", to: .bool(true))
                }
            } catch {
                guard !Task.isCancelled else { return }
                try? component?.set("storage-status", to: .string("Update failed: \(error)"))
            }
            try? component?.set("writing", to: .bool(false))
        }
    }

    private func showStateStore(in window: UIWindow, module: URL, interface: URL, reset: Bool, status: UILabel) {
        let store = XRackStateStore()
        let key = "verification/preferences"
        status.text = "Loading preferences"
        stateUpdate = Task { [weak self, weak window, weak status] in
            do {
                if reset {
                    try await Self.verifyWriteQueue(store)
                    _ = try await store.remove(key)
                }
                let saved = try await store.load(key)
                guard let self, let window, !Task.isCancelled else { return }
                // Keep the edit pending well past the lifecycle test's timeout.
                if ProcessInfo.processInfo.arguments.contains("--state-store-hold") {
                    self.stateWriter = try store.guardedWriter(key, expected: saved, intervalMillis: 60_000)
                } else {
                    self.stateWriter = try store.guardedWriter(key, expected: saved)
                }
                let component = try XRackComponent(module: module, interface: interface,
                    exportedName: "StoredSettingsConsumer", restoring: saved)
                if saved != nil { try component.set("storage-status", to: .string("Preferences restored")) }
                if ProcessInfo.processInfo.arguments.contains("--state-store-peer") {
                    let peer = try XRackComponent(module: module, interface: interface,
                        exportedName: "StoredSettingsConsumer", restoring: saved)
                    try peer.setInt("item-count", to: peer.int("item-count") + 1)
                    try peer.set("theme-choice", to: .string("light"))
                    let competing = try peer.saveState(["item-count", "theme-choice"])
                    guard try await XRackStateStore().compareExchange(key, expected: saved, replacement: competing) else {
                        throw CocoaError(.fileWriteUnknown)
                    }
                    guard !Task.isCancelled else { return }
                }
                try component.on("save-preferences") { [weak self] current, _ in
                    let state = try current.saveState(["item-count", "theme-choice"])
                    try self?.queuePreferences(state, for: current, store: store, key: key, module: module, interface: interface)
                    return nil
                }
                try component.on("clear-preferences") { [weak self] current, _ in
                    try self?.queuePreferences(nil, for: current, store: store, key: key, module: module, interface: interface)
                    return nil
                }
                window.rootViewController = XRackViewController(component: component)
            } catch {
                status?.text = "Load failed: \(error)"
            }
        }
    }

    @MainActor private final class MotionFixture {
        private let component: XRackComponent
        private weak var scene: UIWindowScene?
        private var observations: [XRackMotionObservation] = []
        private var tasks: [Task<Void, Never>] = []

        init(component: XRackComponent, scene: UIWindowScene) throws {
            self.component = component
            self.scene = scene
            try component.on("start-motion") { [weak self] _, _ in
                self?.start()
                return nil
            }
            try component.on("stop-motion") { [weak self] _, _ in
                self?.stop()
                return nil
            }
        }

        private func start() {
            guard observations.isEmpty, let scene else { return }
            for sensor in [XRackMotionSensor.accelerometer, .gyroscope] {
                let field = sensor == .accelerometer ? "acceleration" : "rotation"
                do {
                    let observation = try XRackMotionSensors.shared.observe(sensor, in: scene)
                    observations.append(observation)
                    tasks.append(Task { [weak self] in
                        do {
                            for try await sample in observation.updates { self?.show(sample, field: field) }
                        } catch {
                            try? self?.component.set(field, to: .string(error.localizedDescription))
                        }
                    })
                } catch {
                    try? component.set(field, to: .string(error.localizedDescription))
                }
            }
            try? component.set("motion-status", to: .string(observations.isEmpty ? "Motion unavailable" : "Motion sampling"))
        }

        private func stop() {
            observations.forEach { $0.cancel() }
            observations.removeAll()
            tasks.forEach { $0.cancel() }
            tasks.removeAll()
            try? component.set("motion-status", to: .string("Motion stopped"))
        }

        private func show(_ sample: XRackMotionSample, field: String) {
            let title = sample.sensor == .accelerometer ? "Acceleration" : "Rotation"
            let label = String(format: "%@: %.1f, %.1f, %.1f", title, sample.x, sample.y, sample.z)
            try? component.set(field, to: .string(label))
        }

        deinit { tasks.forEach { $0.cancel() } }
    }

    @MainActor private final class ScrollMomentumProbe: NSObject, UIScrollViewDelegate {
        let label: UILabel
        private var releaseOffset: CGFloat?

        init(_ label: UILabel) {
            self.label = label
            super.init()
            label.text = "Parent momentum ready"
        }

        func scrollViewWillBeginDecelerating(_ scrollView: UIScrollView) {
            releaseOffset = scrollView.contentOffset.y
            label.text = "Parent momentum began"
        }

        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            if let releaseOffset, label.text == "Parent momentum began", scrollView.isDecelerating,
               scrollView.contentOffset.y > releaseOffset + 16 {
                label.text = "Parent momentum advanced"
            }
        }

        func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
            releaseOffset = nil
            label.text = "Parent momentum stopped"
        }
    }

    private func showParentScroll(component: XRackComponent, in host: UIViewController, nested: Bool,
                                  momentum: Bool) {
        let scroll: UIScrollView = nested ? XRackScrollView() : UIScrollView()
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.delaysContentTouches = false
        scroll.accessibilityIdentifier = "Native parent scroll"
        let reset = UIButton(type: .system, primaryAction: UIAction(title: "Reset parent scroll") { [weak scroll] _ in
            scroll?.setContentOffset(.zero, animated: false)
        })
        reset.translatesAutoresizingMaskIntoConstraints = false
        host.view.addSubview(reset)
        var scrollTop = reset.bottomAnchor
        if momentum {
            let probe = ScrollMomentumProbe(UILabel())
            scrollMomentumProbe = probe
            scroll.delegate = probe
            probe.label.translatesAutoresizingMaskIntoConstraints = false
            host.view.addSubview(probe.label)
            NSLayoutConstraint.activate([
                probe.label.topAnchor.constraint(equalTo: reset.bottomAnchor),
                probe.label.centerXAnchor.constraint(equalTo: host.view.centerXAnchor),
                probe.label.heightAnchor.constraint(equalToConstant: 24),
            ])
            scrollTop = probe.label.bottomAnchor
        }
        host.view.addSubview(scroll)

        let xrack = XRackView(component: component)
        xrack.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(xrack)
        let safe = host.view.safeAreaLayoutGuide
        let content = scroll.contentLayoutGuide
        NSLayoutConstraint.activate([
            reset.topAnchor.constraint(equalTo: safe.topAnchor),
            reset.centerXAnchor.constraint(equalTo: safe.centerXAnchor),
            reset.heightAnchor.constraint(equalToConstant: 44),
            scroll.topAnchor.constraint(equalTo: scrollTop),
            scroll.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
            xrack.topAnchor.constraint(equalTo: content.topAnchor),
            xrack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            xrack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            xrack.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: momentum ? -9000 : -540),
            xrack.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor),
            xrack.heightAnchor.constraint(equalToConstant: 620),
        ])
    }

    @MainActor private final class ImagePasteView: UIView {
        var receive: (([NSItemProvider]) -> Void)?

        init() {
            super.init(frame: .zero)
            pasteConfiguration = UIPasteConfiguration(acceptableTypeIdentifiers: [UTType.image.identifier])
            let control = UIPasteControl(configuration: UIPasteControl.Configuration())
            control.target = self
            control.accessibilityIdentifier = "Paste clipboard image"
            control.translatesAutoresizingMaskIntoConstraints = false
            addSubview(control)
            NSLayoutConstraint.activate([
                heightAnchor.constraint(equalToConstant: 52),
                control.centerXAnchor.constraint(equalTo: centerXAnchor),
                control.centerYAnchor.constraint(equalTo: centerYAnchor),
            ])
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        override func paste(itemProviders: [NSItemProvider]) { receive?(itemProviders) }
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

    private func showAnchoredFileDrag(in window: UIWindow, module: URL, interface: URL, swiftUI: Bool) throws {
        let component = try XRackComponent(module: module, interface: interface, exportedName: "FileDropConsumer")
        try component.set("show-drag-source", to: .bool(true))
        try component.on("imported") { owner, values in
            guard case .list(_, let items)? = values.first else { return nil }
            let summary = try items.compactMap { item -> String? in
                guard case .string(let path) = item else { return nil }
                let url = URL(fileURLWithPath: path)
                return "\(url.lastPathComponent): \(try String(contentsOf: url, encoding: .utf8))"
            }.joined(separator: " | ")
            try owner.set("contents", to: .string(summary))
            return nil
        }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let documents = try [("巡检.TXT", "first"), ("next.md", "second")].map { name, text in
            let url = directory.appendingPathComponent(name)
            try text.write(to: url, atomically: true, encoding: .utf8)
            return url
        }
        if swiftUI {
            fileDropFixtureDirectory = directory
            window.rootViewController = UIHostingController(rootView: SwiftUIFileDragFixture(component: component, files: documents))
            return
        }
        let controller = XRackViewController(component: component)
        window.rootViewController = controller
        Task { @MainActor [weak controller] in
            defer { try? FileManager.default.removeItem(at: directory) }
            guard let controller else { return }
            do {
                _ = try await controller.xrackView.attachFileDrag(anchor: "file-drag-handle", files: documents)
                try component.set("drag-ready", to: .bool(true))
            } catch {
                try? component.set("contents", to: .string(error.localizedDescription))
            }
        }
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

    private func showNavigation(in window: UIWindow, module: URL, interface: URL, edgeBack: Bool) throws {
        let home = UIViewController()
        home.title = "Native navigation home"
        home.view.backgroundColor = .systemBackground

        let component = try XRackComponent(module: module, interface: interface, exportedName: "BackConsumer")
        try component.set("page-transition", to: .int(240))
        let surface = XRackView(component: component)
        surface.edgeBackEnabled = edgeBack
        let screen = UIViewController()
        screen.title = "XRack navigation"
        screen.view = surface
        if !edgeBack {
            screen.navigationItem.hidesBackButton = true
            screen.navigationItem.leftBarButtonItem = UIBarButtonItem(
                title: "Native Back", primaryAction: UIAction { [weak screen, weak surface] _ in
                    if surface?.handleBack() != true { screen?.navigationController?.popViewController(animated: true) }
                })
        }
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
