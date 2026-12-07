import UIKit

/// Presents a UIKit share sheet from an XRack host controller.
@MainActor public enum XRackShareSheet {
    /// Returns true when the selected activity completes. The anchor is used for iPad popovers.
    public static func shareText(
        _ text: String,
        from presenter: UIViewController,
        anchor: UIView? = nil
    ) async throws -> Bool {
        try await present([text], from: presenter, anchor: anchor)
    }

    /// Shares private file copies so the originals can stay under the app's ownership.
    public static func shareFiles(
        _ files: [URL],
        from presenter: UIViewController,
        anchor: UIView? = nil,
        maxTotalBytes: UInt64 = 64 * 1024 * 1024
    ) async throws -> Bool {
        guard (1...32).contains(files.count), maxTotalBytes > 0 else {
            throw XRackError(message: "A share requires one to 32 files and a positive byte limit.")
        }
        let batch = try await XRackOpenedDocuments.copy(from: files, maxTotalBytes: maxTotalBytes)
        defer { withExtendedLifetime(batch) {} }
        return try await present(batch.files, from: presenter, anchor: anchor)
    }

    private static func present(_ items: [Any], from presenter: UIViewController, anchor: UIView?) async throws -> Bool {
        try Task.checkCancellation()
        guard let view = presenter.viewIfLoaded, let window = view.window,
              presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "The share sheet requires a visible, idle view controller.")
        }
        let source = anchor ?? view
        guard source.window === window, !source.bounds.isEmpty else {
            throw XRackError(message: "The share anchor must be visible in the presenter's window.")
        }

        let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
        if let popover = sheet.popoverPresentationController {
            popover.sourceView = source
            popover.sourceRect = CGRect(x: source.bounds.midX, y: source.bounds.midY, width: 1, height: 1)
        }
        let request = ShareSheetRequest(sheet: sheet)
        return try await request.present(from: presenter)
    }
}

@MainActor private final class ShareSheetRequest {
    private let sheet: UIActivityViewController
    private var continuation: CheckedContinuation<Bool, any Error>?

    init(sheet: UIActivityViewController) { self.sheet = sheet }

    func present(from presenter: UIViewController) async throws -> Bool {
        let shared = try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { continuation in
                self.continuation = continuation
                self.sheet.completionWithItemsHandler = { [weak self] _, completed, _, error in
                    self?.finish(error.map(Result.failure) ?? .success(completed))
                }
                presenter.present(self.sheet, animated: true)
            }
        } onCancel: {
            Task { @MainActor in self.cancel() }
        }
        try Task.checkCancellation()
        return shared
    }

    private func cancel() {
        guard continuation != nil else { return }
        if sheet.presentingViewController != nil {
            sheet.dismiss(animated: true) { self.finish(.failure(CancellationError())) }
        } else {
            finish(.failure(CancellationError()))
        }
    }

    private func finish(_ result: Result<Bool, any Error>) {
        guard let continuation else { return }
        self.continuation = nil
        continuation.resume(with: result)
    }
}
