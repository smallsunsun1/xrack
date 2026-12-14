import ConsumerUI
import UIKit
import XRackMobile
import XRackShareInbox

@main
final class ShareInboxApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var component: XRackComponent?
    private var inbox: XRackShareInbox?
    private var importing: Task<Void, Never>?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let windowScene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: windowScene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface,
                  let group = Bundle.main.object(forInfoDictionaryKey: "XRackShareInboxGroup") as? String else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "DocumentConsumer")
            self.component = component
            inbox = try XRackShareInbox(appGroup: group)
            let document = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("XRack Share Fixture.txt")
            try "A document shared from Files".write(to: document, atomically: true, encoding: .utf8)
            window.rootViewController = XRackViewController(component: component)
        } catch {
            let controller = UIViewController()
            let label = UILabel()
            label.text = error.localizedDescription
            label.numberOfLines = 0
            label.textAlignment = .center
            controller.view = label
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        guard importing == nil, let inbox, let component else { return }
        importing = Task { @MainActor [weak self, weak component] in
            defer { self?.importing = nil }
            guard let component else { return }
            do {
                let deliveries = try await Task.detached { try inbox.pending() }.value
                for delivery in deliveries {
                    let files = try await Task.detached {
                        try delivery.files.map { try String(contentsOf: $0, encoding: .utf8) }
                    }.value
                    let content = ([delivery.text].compactMap { $0 } + files).joined(separator: " | ")
                    try component.set("document-status", to: .string("Share received"))
                    try component.set("contents", to: .string(content))
                    try component.setInt("deliveries", to: component.int("deliveries") + 1)
                    try await Task.detached { try inbox.acknowledge(delivery.id) }.value
                }
            } catch {
                try? component.set("document-status", to: .string(error.localizedDescription))
            }
        }
    }
}
