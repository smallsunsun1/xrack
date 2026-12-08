import UIKit
import UniformTypeIdentifiers

/// Owns an app-private JPEG. Keep the photo alive while reading or sharing its file.
public final class XRackCapturedPhoto: Sendable {
    public let file: URL
    private let directory: URL

    fileprivate init(directory: URL, file: URL) {
        self.directory = directory
        self.file = file
    }

    deinit { try? FileManager.default.removeItem(at: directory) }
}

@MainActor public enum XRackCamera {
    public enum Error: LocalizedError {
        case unavailable, permissionDenied, inactivePresenter, invalidLimit, missingImage, exceedsLimit

        public var errorDescription: String? {
            switch self {
            case .unavailable: "No camera is available."
            case .permissionDenied: "Camera access is unavailable. Check the application's permissions."
            case .inactivePresenter: "The camera requires a visible, idle view controller."
            case .invalidLimit: "The capture byte limit must be positive."
            case .missingImage: "The camera did not return a valid JPEG."
            case .exceedsLimit: "The captured photo exceeds the requested byte limit."
            }
        }
    }

    public static var isAvailable: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

    /// Returns nil if the user dismisses the system camera.
    public static func capturePhoto(
        from presenter: UIViewController, maxBytes: UInt64 = 64 * 1024 * 1024
    ) async throws -> XRackCapturedPhoto? {
        try Task.checkCancellation()
        guard maxBytes > 0 else { throw Error.invalidLimit }
        guard isAvailable else { throw Error.unavailable }
        try checkPresenter(presenter)
        let permission = try await XRackMediaPermissions.request(.camera)
        guard permission == .granted else { throw Error.permissionDenied }
        try checkPresenter(presenter)
        let request = CameraCaptureRequest()
        guard let image = try await request.capture(from: presenter) else { return nil }
        try Task.checkCancellation()
        let photo = try await Task.detached(priority: .userInitiated) {
            try writePhoto(image, maxBytes: maxBytes)
        }.value
        try Task.checkCancellation()
        return photo
    }

    private static func checkPresenter(_ presenter: UIViewController) throws {
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else { throw Error.inactivePresenter }
    }

    private nonisolated static func writePhoto(_ image: UIImage, maxBytes: UInt64) throws -> XRackCapturedPhoto {
        guard let data = image.jpegData(compressionQuality: 0.9), !data.isEmpty else { throw Error.missingImage }
        guard UInt64(data.count) <= maxBytes else { throw Error.exceedsLimit }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(
            "xrack-camera-\(UUID().uuidString)", isDirectory: true
        )
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        let file = directory.appendingPathComponent("photo.jpg")
        do {
            try data.write(to: file, options: .atomic)
            return XRackCapturedPhoto(directory: directory, file: file)
        } catch {
            try? FileManager.default.removeItem(at: directory)
            throw error
        }
    }
}

@MainActor private final class CameraCaptureRequest: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    private let picker = UIImagePickerController()
    private var reply: CheckedContinuation<UIImage?, any Error>?

    override init() {
        super.init()
        picker.sourceType = .camera
        picker.mediaTypes = [UTType.image.identifier]
        picker.modalPresentationStyle = .fullScreen
        picker.delegate = self
    }

    func capture(from presenter: UIViewController) async throws -> UIImage? {
        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { reply in
                self.reply = reply
                presenter.present(picker, animated: true)
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
    }

    func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { finish(.success(nil)) }

    func imagePickerController(
        _ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
    ) {
        guard let image = info[.originalImage] as? UIImage else {
            finish(.failure(XRackCamera.Error.missingImage))
            return
        }
        finish(.success(image))
    }

    private func finish(_ result: Result<UIImage?, any Error>) {
        guard let reply else { return }
        self.reply = nil
        if picker.presentingViewController != nil {
            picker.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
