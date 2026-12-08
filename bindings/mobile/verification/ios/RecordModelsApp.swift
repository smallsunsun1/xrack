import ConsumerUI
import UIKit
import XRackMobile

@main
@MainActor
final class ConsumerApp: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication, configurationForConnecting session: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = RecordModelsScene.self
        return configuration
    }
}

@MainActor
final class RecordModelsScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var ui: XRackUI.RecordModelsConsumer?
    private var previousKey: XRackRowKey?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let metadata = UIResources.interface else {
                throw CocoaError(.fileNoSuchFile)
            }
            let ui = try XRackUI.RecordModelsConsumer(module: module, interface: metadata)
            self.ui = ui
            try ui.onApplyEdits { [weak self] in try self?.applyEdits() }
            try ui.onReplaceModel { [weak self] in try self?.replaceModel() }
            window.rootViewController = XRackViewController(component: ui.component)
        } catch {
            let status = UILabel()
            status.numberOfLines = 0
            status.text = error.localizedDescription
            let controller = UIViewController()
            controller.view = status
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    private func applyEdits() throws {
        guard let ui else { return }
        let orders = try ui.modelOrders()
        let mirror = try ui.modelOrderView()
        let first = try orders.key(at: 0)
        let second = try mirror.key(at: 1)
        let initialCount = try mirror.count()
        let initialSecond = try orders.key(at: 1)
        precondition(initialCount == 2 && initialSecond == second)
        try orders.append(XRackUI.Order(title: "Third", accent: XRackColor(rgba: 0x263c83ff)))
        try orders.move(from: 1, to: 0)
        let current = try orders.index(of: second)
        guard current == 0, let row = try orders.row(for: second) else {
            throw CocoaError(.coderInvalidValue)
        }
        let updated = XRackUI.Order(title: "Second updated", accent: row.accent)
        let replaced = try orders.replace(second, with: updated)
        let removed = try orders.remove(first)
        let currentCount = try mirror.count()
        let retained = try mirror.key(at: 0)
        let deleted = try mirror.index(of: first)
        let title = try mirror.row(at: 0).title
        precondition(replaced && removed && currentCount == 2 && retained == second && deleted == nil)
        precondition(title == "Second updated")
        previousKey = second
        try ui.setModelStatus("Typed edits applied")
    }

    private func replaceModel() throws {
        guard let ui, let previousKey else { return }
        let orders = try ui.modelOrders()
        let mirror = try ui.modelOrderView()
        let fresh = XRackUI.Order(title: "Fresh row", accent: XRackColor(rgba: 0x445577ff))
        try ui.setOrders([fresh])
        let absent = try orders.index(of: previousKey)
        let replaced = try orders.replace(previousKey, with: fresh)
        let observed = try mirror.row(at: 0)
        precondition(absent == nil && !replaced && observed == fresh)
        try ui.setModelStatus("Old row key rejected")
    }
}
