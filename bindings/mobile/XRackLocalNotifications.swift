import Foundation
import UserNotifications

/// System reminders for an app embedding XRack in its own UIKit or SwiftUI host.
public enum XRackLocalNotifications {
    public struct Request: Sendable {
        public let id: String
        public let title: String
        public let body: String
        public let route: String
        public let delay: TimeInterval

        public init(id: String, title: String, body: String, route: String = "", delay: TimeInterval = 0) {
            self.id = id
            self.title = title
            self.body = body
            self.route = route
            self.delay = delay
        }
    }

    public struct Activation: Sendable {
        public let id: String
        public let route: String
    }

    public enum Error: LocalizedError {
        case invalidRequest
        case disabled

        public var errorDescription: String? {
            switch self {
            case .invalidRequest: "A notification requires an ID, a title, and a finite nonnegative delay."
            case .disabled: "System notifications are disabled for this app."
            }
        }
    }

    private static let routeKey = "dev.xrack.platform.notification.route"

    public static func authorizationStatus() async -> UNAuthorizationStatus {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    public static func requestAuthorization() async throws -> Bool {
        try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
    }

    /// A pending reminder with the same ID is replaced. A zero delay requests immediate delivery.
    public static func schedule(_ request: Request) async throws {
        guard !request.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !request.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              request.delay.isFinite, request.delay >= 0 else { throw Error.invalidRequest }
        switch await authorizationStatus() {
        case .authorized, .provisional, .ephemeral: break
        default: throw Error.disabled
        }
        let content = UNMutableNotificationContent()
        content.title = request.title
        content.body = request.body
        content.sound = .default
        content.userInfo = [routeKey: request.route]
        let trigger = request.delay == 0 ? nil : UNTimeIntervalNotificationTrigger(
            timeInterval: max(1, request.delay), repeats: false
        )
        try await UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: request.id, content: content, trigger: trigger)
        )
    }

    /// Removes a pending reminder and any visible notification with this ID.
    public static func cancel(id: String) {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: [id])
        center.removeDeliveredNotifications(withIdentifiers: [id])
    }

    /// Call from the host's UNUserNotificationCenterDelegate when the user taps a reminder.
    public static func activation(from response: UNNotificationResponse) -> Activation? {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier else { return nil }
        let request = response.notification.request
        guard let route = request.content.userInfo[routeKey] as? String else { return nil }
        return Activation(id: request.identifier, route: route)
    }
}
