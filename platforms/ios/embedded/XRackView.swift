import QuartzCore
import UIKit
import XRackMobileCore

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

/// System touch feedback associated with a user interaction.
public enum XRackHapticFeedback: UInt32 {
    case selection = 0, lightImpact, mediumImpact, heavyImpact, success, warning, error
}

/// A native WebKit overlay anchored to an XRack layout rectangle.
@MainActor
public final class XRackAnchoredWebView {
    fileprivate let anchor: String
    private weak var owner: XRackView?
    private var native: NativeHandle?

    public private(set) var isVisible = false
    public private(set) var lastError: XRackError?

    fileprivate init(owner: XRackView, anchor: String, url: URL, enableMessages: Bool) throws {
        self.anchor = anchor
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
    private var nativeViews: [XRackNativeView] = []
    public var frameProfiler: XRackFrameProfiler?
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
        private weak var parentPop: UIGestureRecognizer?
        private weak var contentPop: UIGestureRecognizer?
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

        private func installNavigationPriority() {
            // UIKit can start its own pop before asking the child's delegate
            // about conflicts. Establish the ordering before the next touch.
            var responder: UIResponder? = view
            while let current = responder {
                if let controller = current as? UIViewController,
                   let navigation = (controller as? UINavigationController) ?? controller.navigationController {
                    if let pop = navigation.interactivePopGestureRecognizer, parentPop !== pop {
                        pop.require(toFail: recognizer)
                        parentPop = pop
                    }
                    #if compiler(>=6.2)
                    if #available(iOS 26.0, *),
                       let pop = navigation.interactiveContentPopGestureRecognizer, contentPop !== pop {
                        pop.require(toFail: recognizer)
                        contentPop = pop
                    }
                    #endif
                    return
                }
                responder = current.next
            }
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
            installNavigationPriority()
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
        for overlay in nativeViews { overlay.close() }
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

    func contentSize(fitting bounds: CGSize) -> CGSize? {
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
        guard !nativeViews.contains(where: { $0.anchor == anchor }) else {
            throw XRackError(message: "Native view already occupies the anchor.")
        }
        let web = try XRackAnchoredWebView(owner: self, anchor: anchor, url: url, enableMessages: enableMessages)
        webViews.append(web)
        requestFrame()
        return web
    }

    fileprivate func removeWebView(_ web: XRackAnchoredWebView) { webViews.removeAll { $0 === web } }

    public func attachNativeView(anchor: String, create: (XRackView) throws -> XRackNativeContent) throws -> XRackNativeView {
        guard !anchor.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !nativeViews.contains(where: { $0.anchor == anchor }),
              !webViews.contains(where: { $0.anchor == anchor }) else {
            throw XRackError(message: "Expected an unused native view anchor.")
        }
        let current = component
        let content = try create(self)
        guard component === current, !nativeViews.contains(where: { $0.anchor == anchor }),
              !webViews.contains(where: { $0.anchor == anchor }) else {
            content.onClose()
            throw XRackError(message: "Host changed while creating a native view.")
        }
        let overlay = try XRackNativeView(owner: self, anchor: anchor, content: content)
        nativeViews.append(overlay)
        requestFrame()
        return overlay
    }

    func removeNativeView(_ view: XRackNativeView) { nativeViews.removeAll { $0 === view } }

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

    func invalidateFileDrags() {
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
                for overlay in nativeViews { overlay.suspend() }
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
        for overlay in nativeViews { overlay.suspend() }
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
        let profiler = frameProfiler
        let before = submittedFrameCount
        let started = profiler == nil ? 0 : CACurrentMediaTime()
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
            let result: Int32
            if let profiler {
                result = profiler.stages.withUnsafeMutableBufferPointer { stages in
                    xrack_view_profile_display_frame(view, force ? 1 : 0, &submitted, stages.baseAddress, stages.count)
                }
            } else {
                result = xrack_view_display_frame(view, force ? 1 : 0, &submitted)
            }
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
                    for overlay in nativeViews {
                        guard native === handle, attached, !isHidden else { return }
                        overlay.synchronize(view)
                    }
                }
                guard native === handle, attached else { return }
                profiler?.record(milliseconds: (CACurrentMediaTime() - started) * 1000, submitted: submittedFrameCount > before)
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
                if let scroll, let window {
                    let origin = convert(scroll.originInWindow, from: window)
                    position.x += bounds.minX - origin.x
                    position.y += bounds.minY - origin.y
                }
                if phase == .end && scroll?.sharing == true {
                    // The final event may carry distance since the last move.
                    _ = deliverTouch(handle, phase: .move, id: id, at: position, timestamp: touch.timestamp)
                    sendParentScroll(handle, id: id)
                }
                guard native === handle, attached else { break }
                let velocity = deliverTouch(handle, phase: phase, id: id, at: position, timestamp: touch.timestamp)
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
                    if scroll?.sharing == true && velocity != .zero {
                        scrollParent?.flingFromChild(self, velocity: velocity)
                    }
                    if scroll?.id == id { parentScrollContact = nil }
                    if scrollTouches.remove(id) != nil && scrollTouches.isEmpty {
                        finishParentScroll()
                    }
                }
            }
        }
        requestFrame()
    }

    private func deliverTouch(
        _ handle: NativeHandle, phase: TouchPhase, id: UInt64, at position: CGPoint, timestamp: TimeInterval
    ) -> CGPoint {
        var vx: Float = 0, vy: Float = 0
        let age = max(0, CACurrentMediaTime() - timestamp)
        let result = xrack_view_touch_sample(handle.pointer, phase.rawValue, id,
            Float(position.x), Float(position.y), age, &vx, &vy)
        guard result >= 0, native === handle, attached else { return .zero }
        switch xrack_view_take_touch_keyboard_request(handle.pointer) {
        case 1: dismissKeyboardForScroll()
        case 2: editor.showKeyboardAfterScroll()
        default: break
        }
        return CGPoint(x: CGFloat(vx), y: CGFloat(vy))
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
        let pasteboard = UIPasteboard.general
        var result: String?
        var markup = ""
        if let text = request.text {
            defer {
                xrack_value_drop(text)
                if let html = request.html { xrack_value_drop(html) }
            }
            var bytes = xrack_bytes()
            if xrack_read_string(text, &bytes) == 0 {
                let plain = decodeBytes(bytes)
                if let html = request.html, xrack_read_string(html, &bytes) == 0 {
                    pasteboard.items = [["public.utf8-plain-text": Data(plain.utf8),
                                         "public.html": Data(decodeBytes(bytes).utf8)]]
                } else {
                    pasteboard.string = plain
                }
                result = ""
            }
        } else {
            let revision = pasteboard.changeCount
            result = pasteboard.string
            if request.wants_html != 0, result != nil,
               let data = pasteboard.data(forPasteboardType: "public.html"), data.count <= 1024 * 1024,
               pasteboard.changeCount == revision {
                markup = String(data: data, encoding: .utf8) ?? ""
            }
        }
        let changed = withBytes(result ?? "") { plain in
            withBytes(markup) { html in
                xrack_view_finish_clipboard(view, request.id, result == nil ? 0 : 1, plain, html)
            }
        }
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
