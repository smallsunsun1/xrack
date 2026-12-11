import Foundation
import UIKit
import UserNotifications

/// System reminders for an app embedding XRack in its own UIKit or SwiftUI host.
public enum XRackLocalNotifications {
    public struct Request: Sendable {
        public let id: String
        public let title: String
        public let body: String
        public let route: String
        public let delay: TimeInterval
        public let targetContentIdentifier: String?

        public init(id: String, title: String, body: String, route: String = "", delay: TimeInterval = 0) {
            self.init(id: id, title: title, body: body, route: route, delay: delay, targetContentIdentifier: nil)
        }

        public init(
            id: String, title: String, body: String, route: String = "", delay: TimeInterval = 0,
            targetContentIdentifier: String?
        ) {
            self.id = id
            self.title = title
            self.body = body
            self.route = route
            self.delay = delay
            self.targetContentIdentifier = targetContentIdentifier
        }
    }

    /// A foreground button that opens the supplied application route.
    public struct Action: Sendable {
        public let title: String
        public let route: String

        public init(title: String, route: String) {
            self.title = title
            self.route = route
        }
    }

    public struct Activation: Hashable, Sendable {
        public let id: String
        public let route: String
        public let deliveredAt: Date
        public let targetContentIdentifier: String?
    }

    /// Holds taps until the host has mounted the scene that will handle them.
    /// Use one queue per application and forward both notification delegate and scene connection responses.
    @MainActor
    public final class ActivationQueue {
        private struct Pending {
            let activation: Activation
            var sceneID: String?
        }

        private static let capacity = 32
        private var pending: [Pending] = []
        private var delivered: [Activation] = []

        public init() {}

        /// An explicit scene can claim a tap that was first received without a target.
        /// Returns true for a new tap or when an explicit scene claimed a pending tap.
        @discardableResult
        public func enqueue(_ activation: Activation, forScene sceneID: String? = nil) -> Bool {
            guard !delivered.contains(activation) else { return false }
            if let index = pending.firstIndex(where: { $0.activation == activation }) {
                guard pending[index].sceneID == nil, let sceneID else { return false }
                pending[index].sceneID = sceneID
                return true
            }
            if pending.count == Self.capacity { pending.removeFirst() }
            pending.append(Pending(activation: activation, sceneID: sceneID))
            return true
        }

        /// Pass true for untargeted taps only after the host has chosen a scene for them.
        public func take(forScene sceneID: String, includingUntargeted: Bool = false) -> [Activation] {
            var ready: [Activation] = []
            var waiting: [Pending] = []
            for item in pending {
                if item.sceneID == sceneID || (includingUntargeted && item.sceneID == nil) {
                    ready.append(item.activation)
                } else {
                    waiting.append(item)
                }
            }
            pending = waiting
            delivered.append(contentsOf: ready)
            if delivered.count > Self.capacity {
                delivered.removeFirst(delivered.count - Self.capacity)
            }
            return ready
        }
    }

    public struct Settings: Equatable, Sendable {
        public let authorization: UNAuthorizationStatus
        public let alerts: UNNotificationSetting
        public let sounds: UNNotificationSetting
        public let badges: UNNotificationSetting

        public var remindersEnabled: Bool {
            [.authorized, .provisional, .ephemeral].contains(authorization)
        }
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
    private static let actionPrefix = "dev.xrack.platform.notification.action/"
    private static let categoryPrefix = "dev.xrack.platform.notification.category/"
    @MainActor private static var categoryUpdate: Task<Void, Never>?
    @MainActor private static let settingsObservations = NSHashTable<XRackSceneObservation<Settings>>.weakObjects()

    public static func authorizationStatus() async -> UNAuthorizationStatus {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    public static func settings() async -> Settings {
        let value = await UNUserNotificationCenter.current().notificationSettings()
        return Settings(
            authorization: value.authorizationStatus, alerts: value.alertSetting,
            sounds: value.soundSetting, badges: value.badgeSetting
        )
    }

    /// Refresh notification authorization and delivery settings on scene activation.
    @MainActor public static func observeSettings(in scene: UIWindowScene) -> XRackSceneObservation<Settings> {
        let observation = XRackSceneObservation(scene: scene) { await settings() }
        settingsObservations.add(observation)
        return observation
    }

    @MainActor public static func openSettings() async -> Bool {
        guard let url = URL(string: UIApplication.openNotificationSettingsURLString) else { return false }
        return await UIApplication.shared.open(url)
    }

    public static func requestAuthorization() async throws -> Bool {
        let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
        await refreshSettingsObservations()
        return granted
    }

    @MainActor private static func refreshSettingsObservations() {
        for observation in settingsObservations.allObjects { observation.refresh() }
    }

    /// A pending reminder with the same ID is replaced. A zero delay requests immediate delivery.
    public static func schedule(_ request: Request) async throws {
        try await schedule(request, actions: [])
    }

    public static func schedule(_ request: Request, actions: [Action]) async throws {
        guard !request.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !request.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              request.delay.isFinite, request.delay >= 0 else { throw Error.invalidRequest }
        guard actions.count <= 3, actions.allSatisfy({
            !$0.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
            !$0.route.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }) else {
            throw XRackError(message: "A notification supports up to three actions with a title and route.")
        }
        guard await settings().remindersEnabled else { throw Error.disabled }
        let content = UNMutableNotificationContent()
        content.title = request.title
        content.body = request.body
        content.sound = .default
        var routes = [routeKey: request.route]
        if !actions.isEmpty {
            let name = categoryPrefix + actions.map { "\($0.title.utf8.count):\($0.title)" }.joined()
            let buttons = actions.enumerated().map { index, action in
                let key = actionPrefix + String(index)
                routes[key] = action.route
                return UNNotificationAction(identifier: key, title: action.title, options: [.foreground])
            }
            let category = UNNotificationCategory(identifier: name, actions: buttons, intentIdentifiers: [])
            await register(category)
            content.categoryIdentifier = name
        }
        content.userInfo = routes
        content.targetContentIdentifier = request.targetContentIdentifier
        let trigger = request.delay == 0 ? nil : UNTimeIntervalNotificationTrigger(
            timeInterval: max(1, request.delay), repeats: false
        )
        try await UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: request.id, content: content, trigger: trigger)
        )
    }

    @MainActor private static func register(_ category: UNNotificationCategory) async {
        // The center replaces its full category set, so serialize our read and merge.
        let previous = categoryUpdate
        let update = Task {
            await previous?.value
            let center = UNUserNotificationCenter.current()
            var categories = await center.notificationCategories()
            if !categories.contains(where: { $0.identifier == category.identifier }) {
                categories.insert(category)
                center.setNotificationCategories(categories)
            }
        }
        categoryUpdate = update
        await update.value
    }

    /// Removes a pending reminder and any visible notification with this ID.
    public static func cancel(id: String) {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: [id])
        center.removeDeliveredNotifications(withIdentifiers: [id])
    }

    /// Call from the host's UNUserNotificationCenterDelegate when the user taps a reminder.
    public static func activation(from response: UNNotificationResponse) -> Activation? {
        let key: String
        if response.actionIdentifier == UNNotificationDefaultActionIdentifier {
            key = routeKey
        } else if response.actionIdentifier.hasPrefix(actionPrefix) {
            key = response.actionIdentifier
        } else {
            return nil
        }
        let request = response.notification.request
        guard let route = request.content.userInfo[key] as? String else { return nil }
        return Activation(
            id: request.identifier, route: route, deliveredAt: response.notification.date,
            targetContentIdentifier: request.content.targetContentIdentifier
        )
    }
}
