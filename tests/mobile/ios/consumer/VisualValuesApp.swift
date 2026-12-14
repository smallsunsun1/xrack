import ConsumerUI
import UIKit
import XRackMobile

@main
@MainActor
final class ConsumerApp: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication, configurationForConnecting session: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = VisualValuesScene.self
        return configuration
    }
}

@MainActor
final class VisualValuesScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var ui: XRackUI.VisualValuesConsumer?
    private let sampleColor = XRackColor(red: 0xe9, green: 0x51, blue: 0x25, alpha: 0x80)
    private let sampleWidth = XRackLength(pixels: 143.625)
    private let style = XRackUI.VisualStyle(accent: XRackColor(rgba: 0x256bc8f4), spacing: XRackLength(pixels: 101.5))

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do { try open(restoring: nil) }
        catch { displayError(error) }
        window.makeKeyAndVisible()
    }

    private func open(restoring: Data?) throws {
        guard let module = UIResources.module, let metadata = UIResources.interface else {
            throw CocoaError(.fileNoSuchFile)
        }
        let ui = try XRackUI.VisualValuesConsumer(module: module, interface: metadata, restoring: restoring)
        self.ui = ui
        try ui.onApplyValues { [weak self] in
            guard let self, let ui = self.ui else { return }
            try ui.setSampleColor(sampleColor)
            try ui.setSampleWidth(sampleWidth)
            try ui.setPalette(style)
            try checkValues(ui)
            try ui.setHostStatus("Host values applied")
        }
        try ui.onRestoreValues { [weak self] in
            guard let self, let ui = self.ui else { return }
            let snapshot = try ui.component.saveState(["sample-color", "sample-width", "palette"])
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    try open(restoring: snapshot)
                    guard let current = self.ui else { return }
                    try checkValues(current)
                    try current.setHostStatus("Host values restored")
                } catch {
                    displayError(error)
                }
            }
        }
        try ui.onReportStyle { [weak self] value in
            guard let self, let ui = self.ui else { return }
            precondition(value == style)
            try ui.setHostStatus("Host callback received style")
        }
        window?.rootViewController = XRackViewController(component: ui.component)
    }

    private func checkValues(_ ui: XRackUI.VisualValuesConsumer) throws {
        let color = try ui.getSampleColor()
        let pixels = try ui.getSampleWidth()
        let palette = try ui.getPalette()
        let echo = try ui.invokeEchoStyle(style)
        precondition(color.rgba == 0xe9512580 && pixels == sampleWidth && palette == style && echo == style)
    }

    private func displayError(_ error: Error) {
        let status = UILabel()
        status.numberOfLines = 0
        status.text = error.localizedDescription
        let controller = UIViewController()
        controller.view = status
        window?.rootViewController = controller
    }
}
