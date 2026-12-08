import Foundation

/// A folder selected with the system document picker.
public struct XRackDocumentDirectory: Sendable {
    private let root: URL
    public let isWritable: Bool

    init(url: URL, writable: Bool) throws {
        guard url.isFileURL else { throw XRackError(message: "The picker returned an invalid folder URL.") }
        root = url
        isWritable = writable
    }

    /// Create a security-scoped bookmark to store in app-private data.
    public func bookmarkData() async throws -> Data {
        try await coordinated(root) { url in
            try url.bookmarkData(options: .minimalBookmark, includingResourceValuesForKeys: nil, relativeTo: nil)
        }
    }

    /// Restore a previously selected folder without opening Files.
    public static func restore(_ bookmark: Data) async throws -> Self {
        try await restore(bookmark, writable: false)
    }

    /// Restore the requested access and check whether the folder is still available.
    public static func restore(_ bookmark: Data, writable: Bool) async throws -> Self {
        let directory = try await Task.detached(priority: .userInitiated) {
            var stale = false
            let url = try URL(
                resolvingBookmarkData: bookmark,
                options: [.withoutUI, .withoutImplicitStartAccessing],
                relativeTo: nil,
                bookmarkDataIsStale: &stale
            )
            guard !stale else { throw XRackError(message: "The folder bookmark is stale. Choose the folder again.") }
            return try Self(url: url, writable: writable)
        }.value
        try await directory.validateAccess()
        return directory
    }

    func validateAccess() async throws {
        try await coordinated(root) { url in
            let values = try url.resourceValues(forKeys: [.isDirectoryKey, .isWritableKey])
            guard values.isDirectory == true else {
                throw XRackError(message: "The bookmark no longer refers to a folder.")
            }
            if self.isWritable && values.isWritable != true {
                throw XRackError(message: "Files does not grant write access to this folder.")
            }
        }
    }

    /// List the immediate children of the selected folder.
    public func entries() async throws -> [Entry] { try await children(of: root) }

    /// Create a new subdirectory inside the selected folder.
    public func createDirectory(named name: String) async throws -> Entry {
        try await create(named: name, in: root, contents: nil)
    }

    /// Save a new file with the requested name. Existing files are preserved.
    public func createFile(named name: String, contents: Data) async throws -> Entry {
        try await create(named: name, in: root, contents: contents)
    }

    private func children(of parent: URL) async throws -> [Entry] {
        try await coordinated(parent) { url in
            let keys: Set<URLResourceKey> = [.isDirectoryKey, .isRegularFileKey, .isSymbolicLinkKey]
            return try FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: Array(keys))
                .compactMap { child in
                    let values = try child.resourceValues(forKeys: keys)
                    guard values.isSymbolicLink != true,
                          values.isDirectory == true || values.isRegularFile == true else { return nil }
                    let name = child.lastPathComponent
                    return Entry(folder: self, url: parent.appendingPathComponent(name), name: name,
                                 isDirectory: values.isDirectory == true)
                }
        }
    }

    private func create(named name: String, in parent: URL, contents: Data?) async throws -> Entry {
        guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, name != ".", name != "..",
              !name.contains("/"), !name.contains("\\"), !name.utf8.contains(0) else {
            throw XRackError(message: "Specify a single file or folder name.")
        }
        return try await coordinated(parent, writing: true) { url in
            let destination = url.appendingPathComponent(name, isDirectory: contents == nil)
            let files = FileManager.default
            do {
                if let contents {
                    let staging = url.appendingPathComponent(".xrack-\(UUID().uuidString)", isDirectory: true)
                    try files.createDirectory(at: staging, withIntermediateDirectories: false)
                    defer { try? files.removeItem(at: staging) }
                    let temporary = staging.appendingPathComponent(name)
                    try contents.write(to: temporary, options: .withoutOverwriting)
                    // A same-volume move publishes the completed file and refuses an existing destination.
                    try files.moveItem(at: temporary, to: destination)
                } else {
                    try files.createDirectory(at: destination, withIntermediateDirectories: false)
                }
            } catch let error as CocoaError where error.code == .fileWriteFileExists {
                throw XRackError(message: "An item with that name already exists.")
            }
            return Entry(folder: self, url: parent.appendingPathComponent(name), name: name,
                         isDirectory: contents == nil)
        }
    }

    private func coordinated<Value: Sendable>(
        _ target: URL, writing: Bool = false, _ operation: @escaping @Sendable (URL) throws -> Value
    ) async throws -> Value {
        try Task.checkCancellation()
        if writing && !isWritable { throw XRackError(message: "The folder has no write grant.") }
        let root = root
        let result = try await Task.detached(priority: .userInitiated) {
            guard root.startAccessingSecurityScopedResource() else {
                throw XRackError(message: "Files no longer grants access to this folder.")
            }
            defer { root.stopAccessingSecurityScopedResource() }
            let folder = root.resolvingSymlinksInPath().standardizedFileURL.pathComponents
            let item = target.resolvingSymlinksInPath().standardizedFileURL.pathComponents
            guard item.starts(with: folder) else {
                throw XRackError(message: "The item is outside the selected folder.")
            }
            var failure: NSError?
            var outcome: Result<Value, any Error>?
            let coordinator = NSFileCoordinator()
            if writing {
                coordinator.coordinate(writingItemAt: target, options: [], error: &failure) { url in
                    outcome = Result {
                        let values = try url.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                        guard values.isDirectory == true, values.isSymbolicLink != true,
                              url.resolvingSymlinksInPath().standardizedFileURL.pathComponents.starts(with: folder) else {
                            throw XRackError(message: "The destination is no longer an authorized folder.")
                        }
                        return try operation(url)
                    }
                }
            } else {
                coordinator.coordinate(readingItemAt: target, options: .withoutChanges, error: &failure) { url in
                    outcome = Result { try operation(url) }
                }
            }
            if let failure { throw failure }
            guard let outcome else { throw XRackError(message: "Files did not supply the folder item.") }
            return try outcome.get()
        }.value
        try Task.checkCancellation()
        return result
    }

    public struct Entry: Sendable {
        fileprivate let folder: XRackDocumentDirectory
        fileprivate let url: URL
        public let name: String
        public let isDirectory: Bool

        /// List an authorized subdirectory.
        public func entries() async throws -> [Self] {
            guard isDirectory else { throw XRackError(message: "The item is not a directory.") }
            return try await folder.children(of: url)
        }

        public func createDirectory(named name: String) async throws -> Self {
            guard isDirectory else { throw XRackError(message: "The item is not a directory.") }
            return try await folder.create(named: name, in: url, contents: nil)
        }

        public func createFile(named name: String, contents: Data) async throws -> Self {
            guard isDirectory else { throw XRackError(message: "The item is not a directory.") }
            return try await folder.create(named: name, in: url, contents: contents)
        }

        /// Read a regular file while its system grant is in scope.
        public func read(maxBytes: Int = 64 * 1024 * 1024) async throws -> Data {
            guard !isDirectory else { throw XRackError(message: "The item is a directory.") }
            guard maxBytes > 0 else { throw XRackError(message: "The file byte limit must be positive.") }
            return try await folder.coordinated(url) { url in
                let values = try url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
                guard values.isRegularFile == true, values.isSymbolicLink != true else {
                    throw XRackError(message: "The item is not a regular file.")
                }
                let input = try FileHandle(forReadingFrom: url)
                defer { try? input.close() }
                var data = Data()
                while let chunk = try input.read(upToCount: min(maxBytes - data.count, 65_535) + 1), !chunk.isEmpty {
                    guard chunk.count <= maxBytes - data.count else {
                        throw XRackError(message: "The file exceeds the requested byte limit.")
                    }
                    data.append(chunk)
                }
                return data
            }
        }
    }
}
