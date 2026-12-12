import UIKit
import XRackMobileCore

/// Presents Quick Look for a read-only copy of a local document.
@MainActor public enum XRackDocumentPreview {
    /// Returns false if Quick Look does not support the file type.
    public static func preview(_ file: URL, from presenter: UIViewController) async throws -> Bool {
        try Task.checkCancellation()
        let snapshot = try await snapshotLocalDocument(file)
        defer { try? FileManager.default.removeItem(at: snapshot.deletingLastPathComponent()) }
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "Document preview requires a visible, idle view controller.")
        }
        return try await DocumentPreviewPresentation().open(file: snapshot, from: presenter)
    }
}

@MainActor private final class DocumentPreviewPresentation {
    private var controller: UIViewController?
    private var reply: CheckedContinuation<Bool, any Error>?
    private var canceled = false

    func open(file: URL, from presenter: UIViewController) async throws -> Bool {
        let opened = try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { (reply: CheckedContinuation<Bool, any Error>) in
                guard let controller = xrack_ios_document_preview_create(file, { [weak self] in
                    self?.finish(.success(true))
                }) else {
                    reply.resume(returning: false)
                    return
                }
                self.reply = reply
                self.controller = controller
                presenter.present(controller, animated: true) { [weak self] in
                    if self?.canceled == true { self?.finish(.failure(CancellationError())) }
                }
            }
        } onCancel: {
            Task { @MainActor in self.cancel() }
        }
        try Task.checkCancellation()
        return opened
    }

    private func cancel() {
        canceled = true
        if controller?.isBeingPresented != true { finish(.failure(CancellationError())) }
    }

    private func finish(_ result: Result<Bool, any Error>) {
        guard let reply else { return }
        self.reply = nil
        let controller = self.controller
        self.controller = nil
        if let controller, controller.presentingViewController != nil, !controller.isBeingDismissed,
           canceled {
            controller.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
