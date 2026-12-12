import SwiftUI
import UIKit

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
    private lazy var hosted: UIHostingController<SwiftUIScrollBody<Content>> = { @MainActor in
        UIHostingController(rootView: scrollBody())
    }()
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
