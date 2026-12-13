import UIKit
import UserNotifications

/// The application delegate forwards registration results. No token is logged or persisted.
@MainActor
public final class XRackRemoteNotifications {
    private let update: (Result<Data, Error>) -> Void

    public init(update: @escaping (Result<Data, Error>) -> Void) {
        self.update = update
    }

    /// The user-facing permission request and APNs registration are independent.
    /// With alerts disabled this does not open a notification permission prompt.
    @discardableResult
    public func register(requestAlerts: Bool) async throws -> Bool {
        let authorized: Bool
        if requestAlerts {
            authorized = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .badge, .sound])
        } else {
            let settings = await UNUserNotificationCenter.current().notificationSettings()
            authorized = settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional
        }
        try Task.checkCancellation()
        UIApplication.shared.registerForRemoteNotifications()
        return authorized
    }

    public func registered(deviceToken: Data) {
        guard !deviceToken.isEmpty else {
            update(.failure(XRackError(message: "APNs returned an empty device token")))
            return
        }
        update(.success(deviceToken))
    }

    public func registrationFailed(_ error: Error) {
        update(.failure(error))
    }

    /// The host still needs to unlink the current account from the token on its backend.
    public func unregister() {
        UIApplication.shared.unregisterForRemoteNotifications()
    }

    /// Deliver the original notification when a user action opens a new scene.
    @discardableResult
    public static func enqueueLaunch(
        from options: UIScene.ConnectionOptions, in inbox: XRackDeliveryInbox = .shared
    ) async throws -> Bool {
        guard let response = options.notificationResponse,
              response.actionIdentifier == UNNotificationDefaultActionIdentifier,
              let event = XRackDelivery(notification: response.notification.request.content.userInfo) else {
            return false
        }
        return try await inbox.enqueue(event)
    }
}
