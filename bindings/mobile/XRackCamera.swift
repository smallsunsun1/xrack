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

/// Owns an app-private movie. Keep it alive while playing, sharing, or saving the file.
public final class XRackCapturedVideo: Sendable {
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
        case videoUnavailable, microphoneDenied, invalidRecordingLimits, missingVideo, videoExceedsLimit

        public var errorDescription: String? {
            switch self {
            case .unavailable: "No camera is available."
            case .permissionDenied: "Camera access is unavailable. Check the application's permissions."
            case .inactivePresenter: "The camera requires a visible, idle view controller."
            case .invalidLimit: "The capture byte limit must be positive."
            case .missingImage: "The camera did not return a valid JPEG."
            case .exceedsLimit: "The captured photo exceeds the requested byte limit."
            case .videoUnavailable: "The system camera does not support video recording."
            case .microphoneDenied: "Microphone access is unavailable. Check the application's permissions."
            case .invalidRecordingLimits: "The recording limits must be positive and within the platform range."
            case .missingVideo: "The camera did not return a video file."
            case .videoExceedsLimit: "The recorded video exceeds the requested byte limit."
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
        guard let result = try await request.capture(from: presenter) else { return nil }
        guard case .photo(let image) = result else { throw Error.missingImage }
        try Task.checkCancellation()
        let photo = try await Task.detached(priority: .userInitiated) {
            try writePhoto(image, maxBytes: maxBytes)
        }.value
        try Task.checkCancellation()
        return photo
    }

    /// Records a movie with audio. Returns nil if the user dismisses the system camera.
    public static func recordVideo(
        from presenter: UIViewController, maxSeconds: Int = 60, maxBytes: UInt64 = 256 * 1024 * 1024
    ) async throws -> XRackCapturedVideo? {
        try Task.checkCancellation()
        guard (1...Int(Int32.max)).contains(maxSeconds), (1...UInt64(Int64.max)).contains(maxBytes) else {
            throw Error.invalidRecordingLimits
        }
        guard isAvailable,
              UIImagePickerController.availableMediaTypes(for: .camera)?.contains(UTType.movie.identifier) == true
        else { throw Error.videoUnavailable }
        try checkPresenter(presenter)
        _ = try XRackMediaPermissions.status(.microphone)
        guard try await XRackMediaPermissions.request(.camera) == .granted else { throw Error.permissionDenied }
        guard try await XRackMediaPermissions.request(.microphone) == .granted else { throw Error.microphoneDenied }
        try checkPresenter(presenter)
        let request = CameraCaptureRequest(video: (maxSeconds, maxBytes))
        guard let result = try await request.capture(from: presenter) else { return nil }
        guard case .movie(let video) = result else { throw Error.missingVideo }
        try Task.checkCancellation()
        return video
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

    fileprivate nonisolated static func writeVideo(_ movie: URL, maxBytes: UInt64) throws -> XRackCapturedVideo {
        guard movie.isFileURL else { throw Error.missingVideo }
        let info = try movie.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
        guard info.isRegularFile == true, let length = info.fileSize, length > 0 else { throw Error.missingVideo }
        guard UInt64(length) <= maxBytes else { throw Error.videoExceedsLimit }
        let manager = FileManager.default
        let directory = manager.temporaryDirectory.appendingPathComponent(
            "xrack-camera-\(UUID().uuidString)", isDirectory: true
        )
        try manager.createDirectory(at: directory, withIntermediateDirectories: false)
        let suffix = movie.pathExtension.lowercased()
        let file = directory.appendingPathComponent("video.\(["mov", "mp4", "m4v"].contains(suffix) ? suffix : "mov")")
        do {
            try manager.copyItem(at: movie, to: file)
            let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard size > 0 else { throw Error.missingVideo }
            guard UInt64(size) <= maxBytes else { throw Error.videoExceedsLimit }
            return XRackCapturedVideo(directory: directory, file: file)
        } catch {
            try? manager.removeItem(at: directory)
            throw error
        }
    }
}

private enum CameraCapture {
    case photo(UIImage)
    case movie(XRackCapturedVideo)
}

@MainActor private final class CameraCaptureRequest: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    private let picker = UIImagePickerController()
    private let videoBytes: UInt64?
    private var reply: CheckedContinuation<CameraCapture?, any Error>?

    init(video: (seconds: Int, bytes: UInt64)? = nil) {
        videoBytes = video?.bytes
        super.init()
        picker.sourceType = .camera
        if let video {
            picker.mediaTypes = [UTType.movie.identifier]
            picker.cameraCaptureMode = .video
            picker.videoQuality = .typeMedium
            picker.videoMaximumDuration = Double(video.seconds)
        } else {
            picker.mediaTypes = [UTType.image.identifier]
        }
        picker.modalPresentationStyle = .fullScreen
        picker.delegate = self
    }

    func capture(from presenter: UIViewController) async throws -> CameraCapture? {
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
        if let videoBytes {
            guard let movie = info[.mediaURL] as? URL else {
                finish(.failure(XRackCamera.Error.missingVideo))
                return
            }
            // UIKit owns the movie URL until the picker is dismissed.
            Task {
                do {
                    let video = try await Task.detached(priority: .userInitiated) {
                        try XRackCamera.writeVideo(movie, maxBytes: videoBytes)
                    }.value
                    finish(.success(.movie(video)))
                } catch { finish(.failure(error)) }
            }
            return
        }
        guard let image = info[.originalImage] as? UIImage else {
            finish(.failure(XRackCamera.Error.missingImage))
            return
        }
        finish(.success(.photo(image)))
    }

    private func finish(_ result: Result<CameraCapture?, any Error>) {
        guard let reply else { return }
        self.reply = nil
        if picker.presentingViewController != nil {
            picker.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
