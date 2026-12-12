import ConsumerUI
import UIKit
import XRackMobile

@main
final class PdfPrintingApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface,
                  let pdf = UIResources.printPdf else { throw CocoaError(.fileReadNoSuchFile) }
            let page = try XRackComponent(module: module, interface: interface, exportedName: "PrintSample")
            let controller = XRackViewController(component: page)
            try page.on("print") { [weak controller] page, _ in
                guard let controller else { return nil }
                try page.set("printing", to: .bool(true))
                Task { @MainActor [weak controller, weak page] in
                    guard let controller, let page else { return }
                    let label: String
                    do {
                        let accepted = try await XRackPdfPrinting.print(pdf, named: "XRack Print Sample", from: controller)
                        label = accepted ? "Print accepted" : "Print canceled"
                    } catch {
                        label = error.localizedDescription
                    }
                    try? page.set("status", to: .string(label))
                    try? page.set("printing", to: .bool(false))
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
