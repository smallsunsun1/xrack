import Foundation
import XRackMobileCore

/// A routing hint from a notification or background job. Validate access in the app.
public struct XRackDelivery: Codable, Equatable, Sendable {
    public let id: String
    public let route: String

    public init?(id: String, route: String) {
        guard withBytes(id, { key in withBytes(route) { xrack_ios_valid_delivery(key, $0) == 1 } }) else { return nil }
        self.id = id
        self.route = route
    }

    public init?(notification: [AnyHashable: Any]) {
        guard let id = notification["xrack_id"] as? String,
              let route = notification["xrack_route"] as? String else { return nil }
        self.init(id: id, route: route)
    }
}

/// The actor serializes read/modify/write and owns the iOS file protection policy.
public actor XRackDeliveryInbox {
    public static let shared = XRackDeliveryInbox()
    private let directory: URL
    init(directory: URL = URL.applicationSupportDirectory.appending(path: "XRackInbox", directoryHint: .isDirectory)) {
        self.directory = directory
    }
    private var file: URL { directory.appending(path: "deliveries-v1.json") }

    private func update(_ id: String?, _ route: String?) throws -> Data? {
        let state: Data?
        do { state = try Data(contentsOf: file) }
        catch CocoaError.fileReadNoSuchFile { state = nil }
        return try Self.transform(state, id, route)
    }

    // The pointer is local to one synchronous C call. Only Data crosses back
    // to the actor, which retains exclusive ownership of the filesystem.
    private nonisolated static func transform(_ state: Data?, _ id: String?, _ route: String?) throws -> Data? {
        var result: OpaquePointer?
        func execute(_ previous: UnsafePointer<xrack_bytes>?) -> Int32 {
            withBytes(id ?? "") { key in
                withBytes(route ?? "") { path in
                    xrack_ios_delivery(previous, id == nil ? xrack_bytes() : key,
                        route == nil ? xrack_bytes() : path, &result)
                }
            }
        }
        let status = state?.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
            var previous = xrack_bytes(data: bytes.bindMemory(to: CChar.self).baseAddress, size: bytes.count)
            return execute(&previous)
        } ?? execute(nil)
        if status == 0 { return nil }
        guard status > 0, let result else { throw XRackError.runtime() }
        defer { xrack_state_data_drop(result) }
        var bytes = xrack_bytes()
        guard xrack_state_data_bytes(result, &bytes) == 0, let data = bytes.data else { throw XRackError.runtime() }
        return Data(bytes: data, count: bytes.size)
    }

    private func commit(_ state: Data?) throws -> Bool {
        guard let state else { return false }
        var folder = directory
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var attributes = URLResourceValues()
        attributes.isExcludedFromBackup = true
        try folder.setResourceValues(attributes)
        try state.write(to: file, options: .atomic)
        return true
    }

    @discardableResult
    public func enqueue(_ event: XRackDelivery) throws -> Bool {
        try commit(update(event.id, event.route))
    }

    public func peek() throws -> XRackDelivery? {
        guard let data = try update(nil, nil) else { return nil }
        return try JSONDecoder().decode(XRackDelivery.self, from: data)
    }

    @discardableResult
    public func acknowledge(_ id: String) throws -> Bool { try commit(update(id, nil)) }
}
