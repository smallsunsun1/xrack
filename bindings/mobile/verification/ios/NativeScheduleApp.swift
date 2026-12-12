import ConsumerUI
import UIKit
import XRackMobile

@main
final class NativeScheduleApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var selection: Task<Void, Never>?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "NativeSchedule")
            let controller = XRackViewController(component: component)
            try component.on("choose-date") { [weak self, weak controller] owner, _ in
                if let controller { self?.pick(from: controller, component: owner, date: true) }
                return nil
            }
            try component.on("choose-time") { [weak self, weak controller] owner, _ in
                if let controller { self?.pick(from: controller, component: owner, date: false) }
                return nil
            }
            window.rootViewController = controller
        } catch {
            let label = UILabel()
            label.numberOfLines = 0
            label.textAlignment = .center
            label.text = error.localizedDescription
            let controller = UIViewController()
            controller.view = label
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        selection?.cancel()
    }

    private func pick(from controller: UIViewController, component: XRackComponent, date: Bool) {
        guard selection == nil else { return }
        try? component.set("busy", to: .bool(true))
        selection = Task { [weak self, weak component] in
            defer {
                self?.selection = nil
                try? component?.set("busy", to: .bool(false))
            }
            guard let component else { return }
            do {
                let accepted: Bool
                if date {
                    guard case .date(let initial) = try component.value("selected-date") else {
                        throw CocoaError(.formatting)
                    }
                    let value = try await XRackDateTimePicker.pickDate(
                        from: controller, initial: initial,
                        minimum: DateComponents(year: 2028, month: 2, day: 27),
                        maximum: DateComponents(year: 2028, month: 3, day: 2)
                    )
                    if let value { try component.set("selected-date", to: .date(value)) }
                    accepted = value != nil
                } else {
                    guard case .time(let initial) = try component.value("selected-time") else {
                        throw CocoaError(.formatting)
                    }
                    let value = try await XRackDateTimePicker.pickTime(
                        from: controller, initial: initial,
                        minimum: DateComponents(hour: 14, minute: 0, second: 45),
                        maximum: DateComponents(hour: 15, minute: 0, second: 10)
                    )
                    if let value { try component.set("selected-time", to: .time(value)) }
                    accepted = value != nil
                }
                try component.set("status", to: .string(accepted ? (date ? "Date selected" : "Time selected") : "Selection canceled"))
            } catch is CancellationError {
                return
            } catch {
                try? component.set("status", to: .string(error.localizedDescription))
            }
        }
    }
}
