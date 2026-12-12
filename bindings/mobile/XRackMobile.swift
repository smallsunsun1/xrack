import LocalAuthentication
import Network
import QuartzCore
import SwiftUI
import UIKit
import XRackMobileCore

/// System verification of the device owner from a foreground scene.
@MainActor public enum XRackDeviceAuthentication {
    public enum Outcome: Sendable, Equatable {
        case authenticated, canceled, unavailable
    }

    @MainActor private final class Challenge {
        let context = LAContext()
        func cancel() { context.invalidate() }
    }

    private static var authenticating = false

    /// Call in response to a user action. Cancelling the task dismisses its prompt.
    public static func authenticate(reason: String) async throws -> Outcome {
        try Task.checkCancellation()
        let reason = reason.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !reason.isEmpty else {
            throw XRackError(message: "Device authentication requires a nonempty reason.")
        }
        guard !authenticating else {
            throw XRackError(message: "Another device authentication request is active.")
        }
        authenticating = true
        let challenge = Challenge()
        let context = challenge.context
        defer {
            challenge.cancel()
            authenticating = false
        }
        do {
            var failure: NSError?
            guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &failure) else {
                if let failure { throw failure }
                throw XRackError(message: "iOS could not verify the device owner.")
            }
            if context.biometryType == .faceID {
                let description = Bundle.main.object(forInfoDictionaryKey: "NSFaceIDUsageDescription") as? String
                guard let description, !description.isEmpty else {
                    throw XRackError(message: "Add a nonempty NSFaceIDUsageDescription to the application's Info.plist.")
                }
            }
            let passed = try await withTaskCancellationHandler {
                try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            } onCancel: {
                Task { @MainActor in challenge.cancel() }
            }
            try Task.checkCancellation()
            guard passed else { throw XRackError(message: "iOS could not verify the device owner.") }
            return .authenticated
        } catch {
            try Task.checkCancellation()
            guard let failure = error as? LAError else { throw error }
            switch failure.code {
            case .appCancel, .systemCancel, .userCancel, .userFallback: return .canceled
            case .passcodeNotSet, .biometryNotAvailable, .biometryNotEnrolled: return .unavailable
            default: throw error
            }
        }
    }
}

public enum XRackNetworkAvailability: Sendable, Equatable {
    case unknown, unavailable, available
}

/// The default network path reported by the operating system.
public struct XRackNetworkStatus: Sendable, Equatable {
    public let availability: XRackNetworkAvailability
    public let metered: Bool?
    public let constrained: Bool?
}

/// Keep this object alive while observing its stream. Cancel it to stop native monitoring.
public final class XRackNetworkMonitor: Sendable {
    public let updates: AsyncStream<XRackNetworkStatus>
    private let continuation: AsyncStream<XRackNetworkStatus>.Continuation
    private let monitor = NWPathMonitor()

    public init() {
        let stream = AsyncStream<XRackNetworkStatus>.makeStream(bufferingPolicy: .bufferingNewest(1))
        updates = stream.stream
        continuation = stream.continuation
        let sink = stream.continuation
        sink.yield(XRackNetworkStatus(availability: .unknown, metered: nil, constrained: nil))
        monitor.pathUpdateHandler = { path in
            let available = path.status == .satisfied
            sink.yield(XRackNetworkStatus(
                availability: available ? .available : .unavailable,
                metered: available ? path.isExpensive : nil,
                constrained: available ? path.isConstrained : nil
            ))
        }
        monitor.start(queue: DispatchQueue(label: "dev.xrack.network"))
    }

    public func cancel() {
        monitor.cancel()
        continuation.finish()
    }

    deinit { cancel() }
}

/// A batch of private copies of files delivered to a UIKit host.
/// Keep the batch alive while accessing its file URLs.
public final class XRackOpenedDocuments: @unchecked Sendable {
    // The native batch owns immutable paths and may be released on any thread.
    fileprivate let native: OpaquePointer
    public let files: [URL]

    private init(_ native: OpaquePointer, files: [URL]) {
        self.native = native
        self.files = files
    }

    /// Copy the file URLs supplied to the host's scene delegate on a worker.
    public static func copy(from urls: [URL], maxTotalBytes: UInt64) async throws -> XRackOpenedDocuments {
        try Task.checkCancellation()
        let batch = try await Task.detached(priority: .userInitiated) {
            try copyOnWorker(urls, maxTotalBytes: maxTotalBytes)
        }.value
        try Task.checkCancellation()
        return batch
    }

    static func copyOnWorker(_ urls: [URL], maxTotalBytes: UInt64) throws -> XRackOpenedDocuments {
        let references = urls.map { $0 as NSURL }
        let handles: [UnsafeRawPointer?] = references.map {
            UnsafeRawPointer(Unmanaged.passUnretained($0).toOpaque())
        }
        let batch = withExtendedLifetime(references) {
            handles.withUnsafeBufferPointer {
                xrack_ios_copy_opened_documents($0.baseAddress, $0.count, maxTotalBytes)
            }
        }
        guard let batch else { throw XRackError.runtime() }
        do {
            let files = try (0..<xrack_documents_count(batch)).map { index in
                var path = xrack_bytes()
                guard xrack_documents_path(batch, index, &path) == 0, let data = path.data else {
                    throw XRackError.runtime()
                }
                let bytes = UnsafeBufferPointer(start: UnsafeRawPointer(data).assumingMemoryBound(to: UInt8.self),
                                                count: path.size)
                return URL(fileURLWithPath: String(decoding: bytes, as: UTF8.self))
            }
            return XRackOpenedDocuments(batch, files: files)
        } catch {
            xrack_documents_drop(batch)
            throw error
        }
    }

    deinit { xrack_documents_drop(native) }
}

/// The ABI version implemented by the bundled XRack host runtime.
public enum XRackMobile {
    public static var abiVersion: UInt32 { xrack_host_abi_version() }
}

public struct XRackError: LocalizedError, Sendable {
    public let message: String
    public var errorDescription: String? { message }

    fileprivate static func runtime() -> Self {
        Self(message: xrack_last_error().map { String(cString: $0) } ?? "XRack operation failed")
    }
}

private func withBytes<T>(_ text: String, _ body: (xrack_bytes) -> T) -> T {
    text.withCString { bytes in body(xrack_bytes(data: bytes, size: text.utf8.count)) }
}

private func decodeBytes(_ bytes: xrack_bytes) -> String {
    bytes.data.map {
        String(decoding: UnsafeRawBufferPointer(start: $0, count: bytes.size), as: UTF8.self)
    } ?? ""
}

private func withNativeValues<T>(
    _ values: [XRackValue], _ body: (UnsafeBufferPointer<OpaquePointer?>) throws -> T
) throws -> T {
    var inputs: [OpaquePointer?] = []
    inputs.reserveCapacity(values.count)
    defer { inputs.forEach { xrack_value_drop($0) } }
    for value in values { inputs.append(try value.makeNative()) }
    return try inputs.withUnsafeBufferPointer(body)
}

private func withFieldNames<T>(_ names: [String], _ body: (UnsafeBufferPointer<xrack_bytes>) -> T) -> T {
    var utf8: [CChar] = []
    let ranges = names.map { name in
        let start = utf8.count
        utf8.append(contentsOf: name.utf8.map { CChar(bitPattern: $0) })
        return start..<utf8.count
    }
    return utf8.withUnsafeBufferPointer { text in
        let fields = ranges.map { xrack_bytes(data: text.baseAddress?.advanced(by: $0.lowerBound), size: $0.count) }
        return fields.withUnsafeBufferPointer(body)
    }
}

/// An XRack length in logical pixels.
public struct XRackLength: Equatable, Sendable {
    public let pixels: Double

    public init(pixels: Double) { self.pixels = pixels }
}

/// A packed sRGB color with eight bits per channel, in 0xRRGGBBAA order.
public struct XRackColor: Equatable, Sendable {
    public let rgba: UInt32

    public init(rgba: UInt32) { self.rgba = rgba }

    public init(red: UInt8, green: UInt8, blue: UInt8, alpha: UInt8 = 255) {
        rgba = UInt32(red) << 24 | UInt32(green) << 16 | UInt32(blue) << 8 | UInt32(alpha)
    }
}

/// A value shared by the component and its native host. Collections carry their XRack type.
public indirect enum XRackValue: Equatable, Sendable {
    case bool(Bool)
    case int(Int64)
    case float(Double)
    case string(String)
    case length(XRackLength)
    case color(XRackColor)
    case date(DateComponents)
    case time(DateComponents)
    case record(type: String, fields: [String: XRackValue])
    case list(elementType: String, values: [XRackValue])

    fileprivate init(_ pointer: OpaquePointer) throws {
        switch xrack_value_kind(pointer) {
        case 1:
            var value: UInt8 = 0
            guard xrack_read_bool(pointer, &value) == 0 else { throw XRackError.runtime() }
            self = .bool(value != 0)
        case 2:
            var value: Int64 = 0
            guard xrack_read_int(pointer, &value) == 0 else { throw XRackError.runtime() }
            self = .int(value)
        case 3:
            var value: Double = 0
            guard xrack_read_float(pointer, &value) == 0 else { throw XRackError.runtime() }
            self = .float(value)
        case 4:
            var bytes = xrack_bytes()
            guard xrack_read_string(pointer, &bytes) == 0 else { throw XRackError.runtime() }
            self = .string(decodeBytes(bytes))
        case 5:
            var count = 0
            guard xrack_record_field_count(pointer, &count) == 0 else { throw XRackError.runtime() }
            var fields: [String: XRackValue] = [:]
            fields.reserveCapacity(count)
            for index in 0..<count {
                var name = xrack_bytes()
                var field: OpaquePointer?
                guard xrack_record_entry(pointer, index, &name, &field) == 0, let field else {
                    throw XRackError.runtime()
                }
                defer { xrack_value_drop(field) }
                fields[decodeBytes(name)] = try XRackValue(field)
            }
            self = .record(type: try Self.collectionType(pointer), fields: fields)
        case 6:
            var count = 0
            guard xrack_list_length(pointer, &count) == 0 else { throw XRackError.runtime() }
            let values = try (0..<count).map { index in
                guard let value = xrack_list_at(pointer, index) else { throw XRackError.runtime() }
                defer { xrack_value_drop(value) }
                return try XRackValue(value)
            }
            self = .list(elementType: try Self.collectionType(pointer), values: values)
        case 7:
            var pixels: Double = 0
            guard xrack_read_length(pointer, &pixels) == 0 else { throw XRackError.runtime() }
            self = .length(XRackLength(pixels: pixels))
        case 8:
            var rgba: UInt32 = 0
            guard xrack_read_color(pointer, &rgba) == 0 else { throw XRackError.runtime() }
            self = .color(XRackColor(rgba: rgba))
        case 9:
            var fields = xrack_date_fields()
            guard xrack_read_date(pointer, &fields) == 0 else { throw XRackError.runtime() }
            self = .date(DateComponents(year: Int(fields.year), month: Int(fields.month), day: Int(fields.day)))
        case 10:
            var fields = xrack_time_fields()
            guard xrack_read_time(pointer, &fields) == 0 else { throw XRackError.runtime() }
            self = .time(DateComponents(hour: Int(fields.hour), minute: Int(fields.minute), second: Int(fields.second)))
        case 0:
            throw XRackError(message: "Unsupported XRack value for the mobile SDK")
        default:
            throw XRackError.runtime()
        }
    }

    private static func collectionType(_ pointer: OpaquePointer) throws -> String {
        var name = xrack_bytes()
        guard xrack_collection_type(pointer, &name) == 0 else { throw XRackError.runtime() }
        return decodeBytes(name)
    }

    fileprivate func makeNative() throws -> OpaquePointer {
        let value: OpaquePointer?
        switch self {
        case .bool(let input): value = xrack_bool(input ? 1 : 0)
        case .int(let input): value = xrack_int(input)
        case .float(let input): value = xrack_float(input)
        case .string(let input): value = withBytes(input) { xrack_string($0) }
        case .length(let input): value = xrack_length(input.pixels)
        case .color(let input): value = xrack_color(input.rgba)
        case .date(let input):
            guard let year = input.year, let month = input.month, let day = input.day else {
                throw XRackError(message: "A date requires year, month and day.")
            }
            value = xrack_date(xrack_date_fields(year: Int64(year), month: Int64(month), day: Int64(day)))
        case .time(let input):
            guard let hour = input.hour, let minute = input.minute, (input.nanosecond ?? 0) == 0 else {
                throw XRackError(message: "A time requires hour, minute and whole seconds.")
            }
            value = xrack_time(xrack_time_fields(hour: Int64(hour), minute: Int64(minute), second: Int64(input.second ?? 0)))
        case .record(let type, let fields):
            let ordered = fields.sorted { $0.key < $1.key }
            value = try withNativeValues(ordered.map(\.value)) { input in
                withFieldNames(ordered.map(\.key)) { names in
                    withBytes(type) { xrack_record($0, names.baseAddress, input.baseAddress, input.count) }
                }
            }
        case .list(let type, let values):
            value = try withNativeValues(values) { input in
                withBytes(type) { xrack_list($0, input.baseAddress, input.count) }
            }
        }
        guard let value else { throw XRackError.runtime() }
        return value
    }
}

private final class NativeHandle {
    let pointer: OpaquePointer
    let release: @Sendable (OpaquePointer) -> Void

    init(_ pointer: OpaquePointer, release: @escaping @Sendable (OpaquePointer) -> Void) {
        self.pointer = pointer
        self.release = release
    }

    deinit {
        if Thread.isMainThread {
            release(pointer)
        } else {
            let address = UInt(bitPattern: pointer)
            let release = self.release
            DispatchQueue.main.async {
                if let pointer = OpaquePointer(bitPattern: address) { release(pointer) }
            }
        }
    }
}

/// Stores explicit UI snapshots in the application's Application Support directory.
public struct XRackStateStore: Sendable {
    private let directory = URL.applicationSupportDirectory

    public init() {}

    /// Read a snapshot for XRackComponent's restoring initializer.
    public func load(_ key: String) async throws -> Data? {
        try await Task.detached(priority: .utility) { () throws -> Data? in
            var state: OpaquePointer?
            let status = withBytes(directory.path) { path in
                withBytes(key) { name in xrack_state_store_load(path, name, &state) }
            }
            if status == 0 { return nil }
            guard status == 1, let state else { throw XRackError.runtime() }
            defer { xrack_state_data_drop(state) }
            var bytes = xrack_bytes()
            guard xrack_state_data_bytes(state, &bytes) == 0, let data = bytes.data else {
                throw XRackError.runtime()
            }
            return Data(bytes: data, count: bytes.size)
        }.value
    }

    /// Replace a snapshot atomically. Capture the component state on the main actor first.
    public func save(_ state: Data, for key: String) async throws {
        try await Task.detached(priority: .utility) {
            let status = withBytes(directory.path) { path in
                withBytes(key) { name in
                    state.withUnsafeBytes { data in
                        xrack_state_store_save(path, name, xrack_bytes(
                            data: data.bindMemory(to: CChar.self).baseAddress, size: data.count))
                    }
                }
            }
            guard status == 0 else { throw XRackError.runtime() }
        }.value
    }

    /// Delete the snapshot and report whether it existed.
    public func remove(_ key: String) async throws -> Bool {
        try await Task.detached(priority: .utility) {
            let status = withBytes(directory.path) { path in
                withBytes(key) { name in xrack_state_store_remove(path, name) }
            }
            guard status >= 0 else { throw XRackError.runtime() }
            return status == 1
        }.value
    }
}

/// An exported component loaded from resources built by XRackCompile.
@MainActor
public final class XRackComponent {
    private let native: NativeHandle
    private let views = NSHashTable<XRackView>.weakObjects()
    fileprivate var pointer: OpaquePointer { native.pointer }

    @MainActor
    private final class Callback {
        weak var owner: XRackComponent?
        let handler: (XRackComponent, [XRackValue]) throws -> XRackValue?

        init(_ owner: XRackComponent, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> XRackValue?) {
            self.owner = owner
            self.handler = handler
        }
    }

    public init(module: URL, interface: URL, exportedName: String, restoring: Data? = nil) throws {
        guard module.isFileURL && interface.isFileURL else {
            throw XRackError(message: "XRack expects compiled resources in the application bundle")
        }
        let description = try String(contentsOf: interface, encoding: .utf8)
        let component = withBytes(module.path) { path in
            withBytes(exportedName) { name in
                withBytes(description) { metadata in
                    guard let restoring else { return xrack_open(path, name, metadata) }
                    return restoring.withUnsafeBytes { data in
                        xrack_open_with_state(path, name, metadata, xrack_bytes(
                            data: data.bindMemory(to: CChar.self).baseAddress, size: data.count))
                    }
                }
            }
        }
        guard let component else { throw XRackError.runtime() }
        native = NativeHandle(component) { xrack_close($0) }
    }

    /// Override the interface language. Pass nil to use the app's system languages again.
    public func setLocale(_ locale: String?) throws {
        guard withBytes(locale ?? "", { xrack_component_set_ios_locale(pointer, $0) }) == 0 else {
            throw XRackError.runtime()
        }
        for view in views.allObjects { view.requestFrame() }
    }

    /// Save the named public writable properties for a new component or scene.
    public func saveState(_ properties: [String]) throws -> Data {
        guard let value = withFieldNames(properties, {
            xrack_component_save_state(pointer, $0.baseAddress, $0.count)
        }) else { throw XRackError.runtime() }
        defer { xrack_value_drop(value) }
        var bytes = xrack_bytes()
        guard xrack_read_string(value, &bytes) == 0, let data = bytes.data else {
            throw XRackError.runtime()
        }
        return Data(bytes: data, count: bytes.size)
    }

    public func value(_ property: String) throws -> XRackValue {
        guard let value = withBytes(property, { xrack_get(pointer, $0) }) else {
            throw XRackError.runtime()
        }
        defer { xrack_value_drop(value) }
        return try XRackValue(value)
    }

    public func int(_ property: String) throws -> Int64 {
        guard case .int(let result) = try value(property) else {
            throw XRackError(message: "XRack property \(property) is not an int")
        }
        return result
    }

    public func set(_ property: String, to input: XRackValue) throws {
        let value = try input.makeNative()
        defer { xrack_value_drop(value) }
        guard withBytes(property, { xrack_set(pointer, $0, value) }) == 0 else {
            throw XRackError.runtime()
        }
        requestFrames()
    }

    public func setInt(_ property: String, to number: Int64) throws { try set(property, to: .int(number)) }

    /// Invoke a declared callback with typed arguments on the main thread.
    public func invoke(_ name: String, _ arguments: [XRackValue] = []) throws -> XRackValue? {
        var result: OpaquePointer?
        defer {
            xrack_value_drop(result)
            requestFrames()
        }
        let status = try withNativeValues(arguments) { inputs in
            withBytes(name) { xrack_invoke(pointer, $0, inputs.baseAddress, inputs.count, &result) }
        }
        guard status == 0 else { throw XRackError.runtime() }
        return try result.map(XRackValue.init)
    }

    /// Replace a callback's handler. Its context is retained until replaced or the component is released.
    public func on(_ name: String, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> XRackValue?) throws {
        let context = Unmanaged.passRetained(Callback(self, handler)).toOpaque()
        let status = withBytes(name) {
            xrack_on(pointer, $0, { context, arguments, count, output in
                MainActor.assumeIsolated {
                    guard let context, let output else { return -1 }
                    let callback = Unmanaged<Callback>.fromOpaque(context).takeUnretainedValue()
                    guard let owner = callback.owner else { return -1 }
                    do {
                        let inputs = try UnsafeBufferPointer(start: arguments, count: count).map { pointer in
                            guard let pointer else { throw XRackError(message: "Missing XRack callback argument") }
                            return try XRackValue(pointer)
                        }
                        output.pointee = try callback.handler(owner, inputs)?.makeNative()
                        return 0
                    } catch {
                        withBytes(error.localizedDescription) { xrack_set_error($0) }
                        return -1
                    }
                }
            }, context, { context in
                if let context { Unmanaged<Callback>.fromOpaque(context).release() }
            })
        }
        guard status == 0 else { throw XRackError.runtime() }
        requestFrames()
    }

    public func recordModel(_ property: String) throws -> XRackRecordModel {
        let model = XRackRecordModel(self, property: property)
        _ = try model.count()
        return model
    }

    fileprivate func requestFrames() {
        for view in views.allObjects { view.requestFrame() }
    }

    fileprivate func attach(_ view: XRackView) { views.add(view) }
    fileprivate func detach(_ view: XRackView) { views.remove(view) }
}

/// Mutable access to the record list currently bound to an XRack property.
@MainActor
public final class XRackRecordModel {
    private let component: XRackComponent
    private let property: String

    fileprivate init(_ component: XRackComponent, property: String) {
        self.component = component
        self.property = property
    }

    public func count() throws -> Int {
        var count = 0
        guard withBytes(property, { xrack_record_model_length(component.pointer, $0, &count) }) == 0 else {
            throw XRackError.runtime()
        }
        return count
    }

    public func row(at index: Int) throws -> XRackValue {
        guard index >= 0 else { throw XRackError(message: "Negative XRack row index") }
        guard let row = withBytes(property, { xrack_record_model_row(component.pointer, $0, index) }) else {
            throw XRackError.runtime()
        }
        defer { xrack_value_drop(row) }
        return try XRackValue(row)
    }

    public func key(at index: Int) throws -> XRackRowKey {
        guard index >= 0 else { throw XRackError(message: "Negative XRack row index") }
        var key = xrack_model_row_key()
        guard withBytes(property, { xrack_record_model_key(component.pointer, $0, index, &key) }) == 0 else {
            throw XRackError.runtime()
        }
        return XRackRowKey(key)
    }

    public func index(of key: XRackRowKey) throws -> Int? {
        var index = 0
        let result = withBytes(property) {
            xrack_record_model_index_of_key(component.pointer, $0, key.native, &index)
        }
        guard result >= 0 else { throw XRackError.runtime() }
        return result == 1 ? index : nil
    }

    public func append(_ row: XRackValue) throws { try insert(row, at: count()) }
    public func insert(_ row: XRackValue, at index: Int) throws { try edit(0, index, row: row) }
    public func replace(at index: Int, with row: XRackValue) throws { try edit(1, index, row: row) }
    public func remove(at index: Int) throws { try edit(2, index) }
    public func move(from: Int, to: Int) throws { try edit(3, from, destination: to) }

    private func edit(_ operation: UInt32, _ index: Int, destination: Int = 0, row: XRackValue? = nil) throws {
        guard index >= 0, destination >= 0 else { throw XRackError(message: "Negative XRack row index") }
        let row = try row?.makeNative()
        defer { xrack_value_drop(row) }
        let status = withBytes(property) {
            xrack_record_model_edit(component.pointer, $0, operation, index, destination, row)
        }
        guard status == 0 else { throw XRackError.runtime() }
        component.requestFrames()
    }
}

private enum HardwarePressPhase {
    case began
    case ended
    case cancelled
}

@MainActor
private func hardwareKeyName(_ key: UIKey) -> String? {
    switch key.keyCode {
    case .keyboardLeftArrow: "ArrowLeft"
    case .keyboardRightArrow: "ArrowRight"
    case .keyboardUpArrow: "ArrowUp"
    case .keyboardDownArrow: "ArrowDown"
    case .keyboardReturnOrEnter, .keyboardReturn, .keypadEnter: "Enter"
    case .keyboardSpacebar: " "
    case .keyboardTab: "Tab"
    case .keyboardEscape: "Escape"
    case .keyboardDeleteOrBackspace: "Backspace"
    case .keyboardDeleteForward: "Delete"
    case .keyboardHome: "Home"
    case .keyboardEnd: "End"
    case .keyboardPageUp: "PageUp"
    case .keyboardPageDown: "PageDown"
    case .keyboardInsert: "Insert"
    case .keyboardApplication: "ContextMenu"
    case .keyboardLeftShift, .keyboardRightShift: "Shift"
    case .keyboardLeftControl, .keyboardRightControl: "Control"
    case .keyboardLeftAlt, .keyboardRightAlt: "Alt"
    case .keyboardLeftGUI, .keyboardRightGUI: "Meta"
    default:
        if (UIKeyboardHIDUsage.keyboardF1.rawValue...UIKeyboardHIDUsage.keyboardF12.rawValue).contains(key.keyCode.rawValue) {
            "F\(key.keyCode.rawValue - UIKeyboardHIDUsage.keyboardF1.rawValue + 1)"
        } else {
            printableHardwareText(key.charactersIgnoringModifiers)
        }
    }
}

private func printableHardwareText(_ value: String) -> String? {
    guard !value.isEmpty,
          value.unicodeScalars.allSatisfy({ $0.properties.generalCategory != .control &&
            $0.properties.generalCategory != .privateUse }) else { return nil }
    return value
}

/// System touch feedback associated with a user interaction.
public enum XRackHapticFeedback: UInt32 {
    case selection = 0, lightImpact, mediumImpact, heavyImpact, success, warning, error
}

/// A native WebKit overlay anchored to an XRack layout rectangle.
@MainActor
public final class XRackAnchoredWebView {
    private weak var owner: XRackView?
    private var native: NativeHandle?

    public private(set) var isVisible = false
    public private(set) var lastError: XRackError?

    fileprivate init(owner: XRackView, anchor: String, url: URL, enableMessages: Bool) throws {
        guard let pointer = withBytes(anchor, { anchor in
            withBytes(url.absoluteString) { xrack_ios_web_view_new(anchor, $0, enableMessages ? 1 : 0) }
        }) else { throw XRackError.runtime() }
        self.owner = owner
        native = NativeHandle(pointer) { xrack_ios_web_view_drop($0) }
    }

    public func navigate(_ url: URL) throws {
        let pointer = try requirePointer()
        guard withBytes(url.absoluteString, { xrack_ios_web_view_navigate(pointer, $0) }) == 0 else {
            throw XRackError.runtime()
        }
        lastError = nil
        owner?.requestFrame()
    }

    /// Dispatch to a page still at the origin of the initial URL.
    public func postMessage(_ text: String) throws {
        let pointer = try requirePointer()
        guard withBytes(text, { xrack_ios_web_view_post_message(pointer, $0) }) == 0 else {
            throw XRackError.runtime()
        }
    }

    public func takeMessage() throws -> String? {
        let pointer = try requirePointer()
        guard let result = xrack_ios_web_view_take_message(pointer) else { return nil }
        defer { xrack_value_drop(result) }
        guard case .string(let message) = try XRackValue(result) else { return nil }
        return message
    }

    public func close() {
        owner?.removeWebView(self)
        owner = nil
        native = nil
        isVisible = false
    }

    fileprivate func synchronize(view: OpaquePointer, parent: XRackView) {
        guard let native, lastError == nil else { return }
        let result = xrack_ios_web_view_sync(native.pointer, view, Unmanaged.passUnretained(parent).toOpaque())
        if result < 0 {
            lastError = XRackError.runtime()
            suspend()
        } else {
            isVisible = result == 1
        }
    }

    fileprivate func suspend() {
        if let native { _ = xrack_ios_web_view_suspend(native.pointer) }
        isVisible = false
    }

    private func requirePointer() throws -> OpaquePointer {
        guard let native else { throw XRackError(message: "The XRack WebView is closed.") }
        return native.pointer
    }
}

/// A named XRack region that offers prepared file copies to UIKit drag targets.
@MainActor
public final class XRackAnchoredFileDrag {
    private weak var owner: XRackView?
    private let anchor: String
    private var native: NativeHandle?
    public private(set) var isVisible = false

    fileprivate init(owner: XRackView, anchor: String, documents: XRackOpenedDocuments) throws {
        guard let pointer = xrack_ios_file_drag_new(Unmanaged.passUnretained(owner).toOpaque(), documents.native) else {
            throw XRackError.runtime()
        }
        self.owner = owner
        self.anchor = anchor
        native = NativeHandle(pointer) { xrack_ios_file_drag_drop($0) }
    }

    public func close() {
        owner?.removeFileDrag(self)
        owner = nil
        native = nil
        isVisible = false
    }

    fileprivate func synchronize(view: OpaquePointer) {
        guard let native else { return }
        let result = withBytes(anchor) { xrack_ios_file_drag_sync(native.pointer, view, $0) }
        if result < 0 { suspend() } else { isVisible = result == 1 }
    }

    fileprivate func suspend() {
        if let native { _ = xrack_ios_file_drag_suspend(native.pointer) }
        isVisible = false
    }
}

/// A UIKit scroll view that lets an embedded XRack viewport scroll before its parent.
@MainActor
public final class XRackScrollView: UIScrollView {
    private weak var touchOwner: XRackView?
    private weak var awaitingFlingChild: XRackView?
    private weak var deceleratingChild: XRackView?
    private var childDeceleration: ChildDeceleration?
    private var childDisplayLink: CADisplayLink?
    private lazy var scrollTarget = ScrollTarget(self)

    private struct ChildDeceleration {
        var velocity: CGPoint
        var expectedOffset: CGPoint
        var lastFrame: CFTimeInterval
        let decayPerSecond: Double
    }

    @MainActor
    private final class ScrollTarget: NSObject, UIGestureRecognizerDelegate {
        weak var scroll: XRackScrollView?

        init(_ scroll: XRackScrollView) { self.scroll = scroll }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            scroll?.awaitingFlingChild?.cancelParentFling()
            scroll?.stopChildDeceleration()
            return false
        }

        @objc func advance(_ link: CADisplayLink) {
            guard let scroll else {
                link.invalidate()
                return
            }
            scroll.advanceChildDeceleration(link)
        }
    }

    public override init(frame: CGRect) {
        super.init(frame: frame)
        configureTouchDelivery()
    }

    public required init?(coder: NSCoder) {
        super.init(coder: coder)
        configureTouchDelivery()
    }

    private func configureTouchDelivery() {
        delaysContentTouches = false
        let observer = UITapGestureRecognizer()
        observer.delegate = scrollTarget
        observer.cancelsTouchesInView = false
        addGestureRecognizer(observer)
    }

    public override var isDecelerating: Bool { childDeceleration != nil || super.isDecelerating }

    public override func stopScrollingAndZooming() {
        awaitingFlingChild?.cancelParentFling()
        stopChildDeceleration()
        super.stopScrollingAndZooming()
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            awaitingFlingChild?.cancelParentFling()
            stopChildDeceleration()
        }
    }

    public override func touchesShouldCancel(in view: UIView) -> Bool {
        if let owner = touchOwner, owner.isDescendant(of: self),
           (owner === view || owner.isDescendant(of: view) || view.isDescendant(of: owner)) {
            return false
        }
        return super.touchesShouldCancel(in: view)
    }

    @discardableResult
    fileprivate func keepTouches(in view: XRackView) -> Bool {
        if let owner = touchOwner, owner !== view, owner.isDescendant(of: self) { return false }
        touchOwner = view
        return true
    }

    fileprivate func releaseTouches(in view: XRackView) {
        if touchOwner === view { touchOwner = nil }
    }

    fileprivate func awaitChildFling(_ view: XRackView) { awaitingFlingChild = view }

    fileprivate func finishWaitingForFling(_ view: XRackView) {
        if awaitingFlingChild === view { awaitingFlingChild = nil }
    }

    private func acceptsMotion(from view: XRackView) -> Bool {
        isScrollEnabled && (touchOwner === view || awaitingFlingChild === view)
            && view.isDescendant(of: self)
    }

    private var offsetLimits: (minimum: CGPoint, maximum: CGPoint) {
        let insets = adjustedContentInset
        let minimum = CGPoint(x: -insets.left, y: -insets.top)
        return (minimum, CGPoint(
            x: max(minimum.x, contentSize.width - bounds.width + insets.right),
            y: max(minimum.y, contentSize.height - bounds.height + insets.bottom)))
    }

    fileprivate func scrollAxes(for child: XRackView) -> UInt32 {
        guard isScrollEnabled else { return 0 }
        let (minimum, maximum) = offsetLimits
        let origin = convert(CGPoint.zero, from: child)
        let x = convert(CGPoint(x: 1, y: 0), from: child)
        let y = convert(CGPoint(x: 0, y: 1), from: child)
        guard abs(x.y - origin.y) < 0.001, abs(y.x - origin.x) < 0.001 else { return 0 }
        return (maximum.x > minimum.x && abs(x.x - origin.x) > 0.001 ? 1 : 0)
            | (maximum.y > minimum.y && abs(y.y - origin.y) > 0.001 ? 2 : 0)
    }

    fileprivate func scrollFromChild(_ view: XRackView, by delta: CGPoint) {
        guard acceptsMotion(from: view),
              delta.x.isFinite, delta.y.isFinite, delta != .zero else { return }
        let next = offsetBy(scrollVector(delta, from: view), from: contentOffset)
        if next != contentOffset { contentOffset = next }
    }

    fileprivate func flingFromChild(_ view: XRackView, velocity: CGPoint) {
        guard acceptsMotion(from: view),
              !UIAccessibility.isReduceMotionEnabled else { return }
        let speed = scrollVector(velocity, from: view)
        let rate = Double(decelerationRate.rawValue)
        guard speed.x.isFinite, speed.y.isFinite, speed != .zero, 0 < rate, rate < 1,
              offsetBy(speed, from: contentOffset) != contentOffset else { return }
        if deceleratingChild === view, var motion = childDeceleration {
            if speed.x != 0 {
                motion.velocity.x = speed.x
                motion.expectedOffset.x = contentOffset.x
            }
            if speed.y != 0 {
                motion.velocity.y = speed.y
                motion.expectedOffset.y = contentOffset.y
            }
            childDeceleration = motion
            return
        }
        stopChildDeceleration()
        deceleratingChild = view
        childDeceleration = ChildDeceleration(velocity: speed, expectedOffset: contentOffset,
                                             lastFrame: CACurrentMediaTime(), decayPerSecond: 1000 * log(rate))
        let link = CADisplayLink(target: scrollTarget, selector: #selector(ScrollTarget.advance(_:)))
        childDisplayLink = link
        link.add(to: .main, forMode: .common)
        delegate?.scrollViewWillBeginDecelerating?(self)
    }

    private func scrollVector(_ delta: CGPoint, from view: XRackView) -> CGPoint {
        let origin = convert(CGPoint.zero, from: view)
        let shifted = convert(delta, from: view)
        return CGPoint(x: shifted.x - origin.x, y: shifted.y - origin.y)
    }

    private func offsetBy(_ delta: CGPoint, from offset: CGPoint) -> CGPoint {
        let (minimum, maximum) = offsetLimits
        var next = offset
        if delta.x != 0 {
            next.x = min(maximum.x, max(minimum.x, next.x + delta.x))
        }
        if delta.y != 0 {
            next.y = min(maximum.y, max(minimum.y, next.y + delta.y))
        }
        return next
    }

    private func advanceChildDeceleration(_ link: CADisplayLink) {
        guard childDisplayLink === link, var motion = childDeceleration,
              let child = deceleratingChild, child.isDescendant(of: self), isScrollEnabled,
              let window, (window.windowScene?.activationState ?? .foregroundActive) == .foregroundActive else {
            stopChildDeceleration()
            return
        }
        // UIKit rounds contentOffset to display pixels. Retain the unrounded
        // position so subpixel motion accumulates across display frames.
        let pixel = 1 / window.screen.scale
        guard abs(contentOffset.x - motion.expectedOffset.x) <= pixel,
              abs(contentOffset.y - motion.expectedOffset.y) <= pixel else {
            stopChildDeceleration()
            return
        }
        let elapsed = link.targetTimestamp - motion.lastFrame
        if elapsed <= 0 { return }
        guard elapsed < 0.25 else {
            stopChildDeceleration()
            return
        }

        // UIKit expresses the rate as a multiplier per millisecond. Integrate
        // the decaying velocity over the actual time since the last frame.
        let exponent = elapsed * motion.decayPerSecond
        let factor = CGFloat(expm1(exponent) / motion.decayPerSecond)
        let delta = CGPoint(x: motion.velocity.x * factor, y: motion.velocity.y * factor)
        let next = offsetBy(delta, from: motion.expectedOffset)
        let decay = CGFloat(exp(exponent))
        let limits = offsetLimits
        let xStopped = delta.x > 0 ? next.x >= limits.maximum.x : next.x <= limits.minimum.x
        let yStopped = delta.y > 0 ? next.y >= limits.maximum.y : next.y <= limits.minimum.y
        motion.velocity.x = xStopped ? 0 : motion.velocity.x * decay
        motion.velocity.y = yStopped ? 0 : motion.velocity.y * decay
        motion.lastFrame = link.targetTimestamp
        motion.expectedOffset = next
        childDeceleration = motion
        if next != contentOffset { contentOffset = next }
        if childDisplayLink === link && abs(motion.velocity.x) < 5 && abs(motion.velocity.y) < 5 {
            stopChildDeceleration()
        }
    }

    private func stopChildDeceleration() {
        guard childDeceleration != nil else { return }
        childDisplayLink?.invalidate()
        childDisplayLink = nil
        childDeceleration = nil
        deceleratingChild = nil
        delegate?.scrollViewDidEndDecelerating?(self)
    }
}

/// A UIKit view that presents XRack directly to a Metal drawable.
@MainActor
public final class XRackView: UIView {
    public override class var layerClass: AnyClass { CAMetalLayer.self }

    public private(set) var component: XRackComponent
    public private(set) var lastRenderError: XRackError?
    /// Cap automatic animation refreshes. Zero uses the display cadence.
    public var animationFrameRate: UInt16 = 0 {
        didSet {
            if oldValue != animationFrameRate { scheduleFrame(after: 0) }
        }
    }

    /// Drawables submitted for the current component. Display callbacks can run between submissions.
    public private(set) var submittedFrameCount: Int64 = 0
    public var onFirstFrame: (() -> Void)?
    public var onRenderError: ((XRackError) -> Void)?
    /// Report the component's preferred dimensions during native layout.
    public var sizeToContent = false {
        didSet {
            guard oldValue != sizeToContent else { return }
            contentMeasurements.removeAll()
            invalidateIntrinsicContentSize()
        }
    }

    private var native: NativeHandle?
    private var displayLink: CADisplayLink?
    private var frameWake: DispatchWorkItem?
    private var frameDeadline: DispatchTime?
    private var forceNextPresentation = true
    private struct ContentMeasurement {
        let bounds: CGSize
        var size: CGSize
    }
    private var contentMeasurements: [ContentMeasurement] = []

    @MainActor private final class DisplayTarget: NSObject {
        weak var view: XRackView?

        init(view: XRackView) { self.view = view }

        @objc func refresh(_ link: CADisplayLink) {
            guard let view else {
                link.invalidate()
                return
            }
            view.displayRefresh(link)
        }
    }
    private var webViews: [XRackAnchoredWebView] = []
    private var fileDrags: [XRackAnchoredFileDrag] = []
    private var fileDragGeneration: UInt64 = 0
    private var attached = false
    private var presented = false
    private let screenAwake = XRackScreenAwakeState()
    private var screenPrivacy: NativeHandle?
    private var awakeHostActive = false
    private var heldHardwareKeys: [UIKeyboardHIDUsage: Bool] = [:]

    private struct Extent: Equatable {
        let width: UInt32
        let height: UInt32
        let scale: Float
    }
    private var configured: Extent?
    private var appearanceDirty = true
    private let accessibilityHost = AccessibilityHost(frame: .zero)
    private let textMenuHost = UIView(frame: .zero)
    private let editor = XRackTextResponder()
    private lazy var editMenu = UIEditMenuInteraction(delegate: self)
    private var selectionToolbar: UIVisualEffectView?
    private static let editCommands = ["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"]
    private static let copyCommandMask: UInt32 = 1 << 3
    private var textMenu: xrack_text_menu?
    private var menuVisible = false
    private var keyboardBounds: CGRect?
    private weak var keyboardScreen: UIScreen?
    private let keyboardGuideHost = UIView(frame: .zero)
    private let keyboardGuideProbe = UIView(frame: .zero)
    private var keyboardTransitionEnd: CFTimeInterval?
    private var edgeBack: EdgeBack?
    private weak var scrollParent: XRackScrollView?
    private var scrollTouches = Set<UInt64>()

    private struct ParentScrollContact {
        let id: UInt64
        let originInWindow: CGPoint
        var sharing = true
    }
    private var parentScrollContact: ParentScrollContact?
    private weak var flingParent: XRackScrollView?
    private var flingContact: UInt64?

    /// Enable leading-edge Back for the XRack page stack in this view.
    /// UIKit can handle its own navigation gesture when XRack is at its root.
    public var edgeBackEnabled: Bool {
        get { edgeBack != nil }
        set {
            guard newValue != edgeBackEnabled else { return }
            if newValue {
                let edge = EdgeBack(self)
                addGestureRecognizer(edge.recognizer)
                edgeBack = edge
            } else if let edgeBack {
                edgeBack.cancel()
                removeGestureRecognizer(edgeBack.recognizer)
                self.edgeBack = nil
            }
        }
    }

    @MainActor
    private final class EdgeBack: NSObject, UIGestureRecognizerDelegate {
        private weak var view: XRackView?
        private var direction: Int32 = 0
        private var active = false

        lazy var recognizer: UIPanGestureRecognizer = {
            let pan = UIPanGestureRecognizer(target: self, action: #selector(changed(_:)))
            pan.delegate = self
            pan.maximumNumberOfTouches = 1
            pan.cancelsTouchesInView = true
            pan.isEnabled = false
            return pan
        }()

        init(_ view: XRackView) { self.view = view }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            guard touch.type == .direct, let view, view.acceptsWindowInput,
                  view.attached, let native = view.native else { return false }
            let edge = xrack_view_edge_back_direction(native.pointer)
            guard edge != 0 else { return false }
            let x = touch.location(in: view).x
            let distance = edge == 1 ? x - view.bounds.minX : view.bounds.maxX - x
            guard (0...20).contains(distance) else { return false }
            direction = edge
            return true
        }

        func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            guard let view, let native = view.native, view.acceptsWindowInput, view.attached,
                  direction != 0, xrack_view_edge_back_direction(native.pointer) == direction else { return false }
            var movement = recognizer.velocity(in: view)
            if movement == .zero { movement = recognizer.translation(in: view) }
            guard towardContent(movement.x) > abs(movement.y) else { return false }
            active = xrack_view_begin_edge_back(native.pointer) == 1
            return active
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer) -> Bool {
            // UIKit decides whether to pop once the XRack recognizer declines the gesture.
            var responder: UIResponder? = view
            while let current = responder {
                if let controller = current as? UIViewController,
                   let navigation = (controller as? UINavigationController) ?? controller.navigationController {
                    return otherGestureRecognizer === navigation.interactivePopGestureRecognizer
                }
                responder = current.next
            }
            return false
        }

        @objc private func changed(_ gesture: UIPanGestureRecognizer) {
            guard active, let view, let native = view.native else { return }
            let travel = gesture.translation(in: view)
            let forward = towardContent(travel.x)
            switch gesture.state {
            case .began, .changed:
                let displacement = direction == 1 ? max(forward, 0) : -max(forward, 0)
                if xrack_view_update_edge_back(native.pointer, Float(displacement)) == 1 {
                    view.requestFrame()
                }
            case .ended:
                finish(commit: forward >= 64 && forward >= 1.25 * abs(travel.y))
            case .cancelled, .failed:
                finish(commit: false)
            default:
                break
            }
        }

        func cancel() {
            finish(commit: false)
            recognizer.isEnabled = false
        }

        func synchronize() {
            guard let view, view.acceptsWindowInput, view.attached, let native = view.native else {
                cancel()
                return
            }
            let next = xrack_view_edge_back_direction(native.pointer)
            if next == 0 {
                cancel()
                return
            }
            if active && direction != next { cancel() }
            if !recognizer.isEnabled { recognizer.isEnabled = true }
        }

        private func finish(commit: Bool) {
            let wasActive = active
            active = false
            direction = 0
            if wasActive, let view, let native = view.native {
                _ = xrack_view_end_edge_back(native.pointer, commit ? 1 : 0)
                view.requestFrame()
            }
        }

        private func towardContent(_ x: CGFloat) -> CGFloat { direction == 1 ? x : -x }
    }

    @MainActor
    private final class AccessibilityHost: UIView {
        weak var owner: XRackView?

        override func accessibilityPerformEscape() -> Bool {
            owner?.handleBack() == true || super.accessibilityPerformEscape()
        }
    }

    @MainActor
    private final class HostFrameWake {
        weak var view: XRackView?
        init(_ view: XRackView) { self.view = view }
    }

    public init(component: XRackComponent) {
        self.component = component
        super.init(frame: .zero)
        isMultipleTouchEnabled = true
        accessibilityHost.owner = self
        accessibilityHost.isUserInteractionEnabled = false
        addSubview(accessibilityHost)
        addSubview(editor)
        // Keep the keyboard's constraints inside a fixed-frame child so they
        // cannot participate in the host's sizing of the XRack view.
        keyboardGuideHost.isUserInteractionEnabled = false
        keyboardGuideHost.accessibilityElementsHidden = true
        addSubview(keyboardGuideHost)
        let guide = keyboardGuideHost.keyboardLayoutGuide
        guide.followsUndockedKeyboard = true
        guide.usesBottomSafeArea = false
        keyboardGuideProbe.translatesAutoresizingMaskIntoConstraints = false
        keyboardGuideProbe.isUserInteractionEnabled = false
        keyboardGuideProbe.accessibilityElementsHidden = true
        keyboardGuideHost.addSubview(keyboardGuideProbe)
        NSLayoutConstraint.activate([
            keyboardGuideProbe.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
            keyboardGuideProbe.topAnchor.constraint(equalTo: guide.topAnchor),
            keyboardGuideProbe.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
            keyboardGuideProbe.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
        ])
        // Keep UIKit's menu gestures off the view that receives selection-handle touches.
        textMenuHost.isUserInteractionEnabled = false
        textMenuHost.accessibilityElementsHidden = true
        addSubview(textMenuHost)
        textMenuHost.addInteraction(editMenu)
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(editingHold(_:)))
        hold.cancelsTouchesInView = false
        addGestureRecognizer(hold)
        editor.onEdit = { [weak self] in self?.editText($0, value: $1, selection: $2, marked: $3) }
        editor.onAction = { [weak self] session, action in self?.applyEditorAction(session, action: action) }
        editor.onHardwarePress = { [weak self] press, phase in self?.routeHardwarePress(press, phase) == true }
        for notification in [UIScene.didActivateNotification, UIApplication.didBecomeActiveNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(hostDidActivate(_:)),
                name: notification, object: nil)
        }
        for notification in [UIScene.willDeactivateNotification, UIApplication.willResignActiveNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(hostWillDeactivate(_:)),
                name: notification, object: nil)
        }
        for notification in [UIScene.willEnterForegroundNotification, UIApplication.willEnterForegroundNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(hostWillEnterForeground(_:)),
                name: notification, object: nil)
        }
        for notification in [UIScene.didEnterBackgroundNotification, UIScene.didDisconnectNotification, UIApplication.didEnterBackgroundNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(hostDidEnterBackground(_:)),
                name: notification, object: nil)
        }
        for notification in [UIApplication.didReceiveMemoryWarningNotification, UIApplication.didEnterBackgroundNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(trimRenderCaches),
                name: notification, object: nil)
        }
        NotificationCenter.default.addObserver(self, selector: #selector(hostWindowDidBecomeKey(_:)),
            name: UIWindow.didBecomeKeyNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(hostWindowDidResignKey(_:)),
            name: UIWindow.didResignKeyNotification, object: nil)
        for notification in [UIResponder.keyboardWillChangeFrameNotification,
                             UIResponder.keyboardDidChangeFrameNotification,
                             UIResponder.keyboardDidHideNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(keyboardFrameChanged(_:)),
                name: notification, object: nil)
        }
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitAccessibilityContrast.self,
                                 UITraitLayoutDirection.self, UITraitPreferredContentSizeCategory.self]) {
            (view: XRackView, _) in view.appearanceChanged()
        }
        for notification in [UIAccessibility.boldTextStatusDidChangeNotification,
                             UIAccessibility.reduceMotionStatusDidChangeNotification,
                             UIAccessibility.onOffSwitchLabelsDidChangeNotification,
                             UIAccessibility.buttonShapesEnabledStatusDidChangeNotification,
                             UIAccessibility.differentiateWithoutColorDidChangeNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(appearanceChanged),
                name: notification, object: nil)
        }
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { nil }

    public func setComponent(_ component: XRackComponent) {
        if self.component === component { return }
        for view in webViews { view.close() }
        invalidateFileDrags()
        self.component.detach(self)
        detach()
        self.component = component
        contentMeasurements.removeAll()
        if sizeToContent { invalidateIntrinsicContentSize() }
        native = nil
        configured = nil
        appearanceDirty = true
        presented = false
        submittedFrameCount = 0
        if window != nil { component.attach(self) }
        awakeHostActive = isHostActive
        updateScreenAwake()
        requestFrame()
    }

    public override var intrinsicContentSize: CGSize {
        guard sizeToContent else { return super.intrinsicContentSize }
        return contentSize(fitting: CGSize(width: -1, height: -1)) ?? super.intrinsicContentSize
    }

    public override func sizeThatFits(_ size: CGSize) -> CGSize {
        guard sizeToContent else { return super.sizeThatFits(size) }
        return contentSize(fitting: size) ?? super.sizeThatFits(size)
    }

    fileprivate func contentSize(fitting bounds: CGSize) -> CGSize? {
        func bound(_ value: CGFloat) -> CGFloat { value.isFinite && value >= 0 ? value : -1 }
        let bounds = CGSize(width: bound(bounds.width), height: bound(bounds.height))
        guard let size = measureContent(bounds) else { return nil }
        contentMeasurements.removeAll { $0.bounds == bounds }
        contentMeasurements.append(ContentMeasurement(bounds: bounds, size: size))
        if contentMeasurements.count > 4 { contentMeasurements.removeFirst() }
        return size
    }

    private func measureContent(_ bounds: CGSize) -> CGSize? {
        let ratio = UIFontMetrics.default.scaledValue(for: 16, compatibleWith: traitCollection) / 16
        var width: Float = 0, height: Float = 0
        guard xrack_component_measure_content(
            component.pointer, Float(bounds.width), Float(bounds.height), 0, Float(ratio),
            UIAccessibility.isBoldTextEnabled ? 1 : 0, &width, &height
        ) == 0 else { return nil }
        return CGSize(width: CGFloat(width), height: CGFloat(height))
    }

    private func refreshContentMeasurements() {
        var changed = false
        for index in contentMeasurements.indices {
            if let size = measureContent(contentMeasurements[index].bounds), size != contentMeasurements[index].size {
                contentMeasurements[index].size = size
                changed = true
            }
        }
        if changed { invalidateIntrinsicContentSize() }
    }

    /// Whether the prepared XRack page would consume Back, including a guarded page leave.
    public var canHandleBack: Bool {
        guard acceptsWindowInput, attached, let native else { return false }
        return xrack_view_can_handle_back(native.pointer) == 1
    }

    /// Dispatch one Back action. A false result lets the native navigation controller continue.
    @discardableResult
    public func handleBack() -> Bool {
        guard acceptsWindowInput, attached, let native else { return false }
        let handled = xrack_view_handle_back(native.pointer) == 1
        if handled { requestFrame() }
        return handled
    }

    public override func accessibilityPerformEscape() -> Bool {
        handleBack() || super.accessibilityPerformEscape()
    }

    /// Request system touch feedback from this focused XRack view.
    @discardableResult
    public func performHapticFeedback(_ feedback: XRackHapticFeedback) -> Bool {
        guard acceptsWindowInput, attached else { return false }
        return xrack_ios_haptic_feedback(Unmanaged.passUnretained(self).toOpaque(), feedback.rawValue) == 1
    }

    /// Mount a webpage over a named, visible rectangle in the prepared XRack layout.
    public func attachWebView(anchor: String, url: URL, enableMessages: Bool = false) throws -> XRackAnchoredWebView {
        let web = try XRackAnchoredWebView(owner: self, anchor: anchor, url: url, enableMessages: enableMessages)
        webViews.append(web)
        requestFrame()
        return web
    }

    fileprivate func removeWebView(_ web: XRackAnchoredWebView) { webViews.removeAll { $0 === web } }

    /// Prepare a batch and make a named region initiate UIKit file drags.
    public func attachFileDrag(anchor: String, files: [URL], maxTotalBytes: UInt64 = 64 * 1024 * 1024) async throws -> XRackAnchoredFileDrag {
        guard !anchor.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              (1...32).contains(files.count), maxTotalBytes > 0, files.allSatisfy(\.isFileURL) else {
            throw XRackError(message: "A file drag needs a named region, one to 32 file URLs, and a positive byte limit.")
        }
        let generation = fileDragGeneration
        let documents = try await XRackOpenedDocuments.copy(from: files, maxTotalBytes: maxTotalBytes)
        guard fileDragGeneration == generation else {
            throw XRackError(message: "The XRack view changed while preparing the file drag.")
        }
        let drag = try XRackAnchoredFileDrag(owner: self, anchor: anchor, documents: documents)
        fileDrags.append(drag)
        requestFrame()
        return drag
    }

    fileprivate func removeFileDrag(_ source: XRackAnchoredFileDrag) { fileDrags.removeAll { $0 === source } }

    fileprivate func invalidateFileDrags() {
        fileDragGeneration &+= 1
        for source in fileDrags { source.close() }
    }

    /// Keep the screen awake while this view is visible. Retain the request until the work ends.
    public func keepScreenAwake() -> XRackScreenAwakeRequest { screenAwake.begin() }

    /// Cover this view when its UIKit scene becomes inactive or reports active screen capture.
    public func setScreenPrivacyEnabled(_ enabled: Bool) throws {
        guard enabled else {
            screenPrivacy = nil
            return
        }
        guard screenPrivacy == nil else { return }
        guard let privacy = xrack_ios_privacy_create(Unmanaged.passUnretained(self).toOpaque()) else {
            throw XRackError.runtime()
        }
        screenPrivacy = NativeHandle(privacy) { xrack_ios_privacy_drop($0) }
    }

    public override var isHidden: Bool {
        didSet {
            guard isHidden != oldValue else { return }
            updateScreenAwake()
            if isHidden {
                pauseDrawing()
                for web in webViews { web.suspend() }
                for source in fileDrags { source.suspend() }
            } else {
                requestFrame()
            }
        }
    }

    private func updateScreenAwake() {
        guard awakeHostActive, window != nil, !bounds.isEmpty else {
            screenAwake.setEligible(false)
            return
        }
        var ancestor: UIView? = self
        while let view = ancestor {
            if view.isHidden {
                screenAwake.setEligible(false)
                return
            }
            ancestor = view.superview
        }
        screenAwake.setEligible(true)
    }

    /// Request a frame after the host changes the component's properties.
    public func requestFrame() {
        forceNextPresentation = true
        scheduleFrame(after: 0)
    }

    @objc private func trimRenderCaches() {
        if let native { _ = xrack_view_trim_render_caches(native.pointer) }
    }


    public override func didMoveToWindow() {
        super.didMoveToWindow()
        pauseDrawing()
        if let screenPrivacy { xrack_ios_privacy_refresh(screenPrivacy.pointer) }
        if window == nil {
            publishApplicationState(.background, notify: false)
            component.detach(self)
            detach()
        } else {
            component.attach(self)
            publishApplicationState(hostApplicationState, notify: false)
            if isHostActive { activate() } else { deactivate() }
        }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        updateScreenAwake()
        accessibilityHost.frame = bounds
        keyboardGuideHost.frame = bounds
        textMenuHost.frame = bounds
        requestFrame()
    }

    public override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        requestFrame()
    }

    public override var semanticContentAttribute: UISemanticContentAttribute {
        didSet { if semanticContentAttribute != oldValue { appearanceChanged() } }
    }

    @objc private func appearanceChanged() {
        appearanceDirty = true
        requestFrame()
    }

    @objc private func keyboardFrameChanged(_ notification: Notification) {
        guard acceptsWindowInput else { return }
        let screen = notification.object as? UIScreen
        if let screen, let window, screen !== (window.windowScene?.screen ?? window.screen) { return }
        keyboardScreen = screen
        keyboardBounds = notification.name == UIResponder.keyboardDidHideNotification
            ? CGRect.null : notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        let duration = notification.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? TimeInterval ?? 0
        keyboardTransitionEnd = notification.name == UIResponder.keyboardWillChangeFrameNotification
            && duration.isFinite && duration > 0 ? CACurrentMediaTime() + duration : nil
        requestFrame()
    }

    private var hostApplicationState: XRackApplicationState {
        guard let window else { return .background }
        if let scene = window.windowScene {
            return XRackApplicationState(scene.activationState)
        }
        switch UIApplication.shared.applicationState {
        case .active: return .active
        case .inactive: return .inactive
        case .background: return .background
        @unknown default: return .background
        }
    }

    private var isHostActive: Bool { hostApplicationState == .active }

    private var acceptsWindowInput: Bool {
        isHostActive && window?.isKeyWindow == true
    }

    private func notificationIsForHost(_ notification: Notification) -> Bool {
        guard let window else { return false }
        if let scene = window.windowScene {
            return scene === notification.object as? UIScene
        }
        return notification.object is UIApplication
    }

    @objc private func hostDidActivate(_ notification: Notification) {
        guard notificationIsForHost(notification) else { return }
        activate()
        publishApplicationState(.active)
    }

    @objc private func hostWillDeactivate(_ notification: Notification) {
        guard notificationIsForHost(notification) else { return }
        deactivate()
        publishApplicationState(.inactive)
    }

    @objc private func hostWillEnterForeground(_ notification: Notification) {
        if notificationIsForHost(notification) { publishApplicationState(.inactive) }
    }

    @objc private func hostDidEnterBackground(_ notification: Notification) {
        if notificationIsForHost(notification) { publishApplicationState(.background) }
    }

    private func publishApplicationState(_ state: XRackApplicationState, notify: Bool = true) {
        let code: Int32 = switch state {
        case .active: 0
        case .inactive: 1
        case .background: 2
        }
        xrack_component_set_ios_application_state(component.pointer, code, notify ? 1 : 0)
    }

    @objc private func hostWindowDidBecomeKey(_ notification: Notification) {
        guard let window, window === notification.object as? UIWindow else { return }
        activate()
    }

    @objc private func hostWindowDidResignKey(_ notification: Notification) {
        guard let window, window === notification.object as? UIWindow else { return }
        setInputActive(false)
        requestFrame()
    }

    private func activate() {
        awakeHostActive = isHostActive
        updateScreenAwake()
        xrack_component_refresh_ios_languages(component.pointer)
        setInputActive(acceptsWindowInput)
        appearanceChanged()
    }

    private func deactivate() {
        for web in webViews { web.suspend() }
        for source in fileDrags { source.suspend() }
        awakeHostActive = false
        updateScreenAwake()
        pauseDrawing()
        setInputActive(false)
    }

    private func setInputActive(_ active: Bool) {
        if !active {
            edgeBack?.cancel()
            finishParentScroll()
            cancelParentFling()
        }
        if let native { _ = xrack_view_focus(native.pointer, active ? 1 : 0) }
        if !active {
            heldHardwareKeys.removeAll()
            if isFirstResponder { resignFirstResponder() }
            closeTextMenu()
            keyboardBounds = nil
            keyboardScreen = nil
            keyboardTransitionEnd = nil
            editor.sync(nil)
        }
    }

    private func detach() {
        deactivate()
        if attached, let native { _ = xrack_view_set_metal_layer(native.pointer, nil) }
        attached = false
    }

    private func scheduleFrame(after delay: Double) {
        guard isHostActive, !isHidden, delay.isFinite else { return }
        let deadline = DispatchTime.now() + max(0, delay)
        if let frameDeadline, frameDeadline <= deadline { return }
        frameDeadline = deadline
        frameWake?.cancel()
        frameWake = nil
        if delay <= 0 {
            requestDisplayRefresh()
        } else {
            let wake = DispatchWorkItem { [weak self] in
                guard let self, frameDeadline == deadline else { return }
                frameWake = nil
                requestDisplayRefresh()
            }
            frameWake = wake
            DispatchQueue.main.asyncAfter(deadline: deadline, execute: wake)
        }
    }

    private func requestDisplayRefresh() {
        if displayLink == nil {
            let link = CADisplayLink(target: DisplayTarget(view: self), selector: #selector(DisplayTarget.refresh(_:)))
            link.isPaused = true
            displayLink = link
        }
        guard let displayLink, displayLink.isPaused else { return }
        displayLink.isPaused = false
        displayLink.add(to: .main, forMode: .common)
    }

    private func displayRefresh(_ link: CADisplayLink) {
        guard link === displayLink else { return }
        frameDeadline = nil
        drawFrame()
        if let end = keyboardTransitionEnd, acceptsWindowInput {
            if CACurrentMediaTime() < end {
                requestFrame()
            } else {
                keyboardTransitionEnd = nil
            }
        }
        // Keep the registered link for continuous drawing. An idle view needs
        // neither refresh callbacks nor a run-loop reference to its link.
        if link === displayLink, frameDeadline == nil || frameWake != nil {
            link.remove(from: .main, forMode: .common)
            link.isPaused = true
        }
    }

    private func pauseDrawing() {
        forceNextPresentation = true
        if let native { _ = xrack_view_pause_frame_animations(native.pointer) }
        frameWake?.cancel()
        frameWake = nil
        frameDeadline = nil
        displayLink?.invalidate()
        displayLink = nil
    }

    private func ensureSurface() throws(XRackError) -> NativeHandle? {
        let scale = traitCollection.displayScale
        let width = (bounds.width * scale).rounded(.up)
        let height = (bounds.height * scale).rounded(.up)
        guard scale > 0, width >= 1, height >= 1,
              width <= CGFloat(UInt32.max), height <= CGFloat(UInt32.max) else { return nil }
        let size = Extent(width: UInt32(width), height: UInt32(height), scale: Float(scale))
        accessibilityHost.contentScaleFactor = scale
        let target = Unmanaged.passUnretained(layer).toOpaque()
        if let native {
            try syncContentGeometry(native.pointer)
            if configured != size {
                guard xrack_view_resize(native.pointer, size.width, size.height, size.scale) == 0 else {
                    throw XRackError.runtime()
                }
                configured = size
            }
            if !attached {
                guard xrack_view_set_metal_layer(native.pointer, target) == 0 else {
                    throw XRackError.runtime()
                }
                attached = true
                setInputActive(acceptsWindowInput)
                try attachHostInteractions(native.pointer, scale: scale)
            }
            return native
        }
        guard let view = xrack_view_new_metal(component.pointer, target, size.width, size.height, size.scale) else {
            throw XRackError.runtime()
        }
        let handle = NativeHandle(view) { xrack_view_drop($0) }
        native = handle
        configured = size
        attached = true
        setInputActive(acceptsWindowInput)
        try syncContentGeometry(view)
        try attachHostInteractions(view, scale: scale)
        return handle
    }

    private func syncContentGeometry(_ view: OpaquePointer) throws(XRackError) {
        let safe = safeAreaInsets
        let overlap = nativeKeyboardBounds().intersection(bounds)
        let keyboard = overlap.isNull ? CGRect.zero : overlap.offsetBy(dx: -bounds.minX, dy: -bounds.minY)
        let geometry = xrack_view_geometry(
            left: Float(safe.left), top: Float(safe.top), right: Float(safe.right), bottom: Float(safe.bottom),
            keyboard_x: Float(keyboard.minX), keyboard_y: Float(keyboard.minY),
            keyboard_width: Float(keyboard.width), keyboard_height: Float(keyboard.height))
        guard xrack_view_set_content_geometry(view, geometry) == 0 else { throw XRackError.runtime() }
    }

    private func syncAppearance(_ view: OpaquePointer) throws(XRackError) {
        guard appearanceDirty else { return }
        let traits = traitCollection
        let scheme: UInt8 = switch traits.userInterfaceStyle {
        case .light: 1
        case .dark: 2
        default: 0
        }
        let appearance = xrack_view_appearance(
            text_scale: Float(UIFontMetrics.default.scaledValue(for: 16, compatibleWith: traits) / 16),
            color_scheme: scheme,
            right_to_left: effectiveUserInterfaceLayoutDirection == .rightToLeft ? 1 : 0,
            increased_contrast: traits.accessibilityContrast == .high ? 1 : 0,
            bold_text: UIAccessibility.isBoldTextEnabled ? 1 : 0,
            reduce_motion: UIAccessibility.isReduceMotionEnabled ? 1 : 0,
            switch_labels: UIAccessibility.isOnOffSwitchLabelsEnabled ? 1 : 0,
            button_shapes: UIAccessibility.buttonShapesEnabled ? 1 : 0,
            differentiate_without_color: UIAccessibility.shouldDifferentiateWithoutColor ? 1 : 0)
        guard xrack_view_set_appearance(view, appearance) == 0 else { throw XRackError.runtime() }
        appearanceDirty = false
    }

    private func nativeKeyboardBounds() -> CGRect {
        guard let window else { return .null }
        if let end = keyboardTransitionEnd, CACurrentMediaTime() < end {
            let displayed = keyboardGuideProbe.layer.presentation()?.frame ?? keyboardGuideProbe.frame
            return displayed.isEmpty ? .null : keyboardGuideHost.convert(displayed, to: self)
        }
        let screen = window.windowScene?.screen ?? window.screen
        if let keyboardBounds, keyboardScreen == nil || keyboardScreen === screen {
            return keyboardBounds.isNull ? .null : convert(keyboardBounds, from: screen.coordinateSpace)
        }
        // A view can be attached after the keyboard has already appeared in its window.
        return convert(window.keyboardLayoutGuide.layoutFrame, from: window)
    }

    private static let wakeHost: xrack_job_fn = { context in
        guard let context else { return }
        let state = Unmanaged<HostFrameWake>.fromOpaque(context).takeUnretainedValue()
        MainActor.assumeIsolated { state.view?.requestFrame() }
    }

    private static let releaseWake: xrack_drop_fn = { context in
        if let context { Unmanaged<HostFrameWake>.fromOpaque(context).release() }
    }

    private func attachHostInteractions(_ view: OpaquePointer, scale: CGFloat) throws(XRackError) {
        accessibilityHost.contentScaleFactor = scale
        let accessibilityWake = Unmanaged.passRetained(HostFrameWake(self)).toOpaque()
        guard xrack_view_set_ios_accessibility(
            view, Unmanaged.passUnretained(accessibilityHost).toOpaque(), Self.wakeHost,
            accessibilityWake, Self.releaseWake
        ) == 0 else { throw XRackError.runtime() }
        let dropWake = Unmanaged.passRetained(HostFrameWake(self)).toOpaque()
        guard xrack_view_set_ios_file_drop(
            view, Unmanaged.passUnretained(self).toOpaque(), Self.wakeHost, dropWake, Self.releaseWake
        ) == 0 else { throw XRackError.runtime() }
        let dialogWake = Unmanaged.passRetained(HostFrameWake(self)).toOpaque()
        guard xrack_view_set_ios_dialog_host(
            view, Unmanaged.passUnretained(self).toOpaque(), Self.wakeHost, dialogWake, Self.releaseWake
        ) == 0 else { throw XRackError.runtime() }
    }

    private func drawFrame() {
        guard isHostActive, !isHidden else { return }
        let force = forceNextPresentation
        forceNextPresentation = false
        do throws(XRackError) {
            guard let handle = try ensureSurface() else {
                if sizeToContent { refreshContentMeasurements() }
                return
            }
            let component = component
            let view = handle.pointer
            try syncAppearance(view)
            var submitted: UInt64 = 0
            let result = xrack_view_display_frame(view, force ? 1 : 0, &submitted)
            guard native === handle, attached else { return }
            if sizeToContent { refreshContentMeasurements() }
            if result >= 0 { submittedFrameCount = Int64(clamping: submitted) }
            if xrack_check_events(component.pointer) != 0 { throw XRackError.runtime() }
            switch result {
            case 0, 3:
                deliverParentFling(handle)
                guard native === handle, attached else { return }
                edgeBack?.synchronize()
                lastRenderError = nil
                var delay: Double = 0
                if xrack_view_next_frame_at_animation_rate(view, animationFrameRate, &delay) == 1 && delay.isFinite {
                    scheduleFrame(after: delay)
                }
                syncEditor(view)
                if let textMenu, xrack_view_text_menu_is_current(view, textMenu.session) != 1 {
                    closeTextMenu()
                }
                var updatedMenu = xrack_text_menu()
                if xrack_view_take_text_menu(view, &updatedMenu) == 1 { presentTextMenu(updatedMenu) }
                syncClipboard(view)
                if !isHidden {
                    for web in webViews { web.synchronize(view: view, parent: self) }
                    for source in fileDrags { source.synchronize(view: view) }
                }
                if result == 0 && !presented {
                    presented = true
                    onFirstFrame?()
                }
            case 1:
                requestFrame()
            case 2:
                break
            default:
                report(XRackError.runtime())
            }
        } catch {
            report(error)
        }
    }

    private func report(_ error: XRackError) {
        lastRenderError = error
        onRenderError?(error)
    }

    private enum TouchPhase: UInt32 {
        case begin, move, end, cancel

        var mousePhase: UInt32 {
            switch self {
            case .begin: 1
            case .move: 0
            case .end: 2
            case .cancel: 3
            }
        }
    }

    public override var canBecomeFirstResponder: Bool { acceptsWindowInput }

    public override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = isFirstResponder ? presses.filter { !routeHardwarePress($0, .began) } : presses
        if !remaining.isEmpty { super.pressesBegan(remaining, with: event) }
    }

    public override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { !routeHardwarePress($0, .ended) }
        if !remaining.isEmpty { super.pressesEnded(remaining, with: event) }
    }

    public override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { !routeHardwarePress($0, .cancelled) }
        if !remaining.isEmpty { super.pressesCancelled(remaining, with: event) }
    }

    private func routeHardwarePress(_ press: UIPress, _ phase: HardwarePressPhase) -> Bool {
        guard acceptsWindowInput, attached, let native, let key = press.key else { return false }
        let held = heldHardwareKeys[key.keyCode]
        if phase != .began {
            heldHardwareKeys.removeValue(forKey: key.keyCode)
            guard held != nil else { return false }
        }
        if phase == .cancelled {
            _ = xrack_view_cancel_keys(native.pointer)
            requestFrame()
            return held == true
        }
        guard let name = hardwareKeyName(key) else { return held == true }
        let flags = key.modifierFlags
        let modifiers: UInt32 = (flags.contains(.shift) ? 1 : 0) |
            (flags.contains(.control) ? 2 : 0) | (flags.contains(.alternate) ? 4 : 0) |
            (flags.contains(.command) ? 8 : 0)
        let pressed = phase == .began
        // UIKit supplies text to its active editor, including marked and dead-key input.
        let text = pressed && !editor.isFirstResponder && flags.isDisjoint(with: [.command, .control])
            ? printableHardwareText(key.characters) ?? "" : ""
        let handled = withBytes(name) { keyName in
            withBytes(text) { inserted in
                xrack_view_key(native.pointer, keyName, inserted, modifiers, pressed ? 1 : 0,
                               pressed && held != nil ? 1 : 0) == 1
            }
        }
        requestFrame()
        if pressed {
            heldHardwareKeys[key.keyCode] = held == true || handled
            return held == true || handled
        }
        return held == true
    }

    public override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        if !isFirstResponder && !editor.isFirstResponder && acceptsWindowInput { becomeFirstResponder() }
        if menuVisible || selectionToolbar != nil { closeTextMenu() }
        forward(touches, phase: .begin)
    }

    public override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(touches, phase: .move)
    }

    public override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(touches, phase: .end)
    }

    public override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(touches, phase: .cancel)
    }

    private func forward(_ touches: Set<UITouch>, phase: TouchPhase) {
        guard let handle = native, attached else { return }
        if phase == .begin { cancelParentFling() }
        for touch in touches.sorted(by: { $0.timestamp < $1.timestamp }) {
            // A callback may replace the view's component during delivery.
            guard native === handle, attached else { break }
            var position = touch.location(in: self)
            if touch.type == .indirectPointer {
                _ = xrack_view_pointer(handle.pointer, phase.mousePhase, Float(position.x), Float(position.y))
            } else {
                let id = UInt64(UInt(bitPattern: ObjectIdentifier(touch)))
                let scroll = parentScrollContact.flatMap { $0.id == id ? $0 : nil }
                var velocity = CGPoint.zero
                if let scroll, let window {
                    let origin = convert(scroll.originInWindow, from: window)
                    position.x += bounds.minX - origin.x
                    position.y += bounds.minY - origin.y
                }
                if phase == .end && scroll?.sharing == true {
                    // The final event may carry distance since the last move.
                    deliverTouch(handle, phase: .move, id: id, at: position)
                    sendParentScroll(handle, id: id)
                    if native === handle && attached {
                        var vx: Float = 0, vy: Float = 0
                        if xrack_view_touch_scroll_velocity(handle.pointer, id, &vx, &vy) == 0 {
                            velocity = CGPoint(x: CGFloat(vx), y: CGFloat(vy))
                        }
                    }
                }
                guard native === handle, attached else { break }
                deliverTouch(handle, phase: phase, id: id, at: position)
                guard native === handle, attached else { break }
                switch phase {
                case .begin:
                    if touch.type == .direct { beginParentScroll(handle, id: id) }
                case .move:
                    if scroll?.sharing == true { sendParentScroll(handle, id: id) }
                case .end, .cancel:
                    if phase == .end, scroll?.sharing == true, let parent = scrollParent {
                        flingContact = id
                        flingParent = parent
                        parent.awaitChildFling(self)
                    }
                    if velocity != .zero { scrollParent?.flingFromChild(self, velocity: velocity) }
                    if scroll?.id == id { parentScrollContact = nil }
                    if scrollTouches.remove(id) != nil && scrollTouches.isEmpty {
                        finishParentScroll()
                    }
                }
            }
        }
        requestFrame()
    }

    private func deliverTouch(_ handle: NativeHandle, phase: TouchPhase, id: UInt64, at position: CGPoint) {
        _ = xrack_view_touch(handle.pointer, phase.rawValue, id, Float(position.x), Float(position.y))
        guard native === handle, attached else { return }
        switch xrack_view_take_touch_keyboard_request(handle.pointer) {
        case 1: dismissKeyboardForScroll()
        case 2: editor.showKeyboardAfterScroll()
        default: break
        }
    }

    private func beginParentScroll(_ handle: NativeHandle, id: UInt64) {
        if scrollTouches.isEmpty {
            var ancestor = superview
            while let view = ancestor, !(view is UIScrollView) { ancestor = view.superview }
            scrollParent = ancestor as? XRackScrollView
        }
        guard let parent = scrollParent, let window else { return }
        scrollTouches.insert(id)

        if scrollTouches.count > 1 {
            if var contact = parentScrollContact, contact.sharing {
                _ = xrack_view_set_touch_scroll_axes(handle.pointer, contact.id, 0)
                contact.sharing = false
                parentScrollContact = contact
            }
            parent.keepTouches(in: self)
            return
        }

        let policy = xrack_view_touch_scroll_policy(handle.pointer, id)
        guard policy >= 0, parent.keepTouches(in: self) else { return }
        let axes = UInt32(policy) & parent.scrollAxes(for: self)
        guard axes != 0 else { return }
        guard xrack_view_set_touch_scroll_axes(handle.pointer, id, axes) == 0 else { return }
        parentScrollContact = ParentScrollContact(id: id, originInWindow: convert(bounds.origin, to: window))
    }

    private func sendParentScroll(_ handle: NativeHandle, id: UInt64) {
        guard native === handle, attached, let parent = scrollParent else { return }
        var sample = xrack_touch_scroll_sample()
        if xrack_view_take_touch_scroll(handle.pointer, id, &sample) == 0 {
            parent.scrollFromChild(self, by: CGPoint(x: CGFloat(sample.unconsumed_x), y: CGFloat(sample.unconsumed_y)))
        }
    }

    private func finishParentScroll() {
        scrollParent?.releaseTouches(in: self)
        scrollParent = nil
        scrollTouches.removeAll()
        parentScrollContact = nil
    }

    private func deliverParentFling(_ handle: NativeHandle) {
        guard let id = flingContact else { return }
        guard let parent = flingParent, isDescendant(of: parent), acceptsWindowInput else {
            cancelParentFling()
            return
        }
        var sample = xrack_scroll_fling_handoff()
        let status = xrack_view_take_scroll_fling(handle.pointer, id, &sample)
        if status >= 0, status & 2 != 0 {
            parent.scrollFromChild(self, by: CGPoint(x: CGFloat(sample.unconsumed_x), y: CGFloat(sample.unconsumed_y)))
            if native === handle && flingContact == id {
                parent.flingFromChild(self, velocity: CGPoint(x: CGFloat(sample.velocity_x), y: CGFloat(sample.velocity_y)))
            }
        }
        if (status < 0 || status & 1 == 0) && flingContact == id {
            finishParentFling()
        }
    }

    fileprivate func cancelParentFling() {
        guard let id = flingContact else { return }
        finishParentFling()
        if let native {
            _ = xrack_view_cancel_scroll_fling(native.pointer, id)
            requestFrame()
        }
    }

    private func finishParentFling() {
        flingParent?.finishWaitingForFling(self)
        flingParent = nil
        flingContact = nil
    }

    private func dismissKeyboardForScroll() {
        guard editor.isFirstResponder, let window else { return }
        let content = bounds.inset(by: UIEdgeInsets(top: 0, left: 0, bottom: safeAreaInsets.bottom, right: 0))
        let occupied = nativeKeyboardBounds().intersection(content)
        guard !occupied.isNull, occupied.width > 1, occupied.height > 1 else { return }
        if let accessory = editor.inputAccessoryView, let source = accessory.window {
            let frame = accessory.convert(accessory.bounds, to: source)
            let overlap = occupied.intersection(convert(source.convert(frame, to: window), from: window))
            // A hardware keyboard can leave only the accessory toolbar on screen.
            guard overlap.isNull || occupied.width - overlap.width > 1 || occupied.height - overlap.height > 1 else {
                return
            }
        }
        if editor.dismissKeyboardForScroll(), acceptsWindowInput { becomeFirstResponder() }
    }

    private func syncEditor(_ view: OpaquePointer) {
        guard acceptsWindowInput else { return }
        var x: Float = 0, y: Float = 0, width: Float = 0, height: Float = 0
        if !editor.hasMarkedInput, xrack_view_ime_area(view, &x, &y, &width, &height) == 1 {
            // Moving UIKit's backing editor during preedit can end marked text prematurely.
            let caret = CGRect(x: CGFloat(x), y: CGFloat(y), width: max(1, CGFloat(width)),
                               height: max(1, CGFloat(height)))
            if editor.frame != caret { editor.frame = caret }
        }
        let state = readEditor(view)
        let wasEditing = editor.isFirstResponder
        editor.sync(state)
        if state == nil && wasEditing && acceptsWindowInput { becomeFirstResponder() }
    }

    private func readEditor(_ view: OpaquePointer) -> XRackTextResponder.State? {
        var output = xrack_editor()
        guard xrack_view_read_editor(view, &output) == 1, let value = output.text else { return nil }
        defer { xrack_value_drop(value) }
        var bytes = xrack_bytes()
        guard xrack_read_string(value, &bytes) == 0 else { return nil }
        let text = bytes.data.map {
            String(decoding: UnsafeRawBufferPointer(start: $0, count: bytes.size), as: UTF8.self)
        } ?? ""
        return .init(session: output.session, text: text,
                     selection: NSRange(location: min(output.anchor, output.caret),
                                        length: abs(output.anchor - output.caret)),
                     keyboard: output.keyboard, multiline: output.multiline != 0,
                     returnKey: output.return_key, fieldNavigation: output.field_navigation,
                     purpose: output.purpose, assistance: output.keyboard_assistance)
    }

    private func editText(
        _ state: XRackTextResponder.State, value: String, selection: NSRange, marked: NSRange?
    ) -> (accepted: Bool, state: XRackTextResponder.State?)? {
        guard attached, let native else { return nil }
        let accepted = withBytes(state.text) { expected in
            withBytes(value) { bytes in
                xrack_view_edit_text(native.pointer, state.session, expected, bytes,
                    selection.location, NSMaxRange(selection), marked?.location ?? -1,
                    marked.map(NSMaxRange) ?? -1) == 1
            }
        }
        requestFrame()
        return (accepted, readEditor(native.pointer))
    }

    private func applyEditorAction(_ session: UInt64, action: XRackTextResponder.Action) {
        guard attached, let native else { return }
        _ = xrack_view_editor_action(native.pointer, session, action.rawValue)
        requestFrame()
    }

    @objc private func editingHold(_ hold: UILongPressGestureRecognizer) {
        switch hold.state {
        case .began:
            guard attached, let native else { return }
            let point = hold.location(in: self)
            var output = xrack_text_menu()
            guard xrack_view_begin_text_menu(native.pointer, Float(point.x), Float(point.y), &output) == 1 else { return }
            textMenu = output
            if output.commands & Self.copyCommandMask != 0, let selection = readEditor(native.pointer) {
                editor.keepSelectionInScene(session: selection.session)
            }
            requestFrame()
        case .ended:
            guard let textMenu, let native, xrack_view_text_menu_is_current(native.pointer, textMenu.session) == 1 else { return }
            presentTextMenu(textMenu)
        case .cancelled, .failed:
            closeTextMenu()
        default:
            break
        }
    }

    private func presentTextMenu(_ menu: xrack_text_menu) {
        if textMenu?.session != menu.session { closeTextMenu() }
        textMenu = menu
        let anchor = menuAnchor(menu)
        // UIKit's system menu consumes the first touch outside its popup. A toolbar in
        // this view leaves XRack's rendered selection handles available to that touch.
        if menu.commands & Self.copyCommandMask != 0 {
            presentSelectionToolbar(menu, anchor: anchor)
            return
        }
        menuVisible = true
        editMenu.presentEditMenu(with: UIEditMenuConfiguration(
            identifier: NSNumber(value: menu.session), sourcePoint: CGPoint(x: anchor.midX, y: anchor.midY)))
    }

    private func presentSelectionToolbar(_ menu: xrack_text_menu, anchor: CGRect) {
        let buttons = Self.editCommands.enumerated().compactMap { index, title -> UIButton? in
            guard menu.commands & (1 << UInt32(index)) != 0 else { return nil }
            var configuration = UIButton.Configuration.plain()
            configuration.title = title
            configuration.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 10)
            return UIButton(configuration: configuration, primaryAction: UIAction { [weak self] _ in
                self?.runTextMenuAction(menu.session, command: UInt32(index))
            })
        }
        let row = UIStackView(arrangedSubviews: buttons)
        let height: CGFloat = 44
        let contentWidth = ceil(row.systemLayoutSizeFitting(UIView.layoutFittingCompressedSize).width)
        let margin: CGFloat = 4
        let width = min(contentWidth, bounds.width - 2 * margin)
        guard width > 0, bounds.height >= height else { return }
        let x = min(max(anchor.midX - width * 0.5, bounds.minX + margin), bounds.maxX - width - margin)
        let above = anchor.minY - height - margin
        let y = above >= bounds.minY ? above : min(anchor.maxY + margin, bounds.maxY - height)
        let toolbar = UIVisualEffectView(effect: UIBlurEffect(style: .systemMaterial))
        toolbar.frame = CGRect(x: x, y: y, width: width, height: height)
        toolbar.layer.cornerRadius = 12
        toolbar.clipsToBounds = true

        let scroll = UIScrollView(frame: toolbar.bounds)
        scroll.showsHorizontalScrollIndicator = false
        scroll.contentSize = CGSize(width: contentWidth, height: height)
        row.frame = CGRect(x: 0, y: 0, width: contentWidth, height: height)
        scroll.addSubview(row)
        toolbar.contentView.addSubview(scroll)
        addSubview(toolbar)
        selectionToolbar = toolbar
    }

    private func menuAnchor(_ menu: xrack_text_menu) -> CGRect {
        CGRect(x: CGFloat(menu.x), y: CGFloat(menu.y), width: CGFloat(menu.width), height: CGFloat(menu.height))
    }

    private func closeTextMenu() {
        if let textMenu, let native { _ = xrack_view_dismiss_text_menu(native.pointer, textMenu.session) }
        textMenu = nil
        selectionToolbar?.removeFromSuperview()
        selectionToolbar = nil
        if menuVisible {
            menuVisible = false
            editMenu.dismissMenu()
        }
    }

    private func runTextMenuAction(_ session: UInt64, command: UInt32) {
        guard textMenu?.session == session, let native else { return }
        guard xrack_view_text_menu_action(native.pointer, session, command) == 1 else { return }
        syncClipboard(native.pointer)
        closeTextMenu()
        requestFrame()
    }

    private func syncClipboard(_ view: OpaquePointer) {
        guard acceptsWindowInput else { return }
        var request = xrack_clipboard_request()
        guard xrack_view_take_clipboard(view, &request) == 1 else { return }
        let result: String?
        if let text = request.text {
            defer { xrack_value_drop(text) }
            var bytes = xrack_bytes()
            if xrack_read_string(text, &bytes) == 0 {
                UIPasteboard.general.string = decodeBytes(bytes)
                result = ""
            } else { result = nil }
        } else {
            result = UIPasteboard.general.string
        }
        let changed = withBytes(result ?? "") { xrack_view_finish_clipboard(view, request.id, result == nil ? 0 : 1, $0) }
        if changed == 1 { requestFrame() }
    }
}

// UIKit delivers edit-menu callbacks on the main thread.
extension XRackView: @preconcurrency UIEditMenuInteractionDelegate {
    public func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
                                    suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard let textMenu, (configuration.identifier as? NSNumber)?.uint64Value == textMenu.session else { return nil }
        let actions = Self.editCommands.enumerated().compactMap { index, title -> UIAction? in
            guard textMenu.commands & (1 << UInt32(index)) != 0 else { return nil }
            return UIAction(title: title) { [weak self] _ in self?.runTextMenuAction(textMenu.session, command: UInt32(index)) }
        }
        return UIMenu(children: actions)
    }

    public func editMenuInteraction(_ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration) -> CGRect {
        if let textMenu, (configuration.identifier as? NSNumber)?.uint64Value == textMenu.session {
            return menuAnchor(textMenu)
        }
        return .null
    }

    public func editMenuInteraction(_ interaction: UIEditMenuInteraction, willDismissMenuFor configuration: UIEditMenuConfiguration,
                                    animator: any UIEditMenuInteractionAnimating) {
        guard let session = (configuration.identifier as? NSNumber)?.uint64Value else { return }
        animator.addCompletion { [weak self] in
            guard let self, self.textMenu?.session == session else { return }
            self.menuVisible = false
            self.closeTextMenu()
        }
    }
}

@MainActor
private final class XRackTextResponder: UITextView, UITextViewDelegate {
    struct State: Equatable {
        let session: UInt64
        let text: String
        let selection: NSRange
        let keyboard: UInt8
        let multiline: Bool
        let returnKey: UInt8
        let fieldNavigation: UInt8
        let purpose: UInt8
        let assistance: UInt8

        var keyType: UIReturnKeyType {
            switch returnKey {
                case 1: .next
                case 2: .done
                default: keyboard == 4 ? .search : .default
            }
        }

        var needsSubmitButton: Bool { keyboard == 2 || keyboard == 3 || keyboard == 7 }

        var capitalization: UITextAutocapitalizationType {
            switch assistance & 3 {
                case 1: .words
                case 2: .sentences
                case 3: .allCharacters
                default: .none
            }
        }

        var correction: UITextAutocorrectionType {
            switch (assistance >> 2) & 3 {
                case 1: .no
                case 2: .yes
                default: .default
            }
        }

        var spelling: UITextSpellCheckingType {
            switch (assistance >> 4) & 3 {
                case 1: .no
                case 2: .yes
                default: .default
            }
        }

        var contentType: UITextContentType? {
            switch purpose {
                case 1: .username
                case 2: .password
                case 3: .newPassword
                case 4: .oneTimeCode
                case 5: .emailAddress
                case 6: .telephoneNumber
                case 7: .name
                case 8: .givenName
                case 9: .middleName
                case 10: .familyName
                case 11: .fullStreetAddress
                case 12: .streetAddressLine1
                case 13: .streetAddressLine2
                case 14: .addressCity
                case 15: .addressState
                case 16: .postalCode
                case 17: .countryName
                case 18: .sublocality
                default:
                    switch keyboard {
                        case 5: .emailAddress
                        case 6: .URL
                        case 7: .telephoneNumber
                        default: nil
                    }
            }
        }
    }

    enum Action: UInt32 {
        case submit = 0
        case previousField = 1
        case nextField = 2
    }

    var onEdit: ((State, String, NSRange, NSRange?) -> (accepted: Bool, state: State?)?)?
    var onAction: ((UInt64, Action) -> Void)?
    var onHardwarePress: ((UIPress, HardwarePressPhase) -> Bool)?
    private var state: State?
    private var synchronizing = false
    private var inputDepth = 0
    private var pendingNativeEdit: DispatchWorkItem?
    private var engineSelectionSession: UInt64?
    private var installedReturnKey: UIReturnKeyType?
    private var installedNavigation: UInt8?
    private var scrollDismissedSession: UInt64?
    private lazy var keyboardToolbar = UIToolbar()
    private lazy var previousField = editorButton("Previous field", action: .previousField)
    private lazy var nextField = editorButton("Next field", action: .nextField)
    private lazy var submitNext = editorButton("Next", action: .submit)
    private lazy var submitDone = editorButton("Done", action: .submit)
    private struct MarkedInput {
        let value: String
        let selection: NSRange
        let clearedValue: String
        let start: Int
    }
    private var markedInput: MarkedInput?

    init() {
        super.init(frame: .zero, textContainer: nil)
        delegate = self
        isAccessibilityElement = false
        accessibilityElementsHidden = true
        alpha = 0.02
        backgroundColor = .clear
        textColor = .clear
        tintColor = .clear
        textContainerInset = .zero
        isScrollEnabled = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }

    func keepSelectionInScene(session: UInt64) { engineSelectionSession = session }

    private var engineOwnsSelection: Bool {
        engineSelectionSession != nil && engineSelectionSession == state?.session
    }

    private func nativeSelection(_ selection: NSRange) -> NSRange {
        engineOwnsSelection ? NSRange(location: NSMaxRange(selection), length: 0) : selection
    }

    var hasMarkedInput: Bool {
        markedTextRange != nil || text.map { isClearedMarkedBuffer($0, selectedRange) } == true
    }

    func dismissKeyboardForScroll() -> Bool {
        guard let session = state?.session, isFirstResponder, !hasMarkedInput else { return false }
        if pendingNativeEdit != nil { publish() }
        guard state?.session == session, !hasMarkedInput else { return false }
        scrollDismissedSession = session
        guard resignFirstResponder() else {
            scrollDismissedSession = nil
            return false
        }
        return true
    }

    func showKeyboardAfterScroll() {
        guard let session = state?.session, session == scrollDismissedSession else { return }
        scrollDismissedSession = nil
        becomeFirstResponder()
    }

    private func isClearedMarkedBuffer(_ value: String, _ selection: NSRange) -> Bool {
        guard let markedInput else { return false }
        return selection == NSRange(location: markedInput.start, length: 0)
            && value == markedInput.clearedValue
    }

    func sync(_ next: State?, discardMarked: Bool = false) {
        let previous = state
        if pendingNativeEdit != nil && previous == next && !discardMarked { return }
        discardPendingNativeEdit()
        state = next
        if scrollDismissedSession != next?.session { scrollDismissedSession = nil }
        synchronizing = true
        defer { synchronizing = false }
        guard let next else {
            markedInput = nil
            engineSelectionSession = nil
            if markedTextRange != nil { unmarkText() }
            if isFirstResponder { resignFirstResponder() }
            installedReturnKey = nil
            installedNavigation = nil
            textContentType = nil
            if !text.isEmpty { text = "" }
            return
        }
        if engineSelectionSession != next.session { engineSelectionSession = nil }
        let changed = previous?.session != next.session
        if !changed && !discardMarked && previous?.text == next.text
            && previous?.selection == next.selection
            && hasMarkedInput { return }
        markedInput = nil
        if markedTextRange != nil { unmarkText() }
        if changed {
            isSecureTextEntry = next.keyboard == 1
            keyboardType = switch next.keyboard {
                case 2: .numbersAndPunctuation
                case 3: .decimalPad
                case 5: .emailAddress
                case 6: .URL
                case 7: .phonePad
                default: .default
            }
        }
        let contentChanged = textContentType != next.contentType
        if contentChanged { textContentType = next.contentType }
        let assistanceChanged = autocapitalizationType != next.capitalization
            || autocorrectionType != next.correction || spellCheckingType != next.spelling
        if assistanceChanged {
            autocapitalizationType = next.capitalization
            autocorrectionType = next.correction
            spellCheckingType = next.spelling
        }
        let traitsChanged = installedReturnKey != next.keyType || installedNavigation != next.fieldNavigation
        if changed || traitsChanged { applyKeyboardActions(next) }
        if text != next.text { text = next.text }
        let selection = nativeSelection(next.selection)
        if selectedRange != selection { selectedRange = selection }
        if changed || traitsChanged || contentChanged || assistanceChanged {
            if isFirstResponder {
                reloadInputViews()
            } else if scrollDismissedSession != next.session {
                becomeFirstResponder()
            }
        }
    }

    private func editorButton(_ title: String, action: Action) -> UIBarButtonItem {
        let localizedTitle = NSLocalizedString(title, comment: "XRack keyboard action")
        return UIBarButtonItem(title: localizedTitle, primaryAction: UIAction { [weak self] _ in
            self?.performEditorAction(action)
        })
    }

    private func applyKeyboardActions(_ state: State) {
        installedReturnKey = state.keyType
        installedNavigation = state.fieldNavigation
        returnKeyType = state.keyType
        let showNavigation = state.fieldNavigation & 4 != 0
        guard showNavigation || state.needsSubmitButton else {
            inputAccessoryView = nil
            return
        }
        var items: [UIBarButtonItem] = []
        if showNavigation {
            previousField.isEnabled = state.fieldNavigation & 1 != 0
            nextField.isEnabled = state.fieldNavigation & 2 != 0
            items.append(previousField)
            if !state.needsSubmitButton || state.keyType != .next { items.append(nextField) }
        }
        if state.needsSubmitButton {
            items.append(.flexibleSpace())
            items.append(state.keyType == .next ? submitNext : submitDone)
        }
        keyboardToolbar.items = items
        keyboardToolbar.sizeToFit()
        inputAccessoryView = keyboardToolbar
    }

    private func performEditorAction(_ action: Action) {
        guard let session = state?.session, !hasMarkedInput else { return }
        if pendingNativeEdit != nil { publish() }
        guard state?.session == session else { return }
        onAction?(session, action)
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        withEditorSelection { super.setMarkedText(markedText, selectedRange: selectedRange) }
    }

    override func unmarkText() {
        let candidate = !synchronizing && inputDepth == 0 && hasMarkedInput ? markedInput : nil
        inputDepth += 1
        super.unmarkText()
        if let candidate, markedTextRange == nil, let text, isClearedMarkedBuffer(text, selectedRange) {
            // A commit can arrive while UIKit temporarily holds the buffer with the old marked span removed.
            self.text = candidate.value
            selectedRange = candidate.selection
        }
        inputDepth -= 1
        publish()
    }

    override func insertText(_ text: String) {
        withEditorSelection { super.insertText(text) }
    }

    override func deleteBackward() {
        withEditorSelection { super.deleteBackward() }
    }

    override func copy(_ sender: Any?) { withEditorSelection { super.copy(sender) } }
    override func cut(_ sender: Any?) { withEditorSelection { super.cut(sender) } }
    override func paste(_ sender: Any?) { withEditorSelection { super.paste(sender) } }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if engineOwnsSelection, let state, state.selection.length > 0, state.keyboard != 1,
           action == #selector(copy(_:)) || action == #selector(cut(_:)) { return true }
        return super.canPerformAction(action, withSender: sender)
    }

    private func withEditorSelection(_ action: () -> Void) {
        inputDepth += 1
        let keptSession = engineSelectionSession
        let selection = engineOwnsSelection && markedTextRange == nil && (state?.selection.length ?? 0) > 0
            ? state?.selection : nil
        if let selection {
            // The hidden editor supplies keyboard input. XRack's scene alone owns the touch handles.
            engineSelectionSession = nil
            selectedRange = selection
        }
        action()
        if let selection, let state, text == state.text, markedTextRange == nil, selectedRange == selection {
            engineSelectionSession = keptSession
            selectedRange = nativeSelection(selection)
        }
        inputDepth -= 1
        publish()
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { press in
            guard !hasMarkedInput, let key = press.key else { return true }
            let flags = key.modifierFlags
            switch hardwareKeyName(key) {
            case "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown",
                 "Home", "End", "PageUp", "PageDown", "Enter", "ContextMenu":
                return onHardwarePress?(press, .began) != true
            default:
                guard !flags.isDisjoint(with: [.command, .control]) ||
                      (UIKeyboardHIDUsage.keyboardF1.rawValue...UIKeyboardHIDUsage.keyboardF12.rawValue).contains(key.keyCode.rawValue)
                else { return true }
                return onHardwarePress?(press, .began) != true
            }
        }
        if !remaining.isEmpty { super.pressesBegan(remaining, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { onHardwarePress?($0, .ended) != true }
        if !remaining.isEmpty { super.pressesEnded(remaining, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining = presses.filter { onHardwarePress?($0, .cancelled) != true }
        if !remaining.isEmpty { super.pressesCancelled(remaining, with: event) }
    }

    func textViewDidChange(_ textView: UITextView) { enqueueNativeEdit() }
    func textViewDidChangeSelection(_ textView: UITextView) { enqueueNativeEdit() }

    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange,
                  replacementText text: String) -> Bool {
        guard text == "\n", state?.multiline == false, markedTextRange == nil else { return true }
        performEditorAction(.submit)
        return false
    }

    private func enqueueNativeEdit() {
        guard !synchronizing, scrollDismissedSession == nil, inputDepth == 0, pendingNativeEdit == nil else { return }
        // UIKit can notify its selection delegate after removing a marked range and before installing its replacement.
        let edit = DispatchWorkItem { [weak self] in
            self?.pendingNativeEdit = nil
            self?.publish(fromDelegate: true)
        }
        pendingNativeEdit = edit
        DispatchQueue.main.async(execute: edit)
    }

    private func discardPendingNativeEdit() {
        pendingNativeEdit?.cancel()
        pendingNativeEdit = nil
    }

    private func publish(fromDelegate: Bool = false) {
        guard !synchronizing, inputDepth == 0, let state, let text else { return }
        discardPendingNativeEdit()
        let selection = selectedRange
        let marked = markedTextRange.map {
            NSRange(location: offset(from: beginningOfDocument, to: $0.start),
                    length: offset(from: $0.start, to: $0.end))
        }
        // Some IMEs briefly delete the old marked span before installing the next candidate.
        // An explicit UIKit input operation can still commit or delete it.
        if fromDelegate && marked == nil && isClearedMarkedBuffer(text, selection) { return }
        guard marked != nil || markedInput != nil || text != state.text
            || selection != nativeSelection(state.selection) else { return }
        guard let result = onEdit?(state, text, selection, marked) else { return }
        if let marked, result.accepted, result.state?.session == state.session {
            markedInput = MarkedInput(
                value: text, selection: selection,
                clearedValue: (text as NSString).replacingCharacters(in: marked, with: ""),
                start: marked.location)
            self.state = result.state
        } else {
            markedInput = nil
            sync(result.state, discardMarked: !result.accepted)
        }
    }
}

/// Foreground style for the system status icons and text.
public enum XRackSystemBarContent: Equatable, Sendable {
    case system, light, dark
}

public struct XRackSystemBars: Equatable, Sendable {
    public var statusBarVisible: Bool
    public var navigationBarVisible: Bool
    public var content: XRackSystemBarContent

    public init(
        statusBarVisible: Bool = true,
        navigationBarVisible: Bool = true,
        content: XRackSystemBarContent = .system
    ) {
        self.statusBarVisible = statusBarVisible
        self.navigationBarVisible = navigationBarVisible
        self.content = content
    }
}

/// The preferred orientation of an XRack page in a UIKit scene.
public enum XRackScreenOrientation {
    case system, portrait, landscape
}

/// Hosts an XRack view and provides UIKit's system bar and orientation preferences.
/// Use it as a window's root controller, or forward those preferences from its parent.
@MainActor
public final class XRackViewController: UIViewController {
    public let xrackView: XRackView
    public private(set) var screenOrientation: XRackScreenOrientation = .system
    public var systemBars: XRackSystemBars {
        didSet {
            if systemBars != oldValue {
                setNeedsStatusBarAppearanceUpdate()
                setNeedsUpdateOfHomeIndicatorAutoHidden()
                xrackView.requestFrame()
            }
        }
    }

    public init(component: XRackComponent, systemBars: XRackSystemBars = XRackSystemBars()) {
        xrackView = XRackView(component: component)
        self.systemBars = systemBars
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { nil }

    public override func loadView() {
        view = xrackView
    }

    public override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        orientationMask(for: screenOrientation)
    }

    private func orientationMask(for orientation: XRackScreenOrientation) -> UIInterfaceOrientationMask {
        switch orientation {
        case .system: super.supportedInterfaceOrientations
        case .portrait: traitCollection.userInterfaceIdiom == .pad ? [.portrait, .portraitUpsideDown] : .portrait
        case .landscape: .landscape
        }
    }

    /// Set the controller's supported orientations and request the corresponding scene geometry.
    /// Call after mounting the controller to request immediate rotation. UIKit may decline.
    public func setScreenOrientation(
        _ orientation: XRackScreenOrientation,
        onError: ((Error) -> Void)? = nil
    ) {
        let window = viewIfLoaded?.window
        let allowed = orientationMask(for: orientation).intersection(
            UIApplication.shared.supportedInterfaceOrientations(for: window)
        )
        guard !allowed.isEmpty else {
            onError?(XRackError(message: "The application does not support this screen orientation."))
            return
        }
        screenOrientation = orientation
        setNeedsUpdateOfSupportedInterfaceOrientations()
        guard orientation != .system, let scene = window?.windowScene else { return }
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: allowed), errorHandler: onError)
    }

    public override var prefersStatusBarHidden: Bool { !systemBars.statusBarVisible }
    public override var prefersHomeIndicatorAutoHidden: Bool { !systemBars.navigationBarVisible }

    public override var preferredStatusBarStyle: UIStatusBarStyle {
        switch systemBars.content {
        case .system: .default
        case .light: .lightContent
        case .dark: .darkContent
        }
    }
}

/// Places an XRack component inside a SwiftUI layout.
public struct XRackContent: UIViewRepresentable {
    /// Configure resources for the mounted component and optionally return their cleanup.
    public typealias MountAction = @MainActor (XRackView) -> (@MainActor () -> Void)?

    private let component: XRackComponent
    private let keepsScreenAwake: Bool
    private let edgeBackEnabled: Bool
    private let sizeToContent: Bool
    private let onMount: MountAction?

    public init(_ component: XRackComponent, keepsScreenAwake: Bool = false) {
        self.init(component, keepsScreenAwake: keepsScreenAwake, edgeBackEnabled: false, onMount: nil)
    }

    public init(_ component: XRackComponent, keepsScreenAwake: Bool = false, edgeBackEnabled: Bool) {
        self.init(component, keepsScreenAwake: keepsScreenAwake, edgeBackEnabled: edgeBackEnabled, onMount: nil)
    }

    public init(
        _ component: XRackComponent,
        keepsScreenAwake: Bool = false,
        edgeBackEnabled: Bool = false,
        sizeToContent: Bool = false,
        onMount: MountAction? = nil
    ) {
        self.component = component
        self.keepsScreenAwake = keepsScreenAwake
        self.edgeBackEnabled = edgeBackEnabled
        self.sizeToContent = sizeToContent
        self.onMount = onMount
    }

    @MainActor public final class Coordinator {
        fileprivate var request: XRackScreenAwakeRequest?
        fileprivate var cleanup: (@MainActor () -> Void)?

        fileprivate func unmount() {
            let release = cleanup
            cleanup = nil
            release?()
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeUIView(context: Context) -> XRackView {
        let view = XRackView(component: component)
        view.sizeToContent = sizeToContent
        context.coordinator.cleanup = onMount?(view)
        return view
    }

    public func updateUIView(_ view: XRackView, context: Context) {
        if view.component !== component {
            context.coordinator.unmount()
            view.setComponent(component)
            context.coordinator.cleanup = onMount?(view)
        }
        view.edgeBackEnabled = edgeBackEnabled
        view.sizeToContent = sizeToContent
        if keepsScreenAwake {
            if context.coordinator.request == nil { context.coordinator.request = view.keepScreenAwake() }
        } else {
            context.coordinator.request?.cancel()
            context.coordinator.request = nil
        }
        view.requestFrame()
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: XRackView, context: Context) -> CGSize? {
        guard sizeToContent else { return nil }
        return uiView.contentSize(fitting: CGSize(width: proposal.width ?? -1, height: proposal.height ?? -1))
    }

    public static func dismantleUIView(_ view: XRackView, coordinator: Coordinator) {
        coordinator.unmount()
        view.invalidateFileDrags()
        view.edgeBackEnabled = false
        coordinator.request?.cancel()
        coordinator.request = nil
    }
}

/// A SwiftUI scroll container that shares drags and flings with XRackContent.
public struct XRackScrollContainer<Content: View>: UIViewControllerRepresentable {
    private let axes: Axis.Set
    private let showsIndicators: Bool
    private let content: Content

    public init(_ axes: Axis.Set = .vertical, showsIndicators: Bool = true, @ViewBuilder content: () -> Content) {
        self.axes = axes
        self.showsIndicators = showsIndicators
        self.content = content()
    }

    public func makeUIViewController(context: Context) -> UIViewController {
        SwiftUIScrollController(content: content, axes: axes, showsIndicators: showsIndicators,
                                environment: context.environment)
    }

    public func updateUIViewController(_ controller: UIViewController, context: Context) {
        (controller as? SwiftUIScrollController<Content>)?.update(
            content: content, axes: axes, showsIndicators: showsIndicators, environment: context.environment)
    }

    public static func dismantleUIViewController(_ controller: UIViewController, coordinator: ()) {
        (controller as? SwiftUIScrollController<Content>)?.dismantle()
    }
}

private struct SwiftUIScrollBody<Content: View>: View {
    let content: Content
    let axes: Axis.Set
    let environment: EnvironmentValues
    let sizeChanged: (CGSize) -> Void

    var body: some View {
        let horizontal = axes.contains(.horizontal)
        let vertical = axes.contains(.vertical)
        content
            // A hosting controller owns its own accessibility environment.
            .environment(\.colorScheme, environment.colorScheme)
            .environment(\.layoutDirection, environment.layoutDirection)
            .environment(\.locale, environment.locale)
            .environment(\.calendar, environment.calendar)
            .environment(\.timeZone, environment.timeZone)
            .environment(\.dynamicTypeSize, environment.dynamicTypeSize)
            .disabled(!environment.isEnabled)
            .fixedSize(horizontal: horizontal, vertical: vertical)
            .frame(maxWidth: horizontal ? nil : .infinity,
                   maxHeight: vertical ? nil : .infinity, alignment: .topLeading)
            .onGeometryChange(for: CGSize.self, of: { $0.size }, action: sizeChanged)
    }
}

@MainActor
private final class SwiftUIScrollController<Content: View>: UIViewController {
    private let scroll = XRackScrollView()
    private var content: Content
    private var axes: Axis.Set
    private var showsIndicators: Bool
    private var environment: EnvironmentValues
    private lazy var hosted = UIHostingController(rootView: scrollBody())
    private lazy var contentWidth = hosted.view.widthAnchor.constraint(equalToConstant: 1)
    private lazy var contentHeight = hosted.view.heightAnchor.constraint(equalToConstant: 1)
    private lazy var frameWidth = hosted.view.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor)
    private lazy var frameHeight = hosted.view.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor)

    init(content: Content, axes: Axis.Set, showsIndicators: Bool, environment: EnvironmentValues) {
        self.content = content
        self.axes = axes
        self.showsIndicators = showsIndicators
        self.environment = environment
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func loadView() {
        scroll.contentInsetAdjustmentBehavior = .never
        view = scroll
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        addChild(hosted)
        hosted.safeAreaRegions = []
        let child: UIView = hosted.view
        child.backgroundColor = .clear
        child.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(child)
        let guide = scroll.contentLayoutGuide
        NSLayoutConstraint.activate([
            child.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
            child.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
            child.topAnchor.constraint(equalTo: guide.topAnchor),
            child.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
        ])
        updateScrollAxes()
        hosted.didMove(toParent: self)
    }

    func update(content: Content, axes: Axis.Set, showsIndicators: Bool, environment: EnvironmentValues) {
        let axesChanged = self.axes != axes
        self.content = content
        self.axes = axes
        self.showsIndicators = showsIndicators
        self.environment = environment
        guard isViewLoaded else { return }
        if axesChanged {
            scroll.stopScrollingAndZooming()
            updateScrollAxes()
        } else {
            updateScrollSettings()
        }
        hosted.rootView = scrollBody()
    }

    private func scrollBody() -> SwiftUIScrollBody<Content> {
        SwiftUIScrollBody(content: content, axes: axes, environment: environment, sizeChanged: { [weak self] size in
            guard let self, size.width.isFinite, size.height.isFinite else { return }
            if contentWidth.constant != size.width { contentWidth.constant = size.width }
            if contentHeight.constant != size.height { contentHeight.constant = size.height }
        })
    }

    private func updateScrollAxes() {
        NSLayoutConstraint.deactivate([contentWidth, contentHeight, frameWidth, frameHeight])
        NSLayoutConstraint.activate([
            axes.contains(.horizontal) ? contentWidth : frameWidth,
            axes.contains(.vertical) ? contentHeight : frameHeight,
        ])
        updateScrollSettings()
    }

    private func updateScrollSettings() {
        scroll.isScrollEnabled = environment.isScrollEnabled
        scroll.showsHorizontalScrollIndicator = showsIndicators && axes.contains(.horizontal)
        scroll.showsVerticalScrollIndicator = showsIndicators && axes.contains(.vertical)
        hosted.overrideUserInterfaceStyle = environment.colorScheme == .dark ? .dark : .light
        hosted.view.semanticContentAttribute = environment.layoutDirection == .rightToLeft
            ? .forceRightToLeft : .forceLeftToRight
    }

    func dismantle() {
        guard isViewLoaded else { return }
        scroll.stopScrollingAndZooming()
        hosted.willMove(toParent: nil)
        hosted.view.removeFromSuperview()
        hosted.removeFromParent()
    }
}
