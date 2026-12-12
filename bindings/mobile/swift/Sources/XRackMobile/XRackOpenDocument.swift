import Foundation

/// A single file opened in its iOS document provider.
public struct XRackOpenDocument: Sendable {
    private let url: URL
    public let isWritable: Bool
    public var name: String { url.lastPathComponent }

    init(url: URL, writable: Bool) throws {
        guard url.isFileURL else { throw XRackError(message: "Choose a file URL.") }
        self.url = url
        isWritable = writable
    }

    /// Resolve a saved bookmark and check that the provider still grants access.
    public static func restore(_ bookmark: Data, writable: Bool = false) async throws -> Self {
        let document = try await Task.detached(priority: .userInitiated) {
            var stale = false
            let url = try URL(
                resolvingBookmarkData: bookmark, options: [.withoutUI, .withoutImplicitStartAccessing],
                relativeTo: nil, bookmarkDataIsStale: &stale
            )
            guard !stale else { throw XRackError(message: "The document bookmark is stale. Open the document again.") }
            return try Self(url: url, writable: writable)
        }.value
        try await document.validateAccess()
        return document
    }

    func validateAccess() async throws {
        try await coordinated { url in
            try FileHandle(forReadingFrom: url).close()
            if isWritable, try url.resourceValues(forKeys: [.isWritableKey]).isWritable != true {
                throw XRackError(message: "Files only permits reading this document.")
            }
        }
    }

    /// Create an opaque bookmark to keep in private app storage.
    public func bookmarkData() async throws -> Data {
        try await coordinated { url in
            try url.bookmarkData(options: .minimalBookmark, includingResourceValuesForKeys: nil, relativeTo: nil)
        }
    }

    public func read(maxBytes: Int = 64 * 1024 * 1024) async throws -> Data {
        guard maxBytes > 0 else { throw XRackError(message: "The document read limit must be positive.") }
        return try await coordinated { url in
            let input = try FileHandle(forReadingFrom: url)
            defer { try? input.close() }
            var bytes = Data()
            while bytes.count < maxBytes {
                let count = min(64 * 1024, maxBytes - bytes.count)
                guard let chunk = try input.read(upToCount: count), !chunk.isEmpty else { return bytes }
                bytes.append(chunk)
            }
            if let extra = try input.read(upToCount: 1), !extra.isEmpty {
                throw XRackError(message: "The document exceeds the requested byte limit.")
            }
            return bytes
        }
    }

    /// Replace the original file under a coordinated write.
    public func replace(with contents: Data) async throws {
        guard isWritable else { throw XRackError(message: "This handle was opened for reading.") }
        try await coordinated(writing: true) { url in try contents.write(to: url, options: .atomic) }
    }

    private func coordinated<Value: Sendable>(
        writing: Bool = false, _ operation: @escaping @Sendable (URL) throws -> Value
    ) async throws -> Value {
        try Task.checkCancellation()
        return try await Task.detached(priority: .userInitiated) {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            var error: NSError?
            var result: Result<Value, any Error>?
            let accessor: (URL) -> Void = { file in
                result = Result {
                    let values = try file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
                    guard values.isRegularFile == true, values.isSymbolicLink != true else {
                        throw XRackError(message: "The selected item is not a regular file.")
                    }
                    return try operation(file)
                }
            }
            let coordinator = NSFileCoordinator()
            if writing {
                coordinator.coordinate(writingItemAt: url, options: .forReplacing, error: &error, byAccessor: accessor)
            } else {
                coordinator.coordinate(readingItemAt: url, options: .withoutChanges, error: &error, byAccessor: accessor)
            }
            if let error { throw error }
            guard let result else { throw XRackError(message: "Files could not access this document.") }
            return try result.get()
        }.value
    }
}
