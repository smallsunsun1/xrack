import Foundation
import Photos
import Synchronization

/// Adds a local image using the system's add-only Photos permission.
@MainActor public enum XRackPhotoLibrary {
    public enum Error: LocalizedError {
        case invalidFile, missingUsageDescription, permissionDenied, missingAsset

        public var errorDescription: String? {
            switch self {
            case .invalidFile: "Provide a supported local image file."
            case .missingUsageDescription: "Add a nonempty NSPhotoLibraryAddUsageDescription to the application's Info.plist."
            case .permissionDenied: "Photo library access denied."
            case .missingAsset: "Photos did not create an image asset."
            }
        }
    }

    /// Returns the created asset's local identifier. Keep the source file alive until the call completes.
    public static func saveImage(_ file: URL) async throws -> String {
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
        return try await publishImage(file)
    }

    // PhotoKit invokes the change block on its own queue.
    private nonisolated static func publishImage(_ file: URL) async throws -> String {
        let identifier = Mutex<String?>(nil)
        try await PHPhotoLibrary.shared().performChanges {
            let request = PHAssetChangeRequest.creationRequestForAssetFromImage(atFileURL: file)
            identifier.withLock { $0 = request?.placeholderForCreatedAsset?.localIdentifier }
        }
        guard let asset = identifier.withLock({ $0 }) else { throw Error.missingAsset }
        return asset
    }
}
