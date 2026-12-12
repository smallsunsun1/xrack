import ConsumerUI
import UIKit
import XRackMobile

@main
final class BarcodeReaderApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var scanTask: Task<Void, Never>?

    private enum Source {
        case live, camera, gallery, sample, blank, save
    }

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface,
                  let sample = UIResources.barcodeFixture("codes"),
                  let blank = UIResources.barcodeFixture("blank") else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let component = try XRackComponent(module: module, interface: interface, exportedName: "BarcodeReaderDemo")
            let controller = XRackViewController(component: component)
            let callbacks: [(String, Source)] = [
                ("scan-live", .live), ("take-photo", .camera), ("choose-photo", .gallery),
                ("scan-sample", .sample), ("scan-blank", .blank), ("save-sample", .save),
            ]
            for (name, source) in callbacks {
                try component.on(name) { [weak self, weak controller] owner, _ in
                    if let controller {
                        self?.scan(source, into: owner, from: controller, sample: sample, blank: blank)
                    }
                    return nil
                }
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
        scanTask?.cancel()
    }

    private func scan(
        _ source: Source, into component: XRackComponent, from controller: UIViewController,
        sample: URL, blank: URL
    ) {
        guard scanTask == nil else { return }
        try? component.set("busy", to: .bool(true))
        scanTask = Task { @MainActor [weak self, weak component] in
            defer {
                self?.scanTask = nil
                try? component?.set("busy", to: .bool(false))
            }
            do {
                let codes: [XRackDecodedBarcode]?
                switch source {
                case .live:
                    codes = try await XRackBarcodeReader.scan(from: controller).map { [$0] }
                case .camera:
                    if let photo = try await XRackCamera.capturePhoto(from: controller) {
                        codes = try await XRackBarcodeReader.decodeImage(from: photo.file)
                        withExtendedLifetime(photo) {}
                    } else {
                        codes = nil
                    }
                case .gallery:
                    if let photos = try await XRackPhotoPicker.pickImages(from: controller),
                       let first = photos.files.first {
                        codes = try await XRackBarcodeReader.decodeImage(from: first)
                        withExtendedLifetime(photos) {}
                    } else {
                        codes = nil
                    }
                case .sample:
                    codes = try await XRackBarcodeReader.decodeImage(from: sample)
                case .blank:
                    codes = try await XRackBarcodeReader.decodeImage(from: blank)
                case .save:
                    _ = try await XRackPhotoLibrary.saveImage(sample)
                    try component?.set("status", to: .string("Sample saved"))
                    return
                }
                if let codes {
                    let status = codes.isEmpty ? "No barcodes found" : "Barcodes decoded"
                    let contents = codes.map { "\($0.format.rawValue): \($0.text)" }.joined(separator: " | ")
                    try component?.set("status", to: .string(status))
                    try component?.set("contents", to: .string(contents))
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
