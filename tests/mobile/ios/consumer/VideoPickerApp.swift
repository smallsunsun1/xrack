import ConsumerUI
import UIKit
import XRackMobile

@main
final class VideoPickerApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    private enum LocalVideo {
        case selection(XRackMediaSelection)
        case recording(XRackCapturedVideo)

        var file: URL? {
            switch self {
            case .selection(let selection): selection.files.first
            case .recording(let recording): recording.file
            }
        }
    }

    var window: UIWindow?
    private var pickTask: Task<Void, Never>?
    private var saveTask: Task<Void, Never>?
    private var video: LocalVideo?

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
            try component.on("record-video") { [weak self, weak controller] owner, _ in
                if let controller { self?.pick(from: controller, component: owner, recording: true) }
                return nil
            }
            try component.on("save-video") { [weak self] owner, _ in
                self?.save(component: owner)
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
        saveTask?.cancel()
        video = nil
    }

    private func pick(from presenter: UIViewController, component: XRackComponent, recording: Bool = false) {
        guard pickTask == nil, saveTask == nil else { return }
        try? component.set("picking", to: .bool(true))
        pickTask = Task { @MainActor [weak self] in
            defer {
                self?.pickTask = nil
                try? component.set("picking", to: .bool(false))
            }
            do {
                let selection: LocalVideo?
                if recording {
                    try component.set("selection-status", to: .string("Opening the camera"))
                    selection = try await XRackCamera.recordVideo(from: presenter).map(LocalVideo.recording)
                } else if ProcessInfo.processInfo.arguments.contains("--tiny-video-budget") {
                    selection = try await XRackPhotoPicker.pickVideos(from: presenter, maxTotalBytes: 1)
                        .map(LocalVideo.selection)
                } else {
                    selection = try await XRackPhotoPicker.pickVideos(from: presenter).map(LocalVideo.selection)
                }
                guard let selection, let file = selection.file else {
                    try component.set("selection-status", to: .string(recording ? "Recording canceled" : "Selection canceled"))
                    return
                }
                try component.set("video-source", to: .string(file.path))
                self?.video = selection
                try component.set("selection-status", to: .string(recording ? "Video recorded" : "Video selected"))
            } catch is CancellationError {
                return
            } catch {
                try? component.set("selection-status", to: .string(recording ? error.localizedDescription : "Video import failed"))
            }
        }
    }

    private func save(component: XRackComponent) {
        guard pickTask == nil, saveTask == nil, let selection = video,
              let file = selection.file else { return }
        try? component.set("saving", to: .bool(true))
        try? component.set("selection-status", to: .string("Saving a copy"))
        saveTask = Task { @MainActor [weak self] in
            defer {
                self?.saveTask = nil
                try? component.set("saving", to: .bool(false))
                withExtendedLifetime(selection) {}
            }
            do {
                _ = try await XRackPhotoLibrary.saveVideo(file)
                try component.set("selection-status", to: .string("Video saved to Photos"))
            } catch is CancellationError {
                return
            } catch {
                try? component.set("selection-status", to: .string(error.localizedDescription))
            }
        }
    }
}
