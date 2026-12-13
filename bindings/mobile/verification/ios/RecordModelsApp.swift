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
        configuration.delegateClass = RecordModelsScene.self
        return configuration
    }
}

@MainActor
final class RecordModelsScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var ui: XRackUI.RecordModelsConsumer?
    private var previousKey: XRackRowKey?
    private var pinned: XRackConnection?
    private var observations: [XRackConnection] = []
    private var streams: [Task<Void, Never>] = []
    private var firstTitle: String?
    private var savedCount: Int64?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        self.window = window
        do {
            guard let module = UIResources.module, let metadata = UIResources.interface else {
                throw CocoaError(.fileNoSuchFile)
            }
            let original = try XRackUI.RecordModelsConsumer(module: module, interface: metadata)
            let previous = original.globalOrderBook()
            try previous.setModelStatus("Pin order")
            let delivery = DateComponents(year: 2028, month: 2, day: 29)
            let pickup = DateComponents(hour: 16, minute: 45, second: 21)
            try previous.setScheme(.dark)
            try previous.setDelivery(delivery)
            guard try previous.getBlockedDays().isEmpty else { throw CocoaError(.coderInvalidValue) }
            let blocked = [delivery, DateComponents(year: 2028, month: 3, day: 1)]
            try previous.setBlockedDays(blocked)
            try previous.setPickup(pickup)
            try previous.modelSaved().append(XRackUI.Order(title: "Seed", accent: XRackColor(rgba: 0x334455ff)))
            let saved = try original.component.saveState([
                "model-status", "OrderBook.model-status", "OrderBook.saved",
                "OrderBook.scheme", "OrderBook.delivery", "OrderBook.pickup", "OrderBook.blocked-days",
            ])
            let ui = try XRackUI.RecordModelsConsumer(module: module, interface: metadata, restoring: saved)
            self.ui = ui
            let book = ui.globalOrderBook()
            try previous.setModelStatus("Different tree")
            guard try book.getModelStatus() == "Pin order", try book.getSavedCount() == 1,
                  try book.getScheme() == .dark, try book.getDelivery() == delivery,
                  try book.getPickup() == pickup, try book.getBlockedDays() == blocked,
                  try book.modelSaved().row(at: 0).title == "Seed",
                  (try? ui.component.global("OrderBook").value("hidden")) == nil else {
                throw CocoaError(.coderInvalidValue)
            }
            try book.setBlockedDays([])
            guard try book.getBlockedDays().isEmpty else { throw CocoaError(.coderInvalidValue) }
            guard (try? ui.component.global("OrderBook").observe("hidden") { _ in }) == nil else {
                throw CocoaError(.coderInvalidValue)
            }
            ui.component.onObservationError = { name, error in
                preconditionFailure("Unexpected observation failure for \(name) — \(error)")
            }
            var changes = 0
            observations.append(try ui.observeOrderView { [weak ui] rows in
                changes += 1
                try ui?.setRowsStatus("Update \(changes) · " + (rows.first?.title ?? "Empty"))
            })
            precondition(changes == 1)
            observations.append(try book.observeSaved(emitInitial: false) { [weak ui] saved in
                try ui?.setPinStatus("Saved " + (saved.first?.title ?? "Empty"))
            })
            let cancelled = try book.observeModelStatus(emitInitial: false) { _ in
                preconditionFailure("Cancelled observation ran")
            }
            try book.setModelStatus("Temporary")
            cancelled.disconnect()
            try book.setModelStatus("Pin order")
            try ui.setOrders(ui.getOrders())
            try book.onFormatLabel { "Pinned \($0)" }
            guard try book.invokeFormatLabel("Test") == "Pinned Test" else {
                throw CocoaError(.coderInvalidValue)
            }
            pinned = try book.connectPinned { [weak ui] title in
                guard let ui else { return }
                let rows = try ui.globalOrderBook().modelSaved()
                let key = try rows.key(at: 0)
                try rows.append(XRackUI.Order(title: title, accent: XRackColor(rgba: 0x6158abff)))
                try rows.move(from: 1, to: 0)
                guard try rows.index(of: key) == 1, try rows.row(at: 0).title == title else {
                    throw CocoaError(.coderInvalidValue)
                }
                try ui.globalOrderBook().setScheme(.light)
            }
            try ui.onApplyEdits { [weak self] in try self?.applyEdits() }
            try ui.onReplaceModel { [weak self] in try self?.replaceModel() }
            window.rootViewController = XRackViewController(component: ui.component)
            let orders = ui.watchOrderView()
            let counts = book.watchSavedCount()
            streams.append(Task { [weak self] in
                do {
                    try await Self.verifyStreamLifetime(module, metadata)
                    for try await rows in orders {
                        self?.firstTitle = rows.first?.title ?? "Empty"
                        try self?.displayStream()
                    }
                } catch {
                    try? self?.ui?.setAsyncStatus(error.localizedDescription)
                }
            })
            streams.append(Task { [weak self] in
                do {
                    for try await count in counts {
                        self?.savedCount = count
                        try self?.displayStream()
                    }
                } catch {
                    try? self?.ui?.setAsyncStatus(error.localizedDescription)
                }
            })
        } catch {
            let status = UILabel()
            status.numberOfLines = 0
            status.text = error.localizedDescription
            let controller = UIViewController()
            controller.view = status
            window.rootViewController = controller
        }
        window.makeKeyAndVisible()
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        streams.forEach { $0.cancel() }
        streams.removeAll()
    }

    private func displayStream() throws {
        guard let firstTitle, let savedCount else { return }
        try ui?.setAsyncStatus("Stream · \(firstTitle) · \(savedCount) saved")
    }

    private final class DecodeProbe { var calls = 0 }

    private static func verifyStreamLifetime(_ module: URL, _ metadata: URL) async throws {
        var page: XRackUI.RecordModelsConsumer? = try .init(module: module, interface: metadata)
        let released = { [weak owner = page?.component] in owner == nil }
        guard let labels = page?.globalOrderBook().watchModelStatus() else {
            throw CocoaError(.coderInvalidValue)
        }
        try page?.globalOrderBook().setModelStatus("Initial")
        var live = labels.makeAsyncIterator()
        guard try await live.next() == "Initial" else { throw CocoaError(.coderInvalidValue) }
        let probe = DecodeProbe()
        let oneRead = page?.component.watch("OrderBook.model-status") { value in
            probe.calls += 1
            return value
        }
        if let oneRead {
            for try await _ in oneRead { break }
        }
        let ready = AsyncStream<Void>.makeStream()
        let cancelled = Task {
            defer { ready.continuation.finish() }
            var second = labels.makeAsyncIterator()
            guard try await second.next() == "Initial" else { throw CocoaError(.coderInvalidValue) }
            ready.continuation.yield(())
            return try await second.next()
        }
        for await _ in ready.stream { break }
        cancelled.cancel()
        guard try await cancelled.value == nil else { throw CocoaError(.coderInvalidValue) }
        if let hidden = page?.component.watch("OrderBook.hidden") {
            var invalid = hidden.makeAsyncIterator()
            do {
                _ = try await invalid.next()
                throw CocoaError(.coderInvalidValue)
            } catch is XRackError {}
        }
        var slow = labels.makeAsyncIterator()
        guard try await slow.next() == "Initial" else { throw CocoaError(.coderInvalidValue) }
        enum ProbeFailure: Error { case rejected }
        let throwing = page?.component.watch("OrderBook.model-status") { value -> String in
            guard case .string("Initial") = value else { throw ProbeFailure.rejected }
            return "Ready"
        }
        guard var errors = throwing?.makeAsyncIterator() else { throw CocoaError(.coderInvalidValue) }
        guard try await errors.next() == "Ready" else { throw CocoaError(.coderInvalidValue) }
        try page?.globalOrderBook().setModelStatus("Intermediate")
        try page?.globalOrderBook().setModelStatus("Final")
        guard try await live.next() == "Final" else { throw CocoaError(.coderInvalidValue) }
        do {
            _ = try await errors.next()
            throw CocoaError(.coderInvalidValue)
        } catch ProbeFailure.rejected {}
        try page?.globalOrderBook().setModelStatus("Latest")
        guard try await live.next() == "Latest", try await slow.next() == "Latest" else {
            throw CocoaError(.coderInvalidValue)
        }
        // Retaining a cold sequence after breaking out of its loop must not
        // keep the iterator's native subscription active.
        withExtendedLifetime(oneRead) { precondition(probe.calls == 1) }
        page = nil
        guard released(), try await live.next() == nil else { throw CocoaError(.coderInvalidValue) }
    }

    private func applyEdits() throws {
        guard let ui else { return }
        let orders = try ui.modelOrders()
        let mirror = try ui.modelOrderView()
        let first = try orders.key(at: 0)
        let second = try mirror.key(at: 1)
        let initialCount = try mirror.count()
        let initialSecond = try orders.key(at: 1)
        precondition(initialCount == 2 && initialSecond == second)
        try orders.append(XRackUI.Order(title: "Third", accent: XRackColor(rgba: 0x263c83ff)))
        try orders.move(from: 1, to: 0)
        let current = try orders.index(of: second)
        guard current == 0, let row = try orders.row(for: second) else {
            throw CocoaError(.coderInvalidValue)
        }
        let updated = XRackUI.Order(title: "Second updated", accent: row.accent)
        let replaced = try orders.replace(second, with: updated)
        let removed = try orders.remove(first)
        let currentCount = try mirror.count()
        let retained = try mirror.key(at: 0)
        let deleted = try mirror.index(of: first)
        let title = try mirror.row(at: 0).title
        precondition(replaced && removed && currentCount == 2 && retained == second && deleted == nil)
        precondition(title == "Second updated")
        previousKey = second
        try ui.setModelStatus("Typed edits applied")
    }

    private func replaceModel() throws {
        guard let ui, let previousKey else { return }
        let orders = try ui.modelOrders()
        let mirror = try ui.modelOrderView()
        let fresh = XRackUI.Order(title: "Fresh row", accent: XRackColor(rgba: 0x445577ff))
        try ui.setOrders([fresh])
        let absent = try orders.index(of: previousKey)
        let replaced = try orders.replace(previousKey, with: fresh)
        let observed = try mirror.row(at: 0)
        precondition(absent == nil && !replaced && observed == fresh)
        try ui.setModelStatus("Old row key rejected")
    }
}
