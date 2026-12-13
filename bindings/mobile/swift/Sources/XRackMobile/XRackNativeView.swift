import UIKit
import XRackMobileCore

/// Return a fresh UIView on each mount. Stop capture and other device work when hidden.
@MainActor
public struct XRackNativeContent {
    public let view: UIView
    let onVisibility: (Bool) -> Void
    let onClose: () -> Void

    public init(_ view: UIView, onVisibility: @escaping (Bool) -> Void = { _ in },
                onClose: @escaping () -> Void = {}) {
        self.view = view
        self.onVisibility = onVisibility
        self.onClose = onClose
    }
}

/// Providers are scoped to the registry owned by an application or scene.
@MainActor
public final class XRackNativeViews {
    private var providers: [String: (XRackView) throws -> XRackNativeContent] = [:]
    public init() {}

    public func register(_ name: String, create: @escaping (XRackView) throws -> XRackNativeContent) throws {
        guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, providers[name] == nil else {
            throw XRackError(message: "Expected a unique native view provider.")
        }
        providers[name] = create
    }

    public func mount(_ host: XRackView, anchor: String, provider: String) throws -> XRackNativeView {
        guard let create = providers[provider] else {
            throw XRackError(message: "Unknown native view provider: \(provider)")
        }
        return try host.attachNativeView(anchor: anchor, create: create)
    }
}

@MainActor
public final class XRackNativeView {
    private weak var owner: XRackView?
    let anchor: String
    private var content: XRackNativeContent?
    private let viewport = UIView()
    private var coordinates = [Float](repeating: 0, count: 8)
    public private(set) var isVisible = false
    public var isClosed: Bool { content == nil }

    init(owner: XRackView, anchor: String, content: XRackNativeContent) throws {
        guard content.view !== owner, content.view.superview == nil else {
            throw XRackError(message: "Return a fresh, unparented native view.")
        }
        self.owner = owner
        self.anchor = anchor
        self.content = content
        viewport.isHidden = true
        viewport.clipsToBounds = true
        viewport.addSubview(content.view)
        owner.addSubview(viewport)
    }

    func synchronize(_ pointer: OpaquePointer) {
        guard let content, let owner, owner.window != nil else { return }
        let result = withBytes(anchor) { name in
            coordinates.withUnsafeMutableBufferPointer { buffer in
                xrack_ios_native_view_region(pointer, name, buffer.baseAddress, buffer.count)
            }
        }
        guard result == 1 else { suspend(); return }
        let clip = CGRect(x: CGFloat(coordinates[4]), y: CGFloat(coordinates[5]),
                          width: CGFloat(coordinates[6]), height: CGFloat(coordinates[7]))
        let frame = CGRect(x: CGFloat(coordinates[0]) - clip.minX, y: CGFloat(coordinates[1]) - clip.minY,
                           width: CGFloat(coordinates[2]), height: CGFloat(coordinates[3]))
        if viewport.frame != clip { viewport.frame = clip }
        if content.view.frame != frame { content.view.frame = frame }
        if !isVisible {
            isVisible = true
            viewport.isHidden = false
            content.onVisibility(true)
        }
    }

    func suspend() {
        guard let content, isVisible else { return }
        isVisible = false
        content.view.endEditing(true)
        viewport.isHidden = true
        content.onVisibility(false)
    }

    public func close() {
        guard let content else { return }
        self.content = nil
        owner?.removeNativeView(self)
        let wasVisible = isVisible
        isVisible = false
        content.view.endEditing(true)
        viewport.removeFromSuperview()
        content.view.removeFromSuperview()
        if wasVisible { content.onVisibility(false) }
        content.onClose()
    }
}
