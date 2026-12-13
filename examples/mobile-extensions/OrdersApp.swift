import UIKit
import UserNotifications
import XRackMobile

@main
@MainActor
final class OrdersApp: UIResponder, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    weak var desk: OrdersScene?
    private lazy var push = XRackRemoteNotifications { result in
        // A production app sends token changes to its authenticated backend.
        if case .failure(let error) = result { print("APNs registration failed: \(error.localizedDescription)") }
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
        push.registered(deviceToken: token)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        push.registrationFailed(error)
    }

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        let identifier = "dev.xrack.extensions.refresh"
        let registered = XRackBackgroundRefresh.register(identifier) {
            try Task.checkCancellation()
            if let event = XRackDelivery(id: "refresh-42", route: "orders/42") {
                try await XRackDeliveryInbox.shared.enqueue(event)
            }
        }
        if registered && ProcessInfo.processInfo.arguments.contains("--schedule-refresh") {
            do { try XRackBackgroundRefresh.schedule(identifier) } catch { print(error) }
        }
        if ProcessInfo.processInfo.arguments.contains("--register-push") {
            Task {
                do { try await push.register(requestAlerts: true) }
                catch { push.registrationFailed(error) }
            }
        }
        return true
    }

    private func accept(_ event: XRackDelivery) async -> UIBackgroundFetchResult {
        do {
            let added = try await XRackDeliveryInbox.shared.enqueue(event)
            desk?.consumePending()
            return added ? .newData : .noData
        } catch { return .failed }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        if let event = XRackDelivery(notification: notification.request.content.userInfo) {
            _ = await accept(event)
        }
        return []
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
              let event = XRackDelivery(notification: response.notification.request.content.userInfo) else { return }
        _ = await accept(event)
    }

    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = OrdersScene.self
        return configuration
    }

    func application(_ application: UIApplication, didReceiveRemoteNotification payload: [AnyHashable: Any],
                     fetchCompletionHandler done: @escaping (UIBackgroundFetchResult) -> Void) {
        guard let event = XRackDelivery(notification: payload) else { done(.noData); return }
        Task { done(await accept(event)) }
    }
}

@MainActor
final class OrdersScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var host: XRackView?
    private var consuming = false
    private var profiling: Task<Void, Never>?
    private var motion: String? {
        ProcessInfo.processInfo.arguments.first { ["MotionList", "MotionCards", "MotionDrag"].contains($0) }
    }
    private var wakePending = false

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene, let resources = Bundle.main.resourceURL else { return }
        do {
            let probe = ProcessInfo.processInfo.arguments.contains("--clip-probe")
            let component = try XRackComponent(
                module: resources.appending(path: "ui.mlir"),
                interface: resources.appending(path: "ui.json"),
                exportedName: motion ?? (probe ? "NativeClipProbe" : "OrderWorkspace"))
            let view = XRackView(component: component)
            let window = UIWindow(windowScene: scene)
            let controller = UIViewController()
            controller.view = view
            window.rootViewController = controller
            self.window = window
            host = view
            (UIApplication.shared.delegate as? OrdersApp)?.desk = self
            view.frameProfiler = XRackFrameProfiler()
            if motion != nil {
                window.makeKeyAndVisible()
                return
            }
            let providers = XRackNativeViews()
            try providers.register("repeat-order") { host in
                let button = UIButton(configuration: .filled())
                button.setTitle("Open same order", for: .normal)
                button.addAction(UIAction { [weak host] _ in
                    guard let host else { return }
                    do {
                        let order = try host.component.value("current-order")
                        _ = try host.component.invoke("open-order", [order])
                        if let stats = host.frameProfiler?.summary() {
                            let summary = String(format: "Host P95 %.1f ms • %d submissions / %d samples",
                                                 stats.p95Ms, stats.submitted, stats.samples)
                            try host.component.set("frame-report", to: .string(summary))
                        }
                    } catch { print(error) }
                }, for: .touchUpInside)
                return XRackNativeContent(button)
            }
            let overlay = try providers.mount(view, anchor: "portal", provider: "repeat-order")
            if probe {
                try component.on("release-view") { [weak overlay] _, _ in overlay?.close(); return nil }
            }
            window.makeKeyAndVisible()
            if connectionOptions.notificationResponse != nil {
                Task {
                    do {
                        _ = try await XRackRemoteNotifications.enqueueLaunch(from: connectionOptions)
                        consumePending()
                    } catch { print(error) }
                }
            }
            if ProcessInfo.processInfo.arguments.contains("--verify") {
                try verifyAudio()
            }
        } catch { print("Order Desk failed: \(error)") }
    }

    private func verifyAudio() throws {
        var buffer = XRackVoiceJitterBuffer(prefill: 3, capacity: 8)
        func offer(_ sequence: UInt64, _ expected: Bool = true) throws {
            let inserted = try buffer.offer(XRackVoiceFrame(sequence: sequence, samples: Array(repeating: 0.125, count: 480)))
            precondition(inserted == expected)
        }
        try offer(12)
        try offer(10)
        precondition(buffer.nextFrame() == nil)
        try offer(11)
        try offer(11, false)
        for id in 10...12 { precondition(buffer.nextFrame()?.sequence == UInt64(id)) }
        try offer(14)
        precondition(buffer.nextFrame()?.samples.allSatisfy { $0 == 0 } == true)
        precondition(buffer.nextFrame()?.sequence == 14)
        try offer(13, false)
        precondition(buffer.concealedFrames == 1 && buffer.droppedFrames == 2)
        try offer(1024)
        precondition(buffer.nextFrame() == nil)
        buffer.reset()
        precondition(buffer.droppedFrames == 0 && buffer.concealedFrames == 0)
        for index in 1...3 { try offer(UInt64(index)) }
        var copy = buffer
        precondition(copy.nextFrame()?.sequence == 1)
        precondition(buffer.nextFrame()?.sequence == 1)
        precondition(XRackDelivery(id: "bad\nkey", route: "orders/1") == nil)
        let profiler = XRackFrameProfiler(capacity: 2)
        precondition(profiler.summary().samples == 0 && profiler.csv().split(separator: "\n").count == 1)
        print("Order Desk voice buffer verified")
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        if ProcessInfo.processInfo.arguments.contains("--clip-probe") { return }
        if let motion {
            guard let host, profiling == nil else { return }
            profiling = Task {
                do { try await Self.profileMotion(host, motion) }
                catch { print("Motion benchmark failed: \(error)") }
            }
        } else if ProcessInfo.processInfo.arguments.contains("--profile-orders") {
            guard let host, profiling == nil else { return }
            profiling = Task {
                do { try await Self.profileVisits(host) }
                catch { print("Order benchmark failed: \(error)") }
            }
        } else {
            consumePending()
        }
    }

    private static func profileMotion(_ host: XRackView, _ name: String) async throws {
        guard let sampler = host.frameProfiler else { return }
        let clock = ContinuousClock()
        let end = clock.now + .seconds(30)
        while host.submittedFrameCount == 0 {
            if clock.now >= end { throw CancellationError() }
            try await Task.sleep(for: .milliseconds(8))
        }
        try await Task.sleep(for: .milliseconds(450))
        let ready = URL.cachesDirectory.appending(path: "motion.ready")
        sampler.reset()
        try name.write(to: ready, atomically: true, encoding: .utf8)
        if name == "MotionCards" { _ = try host.component.invoke("start", []) }
        try await Task.sleep(for: .seconds(5))
        let rows = sampler.csv()
        let count = try host.component.int("changes")
        let report = rows + "done \(count) \(rows.split(separator: "\n").count - 1)\n"
        try report.write(to: URL.cachesDirectory.appending(path: "motion.csv"), atomically: true, encoding: .utf8)
    }

    private static func profileVisits(_ host: XRackView) async throws {
        enum BenchmarkError: Error { case frameTimeout, invalidSubmission }
        guard let sampler = host.frameProfiler else { return }
        let clock = ContinuousClock()
        func waitForFrame(after value: Int64, timeout: Int) async throws {
            let end = clock.now + .seconds(timeout)
            while host.submittedFrameCount == value {
                if clock.now >= end { throw BenchmarkError.frameTimeout }
                try await Task.sleep(for: .milliseconds(4))
            }
        }
        try await waitForFrame(after: 0, timeout: 30)
        try await Task.sleep(for: .milliseconds(600))
        var report = "step,action_ns," + String(sampler.csv().prefix { $0 != "\n" }) + "\n"
        for step in 0..<72 {
            try await Task.sleep(for: .milliseconds(40))
            let before = host.submittedFrameCount
            sampler.reset()
            let start = DispatchTime.now().uptimeNanoseconds
            if step % 2 == 0 { _ = try host.component.invoke("open-order", [.string("57")]) }
            else { _ = try host.component.invoke("pop-visit") }
            let action = DispatchTime.now().uptimeNanoseconds - start
            try await waitForFrame(after: before, timeout: 10)
            guard try host.component.int("depth") == (step % 2 == 0 ? 2 : 1),
                  let row = sampler.csv().split(separator: "\n").first(where: { $0.hasPrefix("1,") })
            else { throw BenchmarkError.invalidSubmission }
            report += "\(step),\(action),\(row)\n"
        }
        try report.write(to: URL.cachesDirectory.appending(path: "orders.csv"), atomically: true, encoding: .utf8)
    }

    func sceneWillResignActive(_ scene: UIScene) {
        if let report = host?.frameProfiler?.summary() { print("Order Desk profile: \(report)") }
    }

    func consumePending() {
        if consuming { wakePending = true; return }
        consuming = true
        Task {
            defer {
                consuming = false
                if wakePending { wakePending = false; consumePending() }
            }
            do {
                while let event = try await XRackDeliveryInbox.shared.peek() {
                    guard let host, host.window?.windowScene?.activationState == .foregroundActive else { break }
                    if event.route.wholeMatch(of: /orders\/[1-9][0-9]{0,17}/) != nil {
                        let number = String(event.route.dropFirst("orders/".count))
                        _ = try host.component.invoke("open-order", [.string(number)])
                    }
                    // Reject unknown routes without preventing delivery of later events.
                    guard try await XRackDeliveryInbox.shared.acknowledge(event.id) else { break }
                }
            } catch { print(error) }
        }
    }
}
