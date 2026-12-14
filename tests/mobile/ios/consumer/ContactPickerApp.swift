import ConsumerUI
import UIKit
import XRackMobile

@main
final class ContactPickerApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var picking: Task<Void, Never>?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "ContactPickerDemo")
            let controller = XRackViewController(component: component)
            let fields: [(String, XRackContactPicker.Field)] = [
                ("pick-phone", .phone), ("pick-email", .email),
            ]
            for (callback, field) in fields {
                try component.on(callback) { [weak self, weak controller] owner, _ in
                    if let controller { self?.pick(field, from: controller, into: owner) }
                    return nil
                }
            }
            window.rootViewController = controller
        } catch {
            let label = UILabel()
            label.numberOfLines = 0
            label.text = error.localizedDescription
            label.textAlignment = .center
            let controller = UIViewController()
            controller.view = label
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        picking?.cancel()
    }

    private func pick(_ field: XRackContactPicker.Field, from presenter: UIViewController, into component: XRackComponent) {
        guard picking == nil else { return }
        try? component.set("busy", to: .bool(true))
        picking = Task { @MainActor [weak self, weak component] in
            defer {
                self?.picking = nil
                try? component?.set("busy", to: .bool(false))
            }
            do {
                if let contact = try await XRackContactPicker.pick(field, from: presenter) {
                    try component?.set("contact-name", to: .string(contact.name))
                    try component?.set(field == .phone ? "phone" : "email-address", to: .string(contact.value))
                    try component?.set("status", to: .string("Contact selected"))
                } else {
                    try component?.set("status", to: .string("Selection canceled"))
                }
            } catch is CancellationError {
                return
            } catch {
                try? component?.set("status", to: .string(error.localizedDescription))
            }
        }
    }
}
