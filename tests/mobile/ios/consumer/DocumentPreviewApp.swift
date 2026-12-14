import ConsumerUI
import UIKit
import XRackMobile

@main
final class DocumentPreviewApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface,
                  let pdf = UIResources.previewPdf, let note = UIResources.previewNote else {
                throw CocoaError(.fileReadNoSuchFile)
            }
            let page = try XRackComponent(module: module, interface: interface, exportedName: "DocumentPreviewSample")
            let controller = XRackViewController(component: page)
            try page.on("preview") { [weak controller] page, arguments in
                guard let controller, case let .bool(usePdf)? = arguments.first else { return nil }
                let file = usePdf ? pdf : note
                try page.set("previewing", to: .bool(true))
                Task { @MainActor [weak controller, weak page] in
                    guard let controller, let page else { return }
                    let status: String
                    do {
                        let opened = try await XRackDocumentPreview.preview(file, from: controller)
                        status = opened ? "Preview requested" : "No compatible document viewer"
                    } catch {
                        status = error.localizedDescription
                    }
                    try? page.set("status", to: .string(status))
                    try? page.set("previewing", to: .bool(false))
                }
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
}
