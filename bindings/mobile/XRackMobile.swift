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
    private let native: OpaquePointer
    public let files: [URL]

    private init(_ native: OpaquePointer, files: [URL]) {
        self.native = native
        self.files = files
    }

    /// Copy the file URLs supplied to the host's scene delegate on a worker.
    public static func copy(from urls: [URL], maxTotalBytes: UInt64) async throws -> XRackOpenedDocuments {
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

/// A value shared by the component and its native host. Collections carry their XRack type.
public indirect enum XRackValue: Equatable, Sendable {
    case bool(Bool)
    case int(Int64)
    case float(Double)
    case string(String)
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

/// A UIKit view that presents XRack directly to a Metal drawable.
@MainActor
public final class XRackView: UIView {
    public override class var layerClass: AnyClass { CAMetalLayer.self }

    public private(set) var component: XRackComponent
    public private(set) var lastRenderError: XRackError?
    public var onFirstFrame: (() -> Void)?
    public var onRenderError: ((XRackError) -> Void)?

    private var native: NativeHandle?
    private var frameRequest: DispatchWorkItem?
    private var attached = false
    private var presented = false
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
        // Keep UIKit's menu gestures off the view that receives selection-handle touches.
        textMenuHost.isUserInteractionEnabled = false
        textMenuHost.accessibilityElementsHidden = true
        addSubview(textMenuHost)
        textMenuHost.addInteraction(editMenu)
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(editingHold(_:)))
        hold.cancelsTouchesInView = false
        addGestureRecognizer(hold)
        editor.onEdit = { [weak self] in self?.editText($0, value: $1, selection: $2, marked: $3) }
        editor.onSubmit = { [weak self] in self?.submitText() }
        editor.onHardwarePress = { [weak self] press, phase in self?.routeHardwarePress(press, phase) == true }
        for notification in [UIScene.didActivateNotification, UIApplication.didBecomeActiveNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(hostDidActivate(_:)),
                name: notification, object: nil)
        }
        for notification in [UIScene.willDeactivateNotification, UIApplication.willResignActiveNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(hostWillDeactivate(_:)),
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
        self.component.detach(self)
        detach()
        self.component = component
        native = nil
        configured = nil
        appearanceDirty = true
        presented = false
        if window != nil { component.attach(self) }
        requestFrame()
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

    /// Request a frame after the host changes the component's properties.
    public func requestFrame() { scheduleFrame(after: 0) }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            component.detach(self)
            detach()
        } else {
            component.attach(self)
            if isHostActive { activate() } else { deactivate() }
        }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        accessibilityHost.frame = bounds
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
        requestFrame()
    }

    private var isHostActive: Bool {
        guard let window else { return false }
        if let scene = window.windowScene {
            return scene.activationState == .foregroundActive
        }
        return UIApplication.shared.applicationState == .active
    }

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
        if notificationIsForHost(notification) { activate() }
    }

    @objc private func hostWillDeactivate(_ notification: Notification) {
        if notificationIsForHost(notification) { deactivate() }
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
        xrack_component_refresh_ios_languages(component.pointer)
        setInputActive(acceptsWindowInput)
        appearanceChanged()
    }

    private func deactivate() {
        frameRequest?.cancel()
        frameRequest = nil
        setInputActive(false)
    }

    private func setInputActive(_ active: Bool) {
        if let native { _ = xrack_view_focus(native.pointer, active ? 1 : 0) }
        if !active {
            heldHardwareKeys.removeAll()
            if isFirstResponder { resignFirstResponder() }
            closeTextMenu()
            keyboardBounds = nil
            keyboardScreen = nil
            editor.sync(nil)
        }
    }

    private func detach() {
        deactivate()
        if attached, let native { _ = xrack_view_set_metal_layer(native.pointer, nil) }
        attached = false
    }

    private func scheduleFrame(after delay: Double) {
        guard isHostActive else { return }
        frameRequest?.cancel()
        let request = DispatchWorkItem { [weak self] in self?.drawFrame() }
        frameRequest = request
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: request)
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
    }

    private func drawFrame() {
        frameRequest = nil
        guard isHostActive else { return }
        do throws(XRackError) {
            guard let handle = try ensureSurface() else { return }
            let component = component
            let view = handle.pointer
            try syncAppearance(view)
            let result = xrack_view_present(view)
            guard native === handle, attached else { return }
            if xrack_check_events(component.pointer) != 0 { throw XRackError.runtime() }
            switch result {
            case 0:
                lastRenderError = nil
                var delay: Double = 0
                if xrack_view_next_frame(view, &delay) == 1 && delay.isFinite {
                    scheduleFrame(after: max(delay, 0.001))
                }
                syncEditor(view)
                if let textMenu, xrack_view_text_menu_is_current(view, textMenu.session) != 1 {
                    closeTextMenu()
                }
                var updatedMenu = xrack_text_menu()
                if xrack_view_take_text_menu(view, &updatedMenu) == 1 { presentTextMenu(updatedMenu) }
                syncClipboard(view)
                if !presented {
                    presented = true
                    onFirstFrame?()
                }
            case 1:
                scheduleFrame(after: 0.016)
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
        for touch in touches.sorted(by: { $0.timestamp < $1.timestamp }) {
            // A callback may replace the view's component during delivery.
            guard native === handle, attached else { break }
            let position = touch.location(in: self)
            if touch.type == .indirectPointer {
                _ = xrack_view_pointer(handle.pointer, phase.mousePhase, Float(position.x), Float(position.y))
            } else {
                let id = UInt64(UInt(bitPattern: ObjectIdentifier(touch)))
                _ = xrack_view_touch(handle.pointer, phase.rawValue, id, Float(position.x), Float(position.y))
            }
        }
        requestFrame()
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
                     keyboard: output.keyboard, multiline: output.multiline != 0)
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

    private func submitText() {
        guard let native else { return }
        withBytes("Enter") { key in
            _ = xrack_view_key(native.pointer, key, xrack_bytes(), 0, 1, 0)
        }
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
    }

    var onEdit: ((State, String, NSRange, NSRange?) -> (accepted: Bool, state: State?)?)?
    var onSubmit: (() -> Void)?
    var onHardwarePress: ((UIPress, HardwarePressPhase) -> Bool)?
    private var state: State?
    private var synchronizing = false
    private var inputDepth = 0
    private var pendingNativeEdit: DispatchWorkItem?
    private var engineSelectionSession: UInt64?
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
        synchronizing = true
        defer { synchronizing = false }
        guard let next else {
            markedInput = nil
            engineSelectionSession = nil
            if markedTextRange != nil { unmarkText() }
            if isFirstResponder { resignFirstResponder() }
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
            autocorrectionType = next.keyboard == 1 ? .no : .default
            returnKeyType = next.keyboard == 4 ? .search : next.multiline ? .default : .done
        }
        if text != next.text { text = next.text }
        let selection = nativeSelection(next.selection)
        if selectedRange != selection { selectedRange = selection }
        if changed {
            if isFirstResponder { reloadInputViews() } else { becomeFirstResponder() }
        }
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
        if pendingNativeEdit != nil { publish() }
        onSubmit?()
        return false
    }

    private func enqueueNativeEdit() {
        guard !synchronizing, inputDepth == 0, pendingNativeEdit == nil else { return }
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

/// Hosts an XRack view and provides UIKit's system bar preferences.
/// Use it as a window's root controller, or forward those preferences from its parent.
@MainActor
public final class XRackViewController: UIViewController {
    public let xrackView: XRackView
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
    private let component: XRackComponent
    public init(_ component: XRackComponent) { self.component = component }
    public func makeUIView(context: Context) -> XRackView { XRackView(component: component) }
    public func updateUIView(_ view: XRackView, context: Context) {
        view.setComponent(component)
        view.requestFrame()
    }
}
