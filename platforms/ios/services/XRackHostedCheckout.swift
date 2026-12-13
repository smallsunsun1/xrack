import UIKit

/// A server-created checkout for a physical order. A return asks the backend for status.
@MainActor
public final class XRackHostedCheckout {
    private let order: String
    private let checkoutURL: URL
    private let returnURL: String
    private var pending = true

    public init(order: String, checkoutHost: String, checkoutURL: String, returnURL: String) throws {
        guard !order.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              let checkout = Self.https(checkoutURL), checkout.host == checkoutHost,
              let callback = Self.https(returnURL), callback.fragment == nil, checkoutURL != returnURL else {
            throw XRackError(message: "Invalid checkout origin or return URL")
        }
        self.order = order
        self.checkoutURL = checkout
        self.returnURL = returnURL
    }

    private static func https(_ text: String) -> URL? {
        guard text.utf8.allSatisfy({ (33...126).contains($0) }), !text.contains("\\"),
              let url = URL(string: text, encodingInvalidCharacters: false),
              let host = url.host, !host.isEmpty, text.hasPrefix("https://\(host)/"),
              !url.path.isEmpty, url.path != "/" else { return nil }
        return url
    }

    /// Call from an explicit user gesture. The result describes URL handoff only.
    public func open() async throws -> Bool {
        guard pending else { throw XRackError(message: "Checkout is no longer pending") }
        return await UIApplication.shared.open(checkoutURL)
    }

    public func takeStatusRequest(_ incoming: URL) -> String? {
        guard pending, incoming.absoluteString == returnURL else { return nil }
        pending = false
        return order
    }

    public func cancel() { pending = false }
}
