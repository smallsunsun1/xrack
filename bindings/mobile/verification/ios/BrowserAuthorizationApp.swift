import ConsumerUI
import UIKit
import XRackMobile

@main
final class BrowserAuthorizationApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var page: XRackComponent?
    private var pending: XRackBrowserAuthorization?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let page = try XRackComponent(module: module, interface: interface, exportedName: "BrowserSignIn")
            self.page = page
            try page.on("begin") { [weak self] _, _ in
                Task { @MainActor [weak self] in await self?.begin() }
                return nil
            }
            try page.on("cancel") { [weak self] _, _ in
                try self?.finish("Sign-in canceled")
                return nil
            }
            window.rootViewController = XRackViewController(component: page)
            XRackAppLinks.incomingURLs(from: options).forEach(receive)
        } catch {
            let controller = UIViewController()
            let label = UILabel()
            label.text = error.localizedDescription
            label.numberOfLines = 0
            controller.view = label
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        XRackAppLinks.incomingURLs(from: contexts).forEach(receive)
    }

    private func begin() async {
        do {
            guard let endpoint = URL(string: "https://localhost:9443/authorize") else { return }
            let authorization = try XRackBrowserAuthorization(
                endpoint: endpoint, clientID: "xrack-demo",
                redirectURI: "dev.xrack.oauth-sdk://return/sign-in", scope: "read"
            )
            pending?.cancel()
            pending = authorization
            try page?.set("waiting", to: .bool(true))
            try page?.set("status", to: .string("Waiting for the browser"))
            let opened = try await XRackAppLinks.openExternalURL(authorization.authorizationURL.absoluteString)
            if !opened, pending === authorization {
                try finish("Could not open the system browser")
            }
        } catch {
            try? finish("Could not start browser authorization")
        }
    }

    private func receive(_ url: URL) {
        do {
            switch try pending?.receive(url) {
            case .code: try finish("Authorization code received")
            case .denied: try finish("Authorization declined")
            case nil: break
            }
        } catch {
            try? finish("Could not read the authorization response")
        }
    }

    private func finish(_ status: String) throws {
        pending?.cancel()
        pending = nil
        try page?.set("waiting", to: .bool(false))
        try page?.set("status", to: .string(status))
    }
}
