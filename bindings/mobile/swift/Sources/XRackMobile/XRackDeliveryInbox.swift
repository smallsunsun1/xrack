import Foundation

/// A routing hint from a notification or background job. Validate access in the app.
public struct XRackDelivery: Codable, Equatable, Sendable {
    public let id: String
    public let route: String

    public init?(id: String, route: String) {
        let invalid = CharacterSet.controlCharacters
        guard !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, id.utf16.count <= 256,
              !route.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, route.utf16.count <= 4096,
              id.rangeOfCharacter(from: invalid) == nil, route.rangeOfCharacter(from: invalid) == nil else { return nil }
        self.id = id
        self.route = route
    }

    /// Read custom keys outside aps before crossing an actor boundary.
    public init?(notification: [AnyHashable: Any]) {
        guard let id = notification["xrack_id"] as? String,
              let route = notification["xrack_route"] as? String else { return nil }
        self.init(id: id, route: route)
    }
}

/// A single app-wide FIFO. Acknowledge after handling to survive process recreation.
public actor XRackDeliveryInbox {
    public static let shared = XRackDeliveryInbox()
    private struct State: Codable {
        var pending: [XRackDelivery] = []
        var handled: [String] = []
    }
    private let directory: URL
    init(directory: URL = URL.applicationSupportDirectory.appending(path: "XRackInbox", directoryHint: .isDirectory)) {
        self.directory = directory
    }

    private var file: URL { directory.appending(path: "deliveries-v1.json") }

    private func read() throws -> State {
        do { return try JSONDecoder().decode(State.self, from: Data(contentsOf: file)) }
        catch CocoaError.fileReadNoSuchFile { return State() }
    }

    private func write(_ state: State) throws {
        var folder = directory
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var attributes = URLResourceValues()
        attributes.isExcludedFromBackup = true
        try folder.setResourceValues(attributes)
        try JSONEncoder().encode(state).write(to: file, options: .atomic)
    }

    @discardableResult
    public func enqueue(_ event: XRackDelivery) throws -> Bool {
        var state = try read()
        if state.handled.contains(event.id) || state.pending.contains(where: { $0.id == event.id }) { return false }
        guard state.pending.count < 128 else { throw XRackError(message: "XRack delivery inbox is full") }
        state.pending.append(event)
        try write(state)
        return true
    }

    public func peek() throws -> XRackDelivery? { try read().pending.first }

    @discardableResult
    public func acknowledge(_ id: String) throws -> Bool {
        var state = try read()
        guard state.pending.first?.id == id else { return false }
        state.pending.removeFirst()
        state.handled.append(id)
        if state.handled.count > 128 { state.handled.removeFirst() }
        try write(state)
        return true
    }
}
