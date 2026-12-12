import UIKit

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
