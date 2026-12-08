import UIKit

public enum XRackApplicationState: String, Sendable {
    case active
    case inactive
    case background

    fileprivate init(_ state: UIScene.ActivationState) {
        switch state {
        case .foregroundActive: self = .active
        case .foregroundInactive: self = .inactive
        case .background, .unattached: self = .background
        @unknown default: self = .background
        }
    }
}

/// Observes one window scene, including when several scenes of the app are open.
@MainActor public final class XRackApplicationLifecycle: NSObject {
    public private(set) var state: XRackApplicationState
    public let updates: AsyncStream<XRackApplicationState>

    var onBackground: (() -> Void)?
    var onActive: (() -> Void)?
    var onClosed: (() -> Void)?
    private weak var scene: UIWindowScene?
    private let continuation: AsyncStream<XRackApplicationState>.Continuation

    public init(scene: UIWindowScene) {
        self.scene = scene
        state = XRackApplicationState(scene.activationState)
        let stream = AsyncStream<XRackApplicationState>.makeStream(bufferingPolicy: .bufferingNewest(1))
        updates = stream.stream
        continuation = stream.continuation
        super.init()
        continuation.yield(state)

        for event in [UIScene.didActivateNotification, UIScene.willDeactivateNotification,
                      UIScene.willEnterForegroundNotification, UIScene.didEnterBackgroundNotification,
                      UIScene.didDisconnectNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(sceneChanged(_:)), name: event, object: nil)
        }
        NotificationCenter.default.addObserver(self, selector: #selector(windowBecameKey(_:)),
            name: UIWindow.didBecomeKeyNotification, object: nil)
    }

    /// Stops observation and ends the stream.
    public func cancel() {
        onBackground = nil
        onActive = nil
        NotificationCenter.default.removeObserver(self)
        continuation.finish()
        let notify = onClosed
        onClosed = nil
        notify?()
    }

    deinit { continuation.finish() }

    @objc private func sceneChanged(_ event: Notification) {
        guard let scene, event.object as? UIWindowScene === scene else { return }
        let next: XRackApplicationState
        switch event.name {
        case UIScene.didActivateNotification: next = .active
        case UIScene.willDeactivateNotification, UIScene.willEnterForegroundNotification: next = .inactive
        case UIScene.didEnterBackgroundNotification, UIScene.didDisconnectNotification: next = .background
        default: return
        }
        if next != state {
            state = next
            continuation.yield(next)
            if next == .background { onBackground?() }
        }
        if next == .active { onActive?() }
        if event.name == UIScene.didDisconnectNotification { cancel() }
    }

    @objc private func windowBecameKey(_ event: Notification) {
        guard let scene, let window = event.object as? UIWindow,
              window.windowScene === scene, scene.activationState == .foregroundActive else { return }
        onActive?()
    }
}

/// Latest system settings reported while a window scene is active.
@MainActor public final class XRackSceneObservation<Value: Equatable & Sendable> {
    public let updates: AsyncStream<Value>
    private let lifecycle: XRackApplicationLifecycle
    private let continuation: AsyncStream<Value>.Continuation
    private let read: @MainActor () async -> Value?
    private var onCancel: (() -> Void)?
    private var pending: Task<Void, Never>?
    private var latest: Value?
    private var finished = false

    init(scene: UIWindowScene, onCancel: (() -> Void)? = nil, read: @escaping @MainActor () async -> Value?) {
        lifecycle = XRackApplicationLifecycle(scene: scene)
        let stream = AsyncStream<Value>.makeStream(bufferingPolicy: .bufferingNewest(1))
        updates = stream.stream
        continuation = stream.continuation
        self.read = read
        self.onCancel = onCancel
        lifecycle.onActive = { [weak self] in self?.refresh() }
        lifecycle.onClosed = { [weak self] in self?.finish() }
        continuation.onTermination = { [weak self] _ in Task { @MainActor in self?.cancel() } }
        refresh()
    }

    func refresh() {
        guard !finished, lifecycle.state == .active else { return }
        pending?.cancel()
        pending = Task { @MainActor [weak self, read] in
            guard let value = await read(), !Task.isCancelled, let self,
                  !finished, lifecycle.state == .active, latest != value else { return }
            latest = value
            continuation.yield(value)
        }
    }

    /// End the observation and release its system listeners.
    public func cancel() {
        lifecycle.cancel()
        finish()
    }

    private func finish() {
        guard !finished else { return }
        finished = true
        pending?.cancel()
        pending = nil
        let cleanup = onCancel
        onCancel = nil
        cleanup?()
        continuation.finish()
    }

    deinit {
        pending?.cancel()
        continuation.finish()
    }
}
