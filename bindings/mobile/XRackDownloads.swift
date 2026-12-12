import Foundation
import XRackMobileCore

public enum XRackDownloadState: String, Sendable, Codable {
    case queued, running, completed, failed
}

public struct XRackDownloadStatus: Sendable, Equatable {
    public let state: XRackDownloadState
    public let receivedBytes: Int64
    public let totalBytes: Int64?
    public let file: URL?
    public let errorCode: Int?
}

/// Downloads owned by a background URL session associated with the host application.
@MainActor
public final class XRackDownloads: NSObject {
    public static let shared = XRackDownloads()

    private override init() { super.init() }

    /// Enqueue an HTTP or HTTPS download and return the ID to save with the app's state.
    public func enqueue(_ url: URL) throws -> UUID {
        var error: NSError?
        guard let text = xrack_ios_download_enqueue(url, &error),
              let id = UUID(uuidString: text) else {
            throw error ?? URLError(.cannotWriteToFile)
        }
        return id
    }

    /// Query a saved ID, including after a process restart.
    public func status(_ id: UUID) async throws -> XRackDownloadStatus? {
        try await withCheckedThrowingContinuation { continuation in
            xrack_ios_download_status(id.uuidString) { rawState, received, total, code, path, error in
                if let error {
                    continuation.resume(throwing: error)
                    return
                }
                let state: XRackDownloadState
                switch rawState {
                case 1: state = .queued
                case 2: state = .running
                case 3: state = .completed
                case 4: state = .failed
                default:
                    continuation.resume(returning: nil)
                    return
                }
                continuation.resume(returning: XRackDownloadStatus(
                    state: state, receivedBytes: received, totalBytes: total >= 0 ? total : nil,
                    file: path.map { URL(fileURLWithPath: $0) },
                    errorCode: state == .failed ? Int(code) : nil
                ))
            }
        }
    }

    /// Cancel an active download or remove its completed file.
    @discardableResult
    public func remove(_ id: UUID) async throws -> Bool {
        try await withCheckedThrowingContinuation { continuation in
            xrack_ios_download_remove(id.uuidString) { removed, error in
                if let error {
                    continuation.resume(throwing: error)
                } else {
                    continuation.resume(returning: removed == 1)
                }
            }
        }
    }

    /// Forward the matching UIApplicationDelegate background session callback here.
    @discardableResult
    public func handleBackgroundEvents(for sessionIdentifier: String, completionHandler: @escaping () -> Void) -> Bool {
        xrack_ios_download_background_events(sessionIdentifier, completionHandler) == 1
    }
}
