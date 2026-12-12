import Foundation
import Photos
import Synchronization

/// Adds local images and videos using the system's add-only Photos permission.
@MainActor public enum XRackPhotoLibrary {
    public enum Error: LocalizedError {
        case invalidFile, missingUsageDescription, permissionDenied, missingAsset

        public var errorDescription: String? {
            switch self {
            case .invalidFile: "Provide a supported local media file."
            case .missingUsageDescription: "Add a nonempty NSPhotoLibraryAddUsageDescription to the application's Info.plist."
            case .permissionDenied: "Photo library access denied."
            case .missingAsset: "Photos did not create the media asset."
            }
        }
    }

    /// Returns the created asset's local identifier. Keep the source file alive until the call completes.
    public static func saveImage(_ file: URL) async throws -> String {
        try await save(file, video: false)
    }

    /// Adds a local movie and returns the asset's local identifier.
    public static func saveVideo(_ file: URL) async throws -> String {
        try await save(file, video: true)
    }

    private static func save(_ file: URL, video: Bool) async throws -> String {
        try Task.checkCancellation()
        guard file.isFileURL else { throw Error.invalidFile }
        let key = "NSPhotoLibraryAddUsageDescription"
        guard let description = Bundle.main.object(forInfoDictionaryKey: key) as? String,
              !description.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw Error.missingUsageDescription
        }
        var status = PHPhotoLibrary.authorizationStatus(for: .addOnly)
        if status == .notDetermined { status = await PHPhotoLibrary.requestAuthorization(for: .addOnly) }
        guard status == .authorized || status == .limited else { throw Error.permissionDenied }
        try Task.checkCancellation()
        return try await publish(file, video: video)
    }

    // PhotoKit invokes the change block on its own queue.
    private nonisolated static func publish(_ file: URL, video: Bool) async throws -> String {
        let identifier = Mutex<String?>(nil)
        try await PHPhotoLibrary.shared().performChanges {
            let request = video
                ? PHAssetChangeRequest.creationRequestForAssetFromVideo(atFileURL: file)
                : PHAssetChangeRequest.creationRequestForAssetFromImage(atFileURL: file)
            identifier.withLock { $0 = request?.placeholderForCreatedAsset?.localIdentifier }
        }
        guard let asset = identifier.withLock({ $0 }) else { throw Error.missingAsset }
        return asset
    }
}
