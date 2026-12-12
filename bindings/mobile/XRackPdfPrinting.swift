import UIKit
import XRackMobileCore

/// Present the system print panel for a local PDF.
@MainActor public enum XRackPdfPrinting {
    /// Returns true after the OS accepts the job and false if the user cancels.
    public static func print(_ file: URL, named title: String, from presenter: UIViewController) async throws -> Bool {
        try Task.checkCancellation()
        guard file.isFileURL, !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              let anchor = presenter.viewIfLoaded, anchor.window != nil,
              presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "Printing requires a local PDF, a job name, and a visible, idle view controller.")
        }
        let snapshot = try await snapshotLocalDocument(file, name: "document.pdf")
        defer { try? FileManager.default.removeItem(at: snapshot.deletingLastPathComponent()) }
        return try await PdfPrintPresentation().open(anchor: anchor, file: snapshot, title: title)
    }
}

@MainActor private final class PdfPrintPresentation {
    private var token: UInt64 = 0

    func open(anchor: UIView, file: URL, title: String) async throws -> Bool {
        let accepted = try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { (reply: CheckedContinuation<Bool, any Error>) in
                token = xrack_ios_print_pdf(anchor, file, title) { accepted, error in
                    if let error {
                        reply.resume(throwing: XRackError(message: error))
                    } else {
                        reply.resume(returning: accepted != 0)
                    }
                }
            }
        } onCancel: {
            Task { @MainActor in xrack_ios_cancel_pdf_print(self.token) }
        }
        try Task.checkCancellation()
        return accepted
    }
}
