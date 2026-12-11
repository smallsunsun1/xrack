import Foundation
import UniformTypeIdentifiers

/// A complete share saved by an app extension. Keep it in the inbox until imported.
public struct XRackReceivedShare: Sendable {
    public let id: UUID
    public let text: String?
    public let files: [URL]
}

/// A durable inbox shared by an iOS app and its Share Extension.
public struct XRackShareInbox: Sendable {
    public enum Error: LocalizedError {
        case invalidAppGroup
        case emptyShare
        case unsupportedAttachment
        case tooManyAttachments
        case byteLimit
        case invalidDelivery

        public var errorDescription: String? {
            switch self {
            case .invalidAppGroup: "The app and Share Extension need the same App Group."
            case .emptyShare: "The share contains no text, links or files."
            case .unsupportedAttachment: "The share contains an attachment that could not be copied as a file."
            case .tooManyAttachments: "A share can contain up to 32 attachments."
            case .byteLimit: "The share exceeds the requested byte limit."
            case .invalidDelivery: "A saved share contains invalid data."
            }
        }
    }

    private let root: URL

    public init(appGroup: String) throws {
        guard let container = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: appGroup
        ) else { throw Error.invalidAppGroup }
        self.init(container: container)
    }

    init(container: URL) {
        root = container.appendingPathComponent("xrack-share-inbox-v1", isDirectory: true)
    }

    /// Copy the Share Extension's input while the item providers' grants are valid.
    /// A complete batch becomes visible when its directory is moved into the inbox.
    @MainActor @discardableResult
    public func accept(
        _ items: [NSExtensionItem], maxTotalBytes: UInt64 = 64 * 1024 * 1024
    ) async throws -> UUID {
        let providers = items.flatMap { $0.attachments ?? [] }
        guard providers.count <= 32 else { throw Error.tooManyAttachments }
        guard maxTotalBytes > 0 else { throw Error.byteLimit }
        let filesystem = FileManager.default
        let id = UUID()
        let temporary = root.appendingPathComponent(".incoming-\(id.uuidString)", isDirectory: true)
        try filesystem.createDirectory(at: root, withIntermediateDirectories: true)
        try filesystem.createDirectory(at: temporary, withIntermediateDirectories: false)
        do {
            var remaining = maxTotalBytes
            var text = ""
            var texts = Set<String>()
            func append(_ value: String) throws {
                guard !value.isEmpty, texts.insert(value).inserted else { return }
                let separator = text.isEmpty ? "" : "\n"
                let size = UInt64(value.utf8.count) + UInt64(separator.utf8.count)
                guard size <= remaining else { throw Error.byteLimit }
                remaining -= size
                text += separator + value
            }
            for item in items {
                if let text = item.attributedContentText?.string { try append(text) }
            }
            var fileCount = 0
            for provider in providers {
                try Task.checkCancellation()
                let location = temporary.appendingPathComponent("files/\(fileCount)", isDirectory: true)
                switch try await Self.load(provider, to: location, remaining: remaining) {
                case .text(let value):
                    try append(value)
                case .file(let size):
                    remaining -= size
                    fileCount += 1
                }
            }
            guard !text.isEmpty || fileCount != 0 else { throw Error.emptyShare }
            if !text.isEmpty {
                try text.write(to: temporary.appendingPathComponent("text.txt"), atomically: true, encoding: .utf8)
            }
            try Task.checkCancellation()
            try filesystem.moveItem(at: temporary, to: deliveryURL(id))
            return id
        } catch {
            try? filesystem.removeItem(at: temporary)
            throw error
        }
    }

    /// List complete deliveries, oldest first. Reading does not consume them.
    public func pending() throws -> [XRackReceivedShare] {
        let filesystem = FileManager.default
        let entries: [URL]
        do {
            entries = try filesystem.contentsOfDirectory(
                at: root, includingPropertiesForKeys: [.creationDateKey], options: [.skipsHiddenFiles]
            )
        } catch let failure as CocoaError where failure.code == .fileReadNoSuchFile || failure.code == .fileNoSuchFile {
            return []
        }
        let ordered = try entries.compactMap { entry -> (URL, UUID, Date)? in
            guard let id = UUID(uuidString: entry.lastPathComponent), id.uuidString == entry.lastPathComponent else { return nil }
            let date = try entry.resourceValues(forKeys: [.creationDateKey]).creationDate ?? .distantPast
            return (entry, id, date)
        }.sorted {
            $0.2 == $1.2 ? $0.1.uuidString < $1.1.uuidString : $0.2 < $1.2
        }
        return try ordered.map { try Self.read(id: $0.1, from: $0.0) }
    }

    /// Remove a delivery after the app has saved any content it needs to keep.
    public func acknowledge(_ id: UUID) throws {
        do {
            try FileManager.default.removeItem(at: deliveryURL(id))
        } catch let failure as CocoaError where failure.code == .fileNoSuchFile {
            return
        }
    }

    private func deliveryURL(_ id: UUID) -> URL {
        root.appendingPathComponent(id.uuidString, isDirectory: true)
    }

    private static func read(id: UUID, from delivery: URL) throws -> XRackReceivedShare {
        let kind = try delivery.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        guard kind.isDirectory == true, kind.isSymbolicLink == false else { throw Error.invalidDelivery }
        let textFile = delivery.appendingPathComponent("text.txt")
        let text: String?
        do {
            let kind = try textFile.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
            guard kind.isRegularFile == true, kind.isSymbolicLink == false else { throw Error.invalidDelivery }
            text = try String(contentsOf: textFile, encoding: .utf8)
        } catch let failure as CocoaError where failure.code == .fileReadNoSuchFile || failure.code == .fileNoSuchFile {
            text = nil
        }

        let slots: [URL]
        let filesystem = FileManager.default
        let directory = delivery.appendingPathComponent("files", isDirectory: true)
        do {
            let kind = try directory.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
            guard kind.isDirectory == true, kind.isSymbolicLink == false else { throw Error.invalidDelivery }
            slots = try filesystem.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
        } catch let failure as CocoaError where failure.code == .fileReadNoSuchFile || failure.code == .fileNoSuchFile {
            slots = []
        }
        guard slots.count <= 32 else { throw Error.invalidDelivery }
        let files = try (0..<slots.count).map { index in
            let folder = directory.appendingPathComponent(String(index), isDirectory: true)
            let kind = try folder.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
            guard kind.isDirectory == true, kind.isSymbolicLink == false else { throw Error.invalidDelivery }
            let files = try filesystem.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
            guard files.count == 1, let file = files.first else { throw Error.invalidDelivery }
            let fileKind = try file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
            guard fileKind.isRegularFile == true, fileKind.isSymbolicLink == false else { throw Error.invalidDelivery }
            return file
        }
        guard text != nil || !files.isEmpty else { throw Error.invalidDelivery }
        return XRackReceivedShare(id: id, text: text, files: files)
    }

    private enum Part: Sendable {
        case text(String)
        case file(UInt64)
    }

    @MainActor private static func load(
        _ provider: NSItemProvider, to folder: URL, remaining: UInt64
    ) async throws -> Part {
        let suggestedName = provider.suggestedName
        if let urlType = [UTType.fileURL, UTType.url].first(where: {
            provider.hasItemConformingToTypeIdentifier($0.identifier)
        }) {
            if provider.canLoadObject(ofClass: NSURL.self) {
                return try await withCheckedThrowingContinuation { reply in
                    _ = provider.loadObject(ofClass: NSURL.self) { value, error in
                        reply.resume(with: Result {
                            if let error { throw error }
                            guard let url = value as? NSURL else { throw Error.unsupportedAttachment }
                            return try readURL(url as URL, name: suggestedName, to: folder, remaining: remaining)
                        })
                    }
                }
            }
            return try await withCheckedThrowingContinuation { reply in
                provider.loadItem(forTypeIdentifier: urlType.identifier, options: nil) { value, error in
                    reply.resume(with: Result {
                        if let error { throw error }
                        guard let url = value as? URL else { throw Error.unsupportedAttachment }
                        return try readURL(url, name: suggestedName, to: folder, remaining: remaining)
                    })
                }
            }
        }
        let identifiers = provider.registeredTypeIdentifiers
        let fileType = identifiers.first { identifier in
            guard let type = UTType(identifier) else { return false }
            return type != .data && type.conforms(to: .data) && !type.conforms(to: .text)
        }
        let hasFilename = suggestedName.map { !($0 as NSString).pathExtension.isEmpty } ?? false
        if fileType == nil && !hasFilename && provider.canLoadObject(ofClass: NSString.self) {
            return try await withCheckedThrowingContinuation { reply in
                _ = provider.loadObject(ofClass: NSString.self) { value, error in
                    reply.resume(with: Result {
                        if let error { throw error }
                        guard let value = value as? NSString else { throw Error.unsupportedAttachment }
                        return .text(value as String)
                    })
                }
            }
        }
        guard let identifier = fileType ?? identifiers.first else { throw Error.unsupportedAttachment }
        return try await withCheckedThrowingContinuation { reply in
            _ = provider.loadFileRepresentation(forTypeIdentifier: identifier) { url, error in
                reply.resume(with: Result {
                    if let error { throw error }
                    guard let url else { throw Error.unsupportedAttachment }
                    // The provider's temporary URL is valid only until this callback returns.
                    return try copyFile(url, name: suggestedName, to: folder, remaining: remaining)
                })
            }
        }
    }

    private static func readURL(
        _ url: URL, name: String?, to folder: URL, remaining: UInt64
    ) throws -> Part {
        if url.isFileURL { return try copyFile(url, name: name, to: folder, remaining: remaining) }
        return .text(url.absoluteString)
    }

    private static func copyFile(
        _ source: URL, name: String?, to folder: URL, remaining: UInt64
    ) throws -> Part {
        let scoped = source.startAccessingSecurityScopedResource()
        defer { if scoped { source.stopAccessingSecurityScopedResource() } }
        let properties = try source.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        guard properties.isRegularFile == true, properties.isSymbolicLink == false else {
            throw Error.unsupportedAttachment
        }
        var filename = (name.flatMap { $0.isEmpty ? nil : $0 } ?? source.lastPathComponent)
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "\\", with: "_")
            .replacingOccurrences(of: "\\0", with: "_")
        if filename.isEmpty || filename == "." || filename == ".." { filename = "document" }
        if (filename as NSString).pathExtension.isEmpty && !source.pathExtension.isEmpty {
            filename += "." + source.pathExtension
        }
        let filesystem = FileManager.default
        try filesystem.createDirectory(at: folder, withIntermediateDirectories: true)
        let destination = folder.appendingPathComponent(filename)
        guard filesystem.createFile(atPath: destination.path, contents: nil) else {
            throw CocoaError(.fileWriteUnknown)
        }
        let input = try FileHandle(forReadingFrom: source)
        defer { try? input.close() }
        let output = try FileHandle(forWritingTo: destination)
        defer { try? output.close() }
        var bytes: UInt64 = 0
        while let chunk = try input.read(upToCount: 64 * 1024), !chunk.isEmpty {
            guard UInt64(chunk.count) <= remaining - bytes else { throw Error.byteLimit }
            try output.write(contentsOf: chunk)
            bytes += UInt64(chunk.count)
        }
        return .file(bytes)
    }
}
