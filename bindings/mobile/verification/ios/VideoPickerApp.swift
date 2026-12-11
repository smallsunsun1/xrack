import ConsumerUI
import UIKit
import XRackMobile

@main
final class VideoPickerApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var pickTask: Task<Void, Never>?
    private var video: XRackMediaSelection?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "LibraryVideo")
            let controller = XRackViewController(component: component)
            try component.on("choose-video") { [weak self, weak controller] owner, _ in
                if let controller { self?.pick(from: controller, component: owner) }
                return nil
            }
            window.rootViewController = controller
        } catch {
            let label = UILabel()
            label.text = error.localizedDescription
            label.numberOfLines = 0
            let controller = UIViewController()
            controller.view = label
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        pickTask?.cancel()
        video = nil
    }

    private func pick(from presenter: UIViewController, component: XRackComponent) {
        guard pickTask == nil else { return }
        try? component.set("picking", to: .bool(true))
        pickTask = Task { @MainActor [weak self] in
            defer {
                self?.pickTask = nil
                try? component.set("picking", to: .bool(false))
            }
            do {
                let budget: UInt64 = ProcessInfo.processInfo.arguments.contains("--tiny-video-budget")
                    ? 1 : 256 * 1024 * 1024
                guard let selection = try await XRackPhotoPicker.pickVideos(from: presenter, maxTotalBytes: budget),
                      let file = selection.files.first else {
                    try component.set("selection-status", to: .string("Selection canceled"))
                    return
                }
                try component.set("video-source", to: .string(file.path))
                self?.video = selection
                try component.set("selection-status", to: .string("Video selected"))
            } catch is CancellationError {
                return
            } catch {
                try? component.set("selection-status", to: .string("Video import failed"))
            }
        }
    }
}
