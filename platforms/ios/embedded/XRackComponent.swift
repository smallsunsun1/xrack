import Foundation
import SwiftUI
import XRackMobileCore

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

/// A position in logical pixels.
public struct XRackPoint2D: Equatable, Sendable {
    public let x: Double
    public let y: Double
    public init(x: Double, y: Double) { self.x = x; self.y = y }
}

/// A position in scene units.
public struct XRackPoint3D: Equatable, Sendable {
    public let x: Double
    public let y: Double
    public let z: Double
    public init(x: Double, y: Double, z: Double) { self.x = x; self.y = y; self.z = z }
}

public enum XRackColorScheme: Int32, Sendable {
    case system = 0, light = 1, dark = 2
}

/// A value shared by the component and its native host. Collections carry their XRack type.
public indirect enum XRackValue: Equatable, Sendable {
    case bool(Bool)
    case int(Int64)
    case float(Double)
    case string(String)
    case point2d(XRackPoint2D)
    case point3d(XRackPoint3D)
    case length(XRackLength)
    case color(XRackColor)
    case colorScheme(XRackColorScheme)
    case date(DateComponents)
    case time(DateComponents)
    case record(type: String, fields: [String: XRackValue])
    case list(elementType: String, values: [XRackValue])

    init(_ pointer: OpaquePointer) throws {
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
        case 11:
            var p = xrack_point2d_fields()
            guard xrack_read_point2d(pointer, &p) == 0 else { throw XRackError.runtime() }
            self = .point2d(XRackPoint2D(x: p.x, y: p.y))
        case 12:
            var p = xrack_point3d_fields()
            guard xrack_read_point3d(pointer, &p) == 0 else { throw XRackError.runtime() }
            self = .point3d(XRackPoint3D(x: p.x, y: p.y, z: p.z))
        case 13:
            var code: Int32 = 0
            guard xrack_read_color_scheme(pointer, &code) == 0,
                  let scheme = XRackColorScheme(rawValue: code) else {
                throw XRackError(message: "Invalid XRack color scheme")
            }
            self = .colorScheme(scheme)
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
        case .point2d(let p): value = xrack_point2d(xrack_point2d_fields(x: p.x, y: p.y))
        case .point3d(let p): value = xrack_point3d(xrack_point3d_fields(x: p.x, y: p.y, z: p.z))
        case .color(let input): value = xrack_color(input.rgba)
        case .colorScheme(let input): value = xrack_color_scheme(input.rawValue)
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

/// Stores explicit UI snapshots in the application's Application Support directory.
public struct XRackStateStore: Sendable {
    private let directory = URL.applicationSupportDirectory

    public init() {}

    /// Keep a single writer for each key while batching edits on the main actor.
    @MainActor public func writer(_ key: String, intervalMillis: UInt64 = 300) throws -> XRackStateWriter {
        try XRackStateWriter(directory: directory, key: key, intervalMillis: intervalMillis)
    }

    /// Start with the bytes loaded before editing. Nil expects an absent record.
    /// On conflict, review the latest snapshot and start a new writer.
    @MainActor public func guardedWriter(_ key: String, expected: Data?, intervalMillis: UInt64 = 300) throws -> XRackStateWriter {
        try XRackStateWriter(directory: directory, key: key, expected: expected, intervalMillis: intervalMillis)
    }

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

    /// Replace a snapshot only if its bytes still match. Nil represents an
    /// absent key. A nil replacement deletes the snapshot. Conflicts return false.
    public func compareExchange(_ key: String, expected: Data?, replacement: Data?) async throws -> Bool {
        try await Task.detached(priority: .utility) {
            let status = withBytes(directory.path) { path in
                withBytes(key) { name in
                    Self.withSnapshot(expected) { base in
                        Self.withSnapshot(replacement) { next in
                            xrack_state_store_compare_exchange(path, name, base, next)
                        }
                    }
                }
            }
            guard status >= 0 else { throw XRackError.runtime() }
            return status == 1
        }.value
    }

    static func withSnapshot<T>(_ snapshot: Data?, _ body: (UnsafePointer<xrack_bytes>?) -> T) -> T {
        guard let snapshot else { return body(nil) }
        return snapshot.withUnsafeBytes { bytes in
            let slice = xrack_bytes(data: bytes.bindMemory(to: CChar.self).baseAddress, size: bytes.count)
            return withUnsafePointer(to: slice) { body($0) }
        }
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
    private var streams: [UUID: PropertyStream] = [:]
    /// Deferred failures disconnect the affected observation before reporting.
    public var onObservationError: ((String, Error) -> Void)?
    var pointer: OpaquePointer { native.pointer }

    @MainActor
    private final class Callback {
        weak var owner: XRackComponent?
        let handler: (XRackComponent, [XRackValue]) throws -> XRackValue?

        init(_ owner: XRackComponent, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> XRackValue?) {
            self.owner = owner
            self.handler = handler
        }
    }

    public init(module: URL, interface: URL, exportedName: String, restoring: Data? = nil, expectedInterface: String? = nil) throws {
        guard module.isFileURL && interface.isFileURL else {
            throw XRackError(message: "XRack expects compiled resources in the application bundle")
        }
        let description = try String(contentsOf: interface, encoding: .utf8)
        if let expectedInterface {
            let actual = try JSONSerialization.jsonObject(with: Data(description.utf8)) as? NSDictionary
            let expected = try JSONSerialization.jsonObject(with: Data(expectedInterface.utf8)) as? NSDictionary
            guard let expected, expected == actual else {
                throw XRackError(message: "Public interface differs from the generated Swift bindings")
            }
        }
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

    /// Access an exported global in this component tree. The first operation validates the name.
    public func global(_ name: String) -> Global { Global(owner: self, name: name) }

    /// Uses the owning component for frame scheduling and subscription lifetimes.
    @MainActor
    public struct Global {
        fileprivate let owner: XRackComponent
        fileprivate let name: String

        public func value(_ property: String) throws -> XRackValue {
            try owner.value("\(name).\(property)")
        }

        public func set(_ property: String, to input: XRackValue) throws {
            try owner.set("\(name).\(property)", to: input)
        }

        public func invoke(_ callback: String, _ arguments: [XRackValue] = []) throws -> XRackValue? {
            try owner.invoke("\(name).\(callback)", arguments)
        }

        public func on(_ callback: String, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> XRackValue?) throws {
            try owner.on("\(name).\(callback)", handler)
        }

        public func connect(_ signal: String, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> Void) throws -> XRackConnection {
            try owner.connect("\(name).\(signal)", handler)
        }

        public func observe(_ property: String, emitInitial: Bool = true, _ handler: @escaping (XRackValue) throws -> Void) throws -> XRackConnection {
            try owner.observe("\(name).\(property)", emitInitial: emitInitial, handler)
        }

        public func watch(_ property: String, emitInitial: Bool = true) -> XRackPropertyChanges<XRackValue> {
            owner.watch("\(name).\(property)", emitInitial: emitInitial)
        }

        public func bind<T: Equatable & Sendable>(_ property: String,
            decode: @escaping (XRackValue) throws -> T
        ) throws -> XRackProperty<T> {
            try owner.bind("\(name).\(property)", decode: decode)
        }

        public func bindMutable<T: Equatable & Sendable>(_ property: String,
            decode: @escaping (XRackValue) throws -> T, encode: @escaping (T) -> XRackValue
        ) throws -> XRackMutableProperty<T> {
            try owner.bindMutable("\(name).\(property)", decode: decode, encode: encode)
        }

        public func watch<T: Equatable & Sendable>(_ property: String, emitInitial: Bool = true,
            decode: @escaping @MainActor @Sendable (XRackValue) throws -> T
        ) -> XRackPropertyChanges<T> {
            owner.watch("\(name).\(property)", emitInitial: emitInitial, decode: decode)
        }

        public func recordModel(_ property: String) throws -> XRackRecordModel {
            try owner.recordModel("\(name).\(property)")
        }
    }

    /// Save selected public writable properties. Use "Global.member" for shared state.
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

    private static let dispatch: xrack_handler_fn = { context, arguments, count, output in
        guard let context, let output else { return -1 }
        let callback = Unmanaged<Callback>.fromOpaque(context).takeUnretainedValue()
        do {
            // Decode borrowed C memory synchronously. Only Swift values enter the actor.
            let inputs = try UnsafeBufferPointer(start: arguments, count: count).map { pointer in
                guard let pointer else { throw XRackError(message: "Missing XRack callback argument") }
                return try XRackValue(pointer)
            }
            let value = try MainActor.assumeIsolated { () throws -> XRackValue? in
                guard let owner = callback.owner else { throw XRackError(message: "XRack component closed") }
                return try callback.handler(owner, inputs)
            }
            output.pointee = try value?.makeNative()
            return 0
        } catch {
            withBytes(error.localizedDescription) { xrack_set_error($0) }
            return -1
        }
    }

    private static let release: xrack_drop_fn = { context in
        if let context { Unmanaged<Callback>.fromOpaque(context).release() }
    }

    /// Replace a callback's handler.
    public func on(_ name: String, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> XRackValue?) throws {
        let context = Unmanaged.passRetained(Callback(self, handler)).toOpaque()
        let status = withBytes(name) {
            xrack_on(pointer, $0, Self.dispatch, context, Self.release)
        }
        guard status == 0 else { throw XRackError.runtime() }
        requestFrames()
    }

    /// Keep the returned connection to keep receiving events.
    public func connect(_ name: String, _ handler: @escaping (XRackComponent, [XRackValue]) throws -> Void) throws -> XRackConnection {
        let callback = Callback(self) { owner, args in
            try handler(owner, args)
            return nil
        }
        let context = Unmanaged.passRetained(callback).toOpaque()
        let result = withBytes(name) {
            xrack_connect(pointer, $0, Self.dispatch, context, Self.release)
        }
        guard let result else { throw XRackError.runtime() }
        return XRackConnection(result)
    }

    /// Read immediately, then deliver distinct values on the next main queue
    /// turn. Keep the connection alive to receive changes, even without a view.
    public func observe(_ property: String, emitInitial: Bool = true, _ handler: @escaping (XRackValue) throws -> Void) throws -> XRackConnection {
        let observation = PropertyObservation(self, property, handler)
        try observation.start(self, emitInitial: emitInitial)
        return XRackConnection(observation)
    }

    /// Each iterator starts a separate observation on its first read.
    public func watch(_ property: String, emitInitial: Bool = true) -> XRackPropertyChanges<XRackValue> {
        watch(property, emitInitial: emitInitial, decode: { $0 })
    }

    public func bind<T: Equatable & Sendable>(_ property: String,
        decode: @escaping (XRackValue) throws -> T
    ) throws -> XRackProperty<T> {
        try XRackProperty(self, property, decode: decode)
    }

    public func bindMutable<T: Equatable & Sendable>(_ property: String,
        decode: @escaping (XRackValue) throws -> T, encode: @escaping (T) -> XRackValue
    ) throws -> XRackMutableProperty<T> {
        try XRackMutableProperty(self, property, decode: decode, encode: encode)
    }

    public func watch<T: Equatable & Sendable>(_ property: String, emitInitial: Bool = true,
        decode: @escaping @MainActor @Sendable (XRackValue) throws -> T
    ) -> XRackPropertyChanges<T> {
        XRackPropertyChanges { [weak self] output in
            guard let self, !Task.isCancelled else {
                output.finish()
                return
            }
            let id = UUID()
            let observation = PropertyObservation(self, property, { sample in
                output.yield(try decode(sample))
            }, failure: { output.finish(throwing: $0) })
            do {
                try observation.start(self, emitInitial: emitInitial)
                streams[id] = PropertyStream(observation) { output.finish() }
                output.onTermination = { [weak self] _ in
                    Task { @MainActor [weak self] in
                        self?.streams.removeValue(forKey: id)?.observation.disconnect()
                    }
                }
            } catch {
                output.finish(throwing: error)
            }
        }
    }

    public func recordModel(_ property: String) throws -> XRackRecordModel {
        let model = XRackRecordModel(self, property: property)
        _ = try model.count()
        return model
    }

    fileprivate func requestFrames() {
        for view in views.allObjects { view.requestFrame() }
    }

    func attach(_ view: XRackView) { views.add(view) }
    func detach(_ view: XRackView) { views.remove(view) }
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

/// Keep this object in the model that owns the XRack component. A SwiftUI
/// view can observe its value with @ObservedObject.
@MainActor public class XRackProperty<T: Equatable & Sendable>: ObservableObject {
    @Published public private(set) var value: T
    @Published public fileprivate(set) var lastError: Error?
    fileprivate let owner: XRackComponent
    fileprivate let key: String
    fileprivate let decode: (XRackValue) throws -> T
    private let observation: PropertyObservation

    fileprivate init(_ owner: XRackComponent, _ key: String, decode: @escaping (XRackValue) throws -> T) throws {
        self.owner = owner
        self.key = key
        self.decode = decode
        var publish: ((T) -> Void)?
        var fail: ((Error) -> Void)?
        // Compare with the current native value. A local write and a revert
        // in one turn can leave XRack equal to the last delivered snapshot.
        let observation = PropertyObservation(owner, key, { sample in
            publish?(try decode(sample))
        }, distinct: false, failure: { fail?($0) })
        self.observation = observation
        value = try decode(observation.start(owner, emitInitial: false))
        publish = { [weak self] in self?.accept($0) }
        fail = { [weak self] in self?.lastError = $0 }
    }

    fileprivate func accept(_ sample: T) {
        if value != sample { value = sample }
        if lastError != nil { lastError = nil }
    }
}

@MainActor public final class XRackMutableProperty<T: Equatable & Sendable>: XRackProperty<T> {
    private let encode: (T) -> XRackValue

    fileprivate init(_ owner: XRackComponent, _ key: String,
        decode: @escaping (XRackValue) throws -> T, encode: @escaping (T) -> XRackValue
    ) throws {
        self.encode = encode
        try super.init(owner, key, decode: decode)
    }

    public func write(_ input: T) throws {
        do {
            let current = try decode(owner.value(key))
            if current == input {
                accept(current)
            } else {
                try owner.set(key, to: encode(input))
                accept(try decode(owner.value(key)))
            }
        } catch {
            lastError = error
            throw error
        }
    }

    /// Failed edits keep the previous value and publish the failure to lastError.
    public var binding: Binding<T> {
        Binding(get: { self.value }, set: { try? self.write($0) })
    }
}

/// A cold property sequence. Each iterator buffers only the latest pending
/// value. The sequence itself does not retain the component.
public struct XRackPropertyChanges<Element: Equatable & Sendable>: AsyncSequence, Sendable {
    fileprivate typealias Stream = AsyncThrowingStream<Element, Error>
    fileprivate typealias Start = @MainActor @Sendable (Stream.Continuation) -> Void
    private let start: Start

    fileprivate init(_ start: @escaping Start) { self.start = start }

    public func makeAsyncIterator() -> Iterator { Iterator(start) }

    public struct Iterator: AsyncIteratorProtocol {
        private var start: Start?
        private var buffer: Stream.Iterator?
        private var previous: Element?

        fileprivate init(_ start: @escaping Start) { self.start = start }

        public mutating func next() async throws -> Element? {
            if Task.isCancelled {
                start = nil
                buffer = nil
                return nil
            }
            if let start {
                self.start = nil
                let pair = Stream.makeStream(bufferingPolicy: .bufferingNewest(1))
                buffer = pair.stream.makeAsyncIterator()
                await start(pair.continuation)
            }
            // Conflation can turn A, B, A into two consecutive copies of A.
            while let value = try await buffer?.next() {
                if Task.isCancelled { break }
                if previous != value {
                    previous = value
                    return value
                }
            }
            buffer = nil
            return nil
        }
    }
}

/// Releasing the component finishes pending reads, even for constant
/// properties with no dependencies that could wake the observer.
@MainActor private final class PropertyStream {
    let observation: PropertyObservation
    private let finish: @Sendable () -> Void
    init(_ observation: PropertyObservation, finish: @escaping @Sendable () -> Void) {
        self.observation = observation
        self.finish = finish
    }
    deinit { finish() }
}

@MainActor fileprivate final class PropertyObservation {
    // Rust owns the wake context. A weak reference lets cancellation release
    // the observer and makes already queued notifications harmless.
    @MainActor private final class Wake {
        weak var observation: PropertyObservation?
        init(_ observation: PropertyObservation) { self.observation = observation }
    }

    private weak var owner: XRackComponent?
    private let property: String
    private let handler: (XRackValue) throws -> Void
    private let distinct: Bool
    private let failure: ((Error) -> Void)?
    private var last: XRackValue?
    private var token: NativeHandle?
    var isConnected: Bool { owner != nil && token != nil }

    init(_ owner: XRackComponent, _ property: String, _ handler: @escaping (XRackValue) throws -> Void,
         distinct: Bool = true,
         failure: ((Error) -> Void)? = nil) {
        self.owner = owner
        self.property = property
        self.handler = handler
        self.distinct = distinct
        self.failure = failure
    }

    @discardableResult
    func start(_ owner: XRackComponent, emitInitial: Bool) throws -> XRackValue {
        let context = Unmanaged.passRetained(Wake(self)).toOpaque()
        let pointer = withBytes(property) { key in
            xrack_observe(owner.pointer, key, { raw in
                guard let raw else { return }
                let wake = Unmanaged<Wake>.fromOpaque(raw).takeUnretainedValue()
                DispatchQueue.main.async { wake.observation?.deliver() }
            }, context, { raw in
                if let raw { Unmanaged<Wake>.fromOpaque(raw).release() }
            })
        }
        guard let pointer else { throw XRackError.runtime() }
        let token = NativeHandle(pointer) { xrack_observation_drop($0) }
        self.token = token
        let initial = try read(token)
        if distinct { last = initial }
        if emitInitial { try handler(initial) }
        return initial
    }

    func disconnect() { token = nil }

    private func read(_ token: NativeHandle) throws -> XRackValue {
        guard let value = xrack_observation_read(token.pointer) else { throw XRackError.runtime() }
        defer { xrack_value_drop(value) }
        return try XRackValue(value)
    }

    private func deliver() {
        guard let owner, let token else { return }
        do {
            let value = try read(token)
            guard isConnected, !distinct || last != value else { return }
            if distinct { last = value }
            try handler(value)
        } catch {
            disconnect()
            if let failure {
                failure(error)
            } else if let report = owner.onObservationError {
                report(property, error)
            } else {
                NSLog("XRack observation failed for %@: %@", property, error.localizedDescription)
            }
        }
    }
}

/// A main-thread subscription that disconnects when released.
@MainActor public final class XRackConnection {
    private var token: NativeHandle?
    private var observation: PropertyObservation?
    fileprivate init(_ observation: PropertyObservation) { self.observation = observation }
    fileprivate init(_ pointer: OpaquePointer) {
        token = NativeHandle(pointer) { xrack_disconnect($0) }
    }
    public var isConnected: Bool {
        if let observation { return observation.isConnected }
        guard let token else { return false }
        return xrack_connection_active(token.pointer) != 0
    }
    public func disconnect() {
        observation?.disconnect()
        observation = nil
        token = nil
    }
}
