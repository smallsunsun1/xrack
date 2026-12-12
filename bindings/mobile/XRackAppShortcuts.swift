import UIKit

public struct XRackAppShortcut: Sendable {
    public var id: String
    public var title: String
    public var route: String
    public var subtitle: String?

    public init(id: String, title: String, route: String, subtitle: String? = nil) {
        self.id = id
        self.title = title
        self.route = route
        self.subtitle = subtitle
    }
}

/// Dynamic actions on the app's Home Screen icon.
@MainActor
public enum XRackAppShortcuts {
    private static let routeKey = "dev.xrack.route"

    public enum Error: LocalizedError {
        case invalidItem
        case invalidRoute

        public var errorDescription: String? {
            switch self {
            case .invalidItem: "Give each shortcut a unique, nonempty ID and a title."
            case .invalidRoute: "A shortcut requires an absolute app link."
            }
        }
    }

    /// Replace the app's dynamic actions as one snapshot.
    public static func replace(_ actions: [XRackAppShortcut]) throws {
        var ids = Set<String>()
        let items = try actions.map { action in
            guard !action.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  !action.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  ids.insert(action.id).inserted else { throw Error.invalidItem }
            guard let route = XRackAppLinks.parseAbsoluteURL(action.route) else { throw Error.invalidRoute }
            return UIApplicationShortcutItem(type: action.id, localizedTitle: action.title,
                localizedSubtitle: action.subtitle, icon: nil, userInfo: [routeKey: route.absoluteString as NSString])
        }
        UIApplication.shared.shortcutItems = items
    }

    /// Extract the route delivered to an existing scene on a shortcut activation.
    public static func route(from item: UIApplicationShortcutItem) -> URL? {
        guard let route = item.userInfo?[routeKey] as? String else { return nil }
        return XRackAppLinks.parseAbsoluteURL(route)
    }
}
