import Foundation
import ImageIO
import UIKit
import UniformTypeIdentifiers

/// Image transfers initiated by a UIKit or SwiftUI host.
@MainActor public enum XRackImageClipboard {
    /// Copy an existing image to the system pasteboard without re-encoding it.
    public static func copy(_ file: URL, maxBytes: UInt64 = 64 * 1024 * 1024) async throws {
        guard maxBytes > 0 else { throw XRackError(message: "The image byte limit must be positive.") }
        let (type, data) = try await Task.detached(priority: .userInitiated) {
            let batch = try XRackOpenedDocuments.copyOnWorker([file], maxTotalBytes: maxBytes)
            defer { withExtendedLifetime(batch) {} }
            guard let image = batch.files.first else { throw XRackError(message: "The image is unavailable.") }
            let type = try imageType(at: image)
            return (type, try Data(contentsOf: image))
        }.value
        try Task.checkCancellation()
        UIPasteboard.general.items = [[type: data]]
    }

    /// Paste the first image supplied by a UIKit or SwiftUI system paste control.
    /// Keep the returned batch alive while XRack is using its file URL.
    public static func paste(from providers: [NSItemProvider], maxBytes: UInt64 = 64 * 1024 * 1024) async throws -> XRackOpenedDocuments? {
        guard maxBytes > 0 else { throw XRackError(message: "The image byte limit must be positive.") }
        for provider in providers {
            guard let identifier = mediaRepresentationType(provider, conformingTo: .image) else { continue }
            let batch = try await copyMediaRepresentation(from: provider, type: identifier, maxBytes: maxBytes)
            guard let file = batch.files.first else { throw XRackError(message: "The image is unavailable.") }
            try await Task.detached(priority: .userInitiated) { _ = try imageType(at: file) }.value
            try Task.checkCancellation()
            return batch
        }
        return nil
    }

    private nonisolated static func imageType(at file: URL) throws -> String {
        guard let image = CGImageSourceCreateWithURL(file as CFURL, nil),
              CGImageSourceGetCount(image) > 0, let type = CGImageSourceGetType(image),
              UTType(type as String)?.conforms(to: .image) == true else {
            throw XRackError(message: "The clipboard item is not a supported image.")
        }
        return type as String
    }
}
