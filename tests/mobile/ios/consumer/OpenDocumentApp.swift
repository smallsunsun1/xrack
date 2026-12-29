import ConsumerUI
import UIKit
import XRackMobile

@main
final class OpenDocumentApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var document: XRackOpenDocument?
    private var pending: Task<Void, Never>?
    private let bookmarks = XRackStateStore()
    private let bookmarkKey = "open-document"
    private let maxBytes = 1024 * 1024

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "OpenDocumentDemo")
            let controller = XRackViewController(component: component)
            for (callback, writable) in [("open-document", true), ("open-read-only", false)] {
                try component.on(callback) { [weak self, weak controller] owner, _ in
                    guard let self, let controller else { return nil }
                    self.submit(owner) { component in
                        guard let selected = try await XRackDocumentPicker.openDocument(
                            from: controller, contentTypes: [.plainText], writable: writable
                        ) else { return "Selection canceled" }
                        let text = try await self.readText(selected)
                        try await self.remember(selected)
                        try self.bind(selected, text, to: component)
                        return writable ? "Opened original" : "Opened read-only"
                    }
                    return nil
                }
            }
            try component.on("restore-document") { [weak self] owner, _ in
                self?.submit(owner) { component in
                    guard let self, let bookmark = try await self.bookmarks.load(self.bookmarkKey),
                          let mode = bookmark.first else {
                        return "No saved document"
                    }
                    let selected = try await XRackOpenDocument.restore(
                        Data(bookmark.dropFirst()), writable: mode == 1
                    )
                    try self.bind(selected, try await self.readText(selected), to: component)
                    return "Document restored"
                }
                return nil
            }
            try component.on("save-document") { [weak self] owner, _ in
                self?.submit(owner) { component in
                    guard let self, let document = self.document,
                          case .string(let text) = try component.value("draft") else { return "No document open" }
                    let bytes = Data(text.utf8)
                    guard bytes.count <= self.maxBytes else { return "The editor accepts at most 1 MiB." }
                    try await document.replace(with: bytes)
                    do { try await self.remember(document) }
                    catch { return "Document saved. Could not refresh its bookmark. \(error.localizedDescription)" }
                    return "Document saved"
                }
                return nil
            }
            try component.on("forget-document") { [weak self] owner, _ in
                self?.submit(owner) { component in
                    guard let self else { return "" }
                    _ = try await self.bookmarks.remove(self.bookmarkKey)
                    try self.bind(nil, "", to: component)
                    return "Document forgotten"
                }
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

    func sceneDidDisconnect(_ scene: UIScene) { pending?.cancel() }

    private func readText(_ document: XRackOpenDocument) async throws -> String {
        let bytes = try await document.read(maxBytes: maxBytes)
        guard let text = String(data: bytes, encoding: .utf8) else { throw CocoaError(.fileReadInapplicableStringEncoding) }
        return text
    }

    private func remember(_ document: XRackOpenDocument) async throws {
        var bookmark = Data([document.isWritable ? 1 : 0])
        bookmark.append(try await document.bookmarkData())
        try await bookmarks.save(bookmark, for: bookmarkKey)
    }

    private func bind(_ open: XRackOpenDocument?, _ text: String, to component: XRackComponent) throws {
        try component.set("document-name", to: .string(open?.name ?? "No document open"))
        _ = try component.invoke("replace-draft", [.string(text)])
        try component.set("opened", to: .bool(open != nil))
        try component.set("writable", to: .bool(open?.isWritable == true))
        document = open
    }

    private func submit(
        _ component: XRackComponent,
        operation: @escaping @MainActor (XRackComponent) async throws -> String
    ) {
        guard pending == nil else { return }
        try? component.set("busy", to: .bool(true))
        pending = Task { [weak self, weak component] in
            defer {
                self?.pending = nil
                try? component?.set("busy", to: .bool(false))
            }
            guard let component else { return }
            do {
                let status = try await operation(component)
                try component.set("status", to: .string(status))
            } catch is CancellationError {
                return
            } catch {
                try? component.set("status", to: .string(error.localizedDescription))
            }
        }
    }
}
