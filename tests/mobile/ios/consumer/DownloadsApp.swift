import ConsumerUI
import UIKit
import XRackMobile

@main
final class DownloadsApp: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, handleEventsForBackgroundURLSession identifier: String,
                     completionHandler: @escaping () -> Void) {
        if !XRackDownloads.shared.handleBackgroundEvents(for: identifier, completionHandler: completionHandler) {
            completionHandler()
        }
    }
}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var component: XRackComponent?
    private var poll: Task<Void, Never>?
    private var command: Task<Void, Never>?
    private let downloads = XRackDownloads.shared
    private let key = "download-id"

    private var id: UUID? { UserDefaults.standard.string(forKey: key).flatMap(UUID.init(uuidString:)) }

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "DownloadPage")
            self.component = component
            try component.on("start") { [weak self] _, _ in self?.submit { try self?.start() }; return nil }
            try component.on("remove") { [weak self] _, _ in self?.submit { try await self?.remove() }; return nil }
            try component.on("preview") { [weak self] _, _ in self?.submit { try await self?.preview() }; return nil }
            window.rootViewController = XRackViewController(component: component)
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

    func sceneDidBecomeActive(_ scene: UIScene) { watch() }
    func sceneWillResignActive(_ scene: UIScene) { poll?.cancel() }
    func sceneDidDisconnect(_ scene: UIScene) { poll?.cancel(); command?.cancel() }

    private func start() throws {
        let arguments = ProcessInfo.processInfo.arguments
        let endpoint = arguments.firstIndex(of: "--download-url")
            .flatMap { arguments.dropFirst($0 + 1).first } ?? "http://localhost:8844/file"
        guard let url = URL(string: endpoint) else { throw URLError(.badURL) }
        let id = try downloads.enqueue(url)
        UserDefaults.standard.set(id.uuidString, forKey: key)
        watch()
    }

    private func remove() async throws {
        poll?.cancel()
        if let id { try await downloads.remove(id) }
        UserDefaults.standard.removeObject(forKey: key)
        try report("Download removed")
    }

    private func preview() async throws {
        guard let id, let file = try await downloads.status(id)?.file else { return }
        let input = try FileHandle(forReadingFrom: file)
        defer { try? input.close() }
        let bytes = try input.read(upToCount: 64) ?? Data()
        let header = String(decoding: bytes, as: UTF8.self).split(separator: "\n", maxSplits: 1).first ?? ""
        try component?.set("details", to: .string(String(header)))
    }

    private func watch() {
        poll?.cancel()
        guard let id else { return }
        poll = Task { [weak self, downloads] in
            do {
                while !Task.isCancelled {
                    let status = try await downloads.status(id)
                    try Task.checkCancellation()
                    guard let self, self.id == id else { return }
                    let active = status?.state == .queued || status?.state == .running
                    let title = switch status?.state {
                    case .queued: "Queued"
                    case .running: "Downloading"
                    case .completed: "Downloaded"
                    case .failed: "Download failed (\(status?.errorCode ?? 0))"
                    case nil: "Download unavailable"
                    }
                    try self.report(title, active: active, hasFile: status?.file != nil,
                                    bytes: status?.receivedBytes ?? 0, total: status?.totalBytes ?? 0)
                    if !active { break }
                    try await Task.sleep(for: .milliseconds(250))
                }
            } catch is CancellationError {
                return
            } catch {
                try? self?.report(error.localizedDescription)
            }
        }
    }

    private func report(_ title: String, active: Bool = false, hasFile: Bool = false,
                        bytes: Int64 = 0, total: Int64 = 0) throws {
        try component?.set("status", to: .string(title))
        try component?.set("active", to: .bool(active))
        try component?.set("has-file", to: .bool(hasFile))
        try component?.set("details", to: .string(bytes > 0 ? "\(bytes) bytes received" : ""))
        try component?.set("fraction", to: .float(total > 0 ? Double(bytes) / Double(total) : 0))
    }

    private func submit(_ action: @escaping @MainActor () async throws -> Void) {
        guard command == nil else { return }
        command = Task { [weak self] in
            defer { self?.command = nil }
            do { try await action() }
            catch is CancellationError { return }
            catch { try? self?.report(error.localizedDescription) }
        }
    }
}
