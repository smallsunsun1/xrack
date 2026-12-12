import UIKit

/// System link handoff for an application embedding XRack.
@MainActor
public enum XRackAppLinks {
    public enum Error: LocalizedError {
        case invalidURL

        public var errorDescription: String? {
            "Provide an absolute external URL with whitespace and controls encoded."
        }
    }

    private static let reservedSchemes: Set<String> = [
        "file", "content", "intent", "android-app", "javascript", "data", "blob",
    ]

    /// Returns whether iOS accepted the launch. Call from a user interaction.
    public static func openExternalURL(_ value: String) async throws -> Bool {
        guard let external = parseAbsoluteURL(value) else { throw Error.invalidURL }
        return await UIApplication.shared.open(external)
    }

    /// Opens system settings for the host's own application.
    public static func openAppSettings() async -> Bool {
        guard let url = URL(string: UIApplication.openSettingsURLString) else { return false }
        return await UIApplication.shared.open(url)
    }

    /// Read the link that connected this scene, including a browsing user activity.
    public static func incomingURLs(from options: UIScene.ConnectionOptions) -> [URL] {
        let shortcut = options.shortcutItem.flatMap { XRackAppShortcuts.route(from: $0) }
        return Array(Set(incomingURLs(from: options.urlContexts)
            + options.userActivities.compactMap { incomingURL(from: $0) } + [shortcut].compactMap { $0 }))
            .sorted { $0.absoluteString < $1.absoluteString }
    }

    /// Read the links delivered to an existing scene.
    public static func incomingURLs(from contexts: Set<UIOpenURLContext>) -> [URL] {
        Array(Set(contexts.compactMap { incomingURL($0.url) }))
            .sorted { $0.absoluteString < $1.absoluteString }
    }

    /// Read a universal link delivered by the system as a browsing activity.
    public static func incomingURL(from activity: NSUserActivity) -> URL? {
        guard activity.activityType == NSUserActivityTypeBrowsingWeb, let url = activity.webpageURL,
              url.scheme?.lowercased() == "https" || url.scheme?.lowercased() == "http" else { return nil }
        return incomingURL(url)
    }

    /// Accept a link from SwiftUI's onOpenURL. The host still validates its own routes.
    public static func incomingURL(_ url: URL) -> URL? {
        guard let scheme = url.scheme?.lowercased(), !reservedSchemes.contains(scheme),
              url.baseURL == nil else { return nil }
        if (scheme == "https" || scheme == "http") && (url.host()?.isEmpty ?? true) { return nil }
        return url
    }

    static func parseAbsoluteURL(_ value: String) -> URL? {
        let excluded = CharacterSet.whitespacesAndNewlines.union(.controlCharacters)
        guard value.rangeOfCharacter(from: excluded) == nil,
              let url = URL(string: value, encodingInvalidCharacters: false) else { return nil }
        return incomingURL(url)
    }
}
