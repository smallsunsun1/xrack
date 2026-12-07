import UIKit
import UniformTypeIdentifiers

/// Import or export files using the system document picker.
@MainActor public enum XRackDocumentPicker {
    /// Returns nil on dismissal. Keep the batch alive while using its private copies.
    public static func pickFiles(
        from presenter: UIViewController,
        contentTypes: [UTType] = [.data],
        limit: Int = 1,
        maxTotalBytes: UInt64 = 64 * 1024 * 1024
    ) async throws -> XRackOpenedDocuments? {
        guard (1...32).contains(limit), !contentTypes.isEmpty, maxTotalBytes > 0 else {
            throw XRackError(message: "A file selection needs one to 32 files, content types, and a positive byte limit.")
        }
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: contentTypes, asCopy: false)
        picker.allowsMultipleSelection = limit > 1
        let urls = try await DocumentPickerRequest(picker).present(from: presenter)
        guard !urls.isEmpty else { return nil }
        guard urls.count <= limit else { throw XRackError(message: "Choose no more than \(limit) files.") }
        return try await XRackOpenedDocuments.copy(from: urls, maxTotalBytes: maxTotalBytes)
    }

    /// Returns true when the picker has exported a private snapshot of the source file.
    public static func exportFile(
        _ source: URL,
        from presenter: UIViewController,
        maxTotalBytes: UInt64 = 64 * 1024 * 1024
    ) async throws -> Bool {
        guard maxTotalBytes > 0 else { throw XRackError(message: "The export byte limit must be positive.") }
        let batch = try await XRackOpenedDocuments.copy(from: [source], maxTotalBytes: maxTotalBytes)
        defer { withExtendedLifetime(batch) {} }
        let picker = UIDocumentPickerViewController(forExporting: batch.files, asCopy: true)
        let urls = try await DocumentPickerRequest(picker).present(from: presenter)
        return !urls.isEmpty
    }
}

@MainActor private final class DocumentPickerRequest: NSObject, UIDocumentPickerDelegate, UIAdaptivePresentationControllerDelegate {
    private let picker: UIDocumentPickerViewController
    private var reply: CheckedContinuation<[URL], any Error>?

    init(_ picker: UIDocumentPickerViewController) {
        self.picker = picker
        super.init()
        picker.delegate = self
    }

    func present(from presenter: UIViewController) async throws -> [URL] {
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "The document picker requires a visible, idle view controller.")
        }
        let urls = try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { continuation in
                reply = continuation
                presenter.present(picker, animated: true)
                picker.presentationController?.delegate = self
            }
        } onCancel: {
            Task { @MainActor in self.complete(.failure(CancellationError())) }
        }
        try Task.checkCancellation()
        return urls
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        complete(.success(urls))
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        complete(.success([]))
    }

    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        complete(.success([]))
    }

    private func complete(_ result: Result<[URL], any Error>) {
        guard let reply else { return }
        self.reply = nil
        if picker.presentingViewController != nil {
            picker.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
