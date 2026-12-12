import ConsumerUI
import UIKit
import XRackMobile

@main
final class CalendarEditorApp: UIResponder, UIApplicationDelegate {}

@MainActor
final class ConsumerSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let interface = UIResources.interface else {
                throw CocoaError(.fileReadNoSuchFile)
            }
            let page = try XRackComponent(module: module, interface: interface, exportedName: "CalendarSample")
            let controller = XRackViewController(component: page)
            try page.on("edit-event") { [weak controller] page, arguments in
                guard let controller, case let .bool(allDay)? = arguments.first else { return nil }
                try page.set("editing", to: .bool(true))
                Task { @MainActor [weak controller, weak page] in
                    guard let controller, let page else { return }
                    let status: String
                    do {
                        let result = try await XRackCalendar.editEvent(Self.draft(allDay), from: controller)
                        status = result == .saved ? "Calendar event saved" : "Calendar editor canceled"
                    } catch {
                        status = error.localizedDescription
                    }
                    try? page.set("status", to: .string(status))
                    try? page.set("editing", to: .bool(false))
                }
                return nil
            }
            window.rootViewController = controller
        } catch {
            let label = UILabel()
            label.text = error.localizedDescription
            label.numberOfLines = 0
            let controller = UIViewController()
            controller.view = label
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    private static func draft(_ allDay: Bool) throws -> XRackCalendarEvent {
        if allDay {
            return try .allDay(
                title: "XRack field day", start: DateComponents(year: 2030, month: 6, day: 15),
                endExclusive: DateComponents(year: 2030, month: 6, day: 16),
                location: "Studio 2", notes: "Bring project notes."
            )
        }
        return try .timed(
            title: "XRack workshop", start: Date(timeIntervalSince1970: 1_907_755_200),
            end: Date(timeIntervalSince1970: 1_907_759_700),
            location: "Studio 2", notes: "Bring project notes."
        )
    }
}
