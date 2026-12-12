import AVFoundation
import Foundation
import UIKit

/// Camera and microphone authorization for a host embedding XRack.
@MainActor public enum XRackMediaPermissions {
    public enum Permission: Sendable {
        case camera, microphone

        fileprivate var mediaType: AVMediaType { self == .camera ? .video : .audio }
        fileprivate var usageDescription: String {
            self == .camera ? "NSCameraUsageDescription" : "NSMicrophoneUsageDescription"
        }
    }

    public enum Status: Equatable, Sendable {
        case notDetermined, restricted, denied, granted
    }

    public static func status(_ permission: Permission) throws -> Status {
        try validateUsageDescription(permission)
        switch AVCaptureDevice.authorizationStatus(for: permission.mediaType) {
        case .notDetermined: return .notDetermined
        case .restricted: return .restricted
        case .denied: return .denied
        case .authorized: return .granted
        @unknown default: return .restricted
        }
    }

    private static func validateUsageDescription(_ permission: Permission) throws {
        let key = permission.usageDescription
        guard let text = Bundle.main.object(forInfoDictionaryKey: key) as? String,
              !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw XRackError(message: "Add a nonempty \(key) to the application's Info.plist.")
        }
    }

    public static func request(_ permission: Permission) async throws -> Status {
        try Task.checkCancellation()
        let before = try status(permission)
        guard before == .notDetermined else { return before }
        _ = await AVCaptureDevice.requestAccess(for: permission.mediaType)
        try Task.checkCancellation()
        return try status(permission)
    }

    /// A scene-scoped observation. Retain it until the page is no longer interested in permission changes.
    public typealias Observation = XRackSceneObservation<Status>

    /// Read and refresh the system's decision on scene activation without displaying a permission prompt.
    public static func observe(_ permission: Permission, in scene: UIWindowScene) throws -> Observation {
        try validateUsageDescription(permission)
        return Observation(scene: scene) { try? status(permission) }
    }
}
