import Foundation
import PhotosUI
import Synchronization
import UIKit
import UniformTypeIdentifiers

/// App-private copies of the selected photos, in the order delivered by the picker.
public final class XRackPhotoSelection: Sendable {
    private let batches: [XRackOpenedDocuments]
    public let files: [URL]

    fileprivate init(_ batches: [XRackOpenedDocuments]) {
        self.batches = batches
        files = batches.flatMap(\.files)
    }
}

/// Presents the system photo picker without requesting general library access.
@MainActor public enum XRackPhotoPicker {
    /// Returns nil if the user dismisses the picker. Keep the selection alive while reading its files.
    public static func pickImages(
        from presenter: UIViewController,
        limit: Int = 1,
        maxTotalBytes: UInt64 = 64 * 1024 * 1024
    ) async throws -> XRackPhotoSelection? {
        try Task.checkCancellation()
        guard (1...32).contains(limit) else {
            throw XRackError(message: "The photo selection limit must be between 1 and 32.")
        }
        guard maxTotalBytes > 0 else {
            throw XRackError(message: "The photo selection byte limit must be positive.")
        }
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "The photo picker requires a visible, idle view controller.")
        }

        var configuration = PHPickerConfiguration()
        configuration.filter = .images
        configuration.selectionLimit = limit
        configuration.preferredAssetRepresentationMode = .current
        if limit > 1 { configuration.selection = .ordered }
        let request = PhotoPickerRequest(configuration)
        let providers = try await request.pick(from: presenter)
        guard !providers.isEmpty else { return nil }
        guard providers.count <= limit else {
            throw XRackError(message: "Choose no more than \(limit) photos.")
        }

        var remaining = maxTotalBytes
        var batches: [XRackOpenedDocuments] = []
        for provider in providers {
            try Task.checkCancellation()
            guard remaining > 0 else { throw XRackError(message: "The photos exceed the requested byte limit.") }
            guard let identifier = imageRepresentationType(provider) else {
                throw XRackError(message: "The selected asset has no image representation.")
            }
            let batch = try await copyImageRepresentation(from: provider, type: identifier, maxBytes: remaining)
            guard let file = batch.files.first,
                  let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize,
                  let copied = UInt64(exactly: size), copied <= remaining else {
                throw XRackError(message: "The copied photo has no valid size.")
            }
            remaining -= copied
            batches.append(batch)
        }
        try Task.checkCancellation()
        return XRackPhotoSelection(batches)
    }
}

@MainActor func imageRepresentationType(_ provider: NSItemProvider) -> String? {
    provider.registeredTypeIdentifiers.first { UTType($0)?.conforms(to: .image) == true }
}

@MainActor func copyImageRepresentation(
    from provider: NSItemProvider, type: String, maxBytes: UInt64
) async throws -> XRackOpenedDocuments {
    let copy = ImageProviderCopy()
    let batch = try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { continuation in
            guard copy.start(continuation) else { return }
            let progress = provider.loadFileRepresentation(forTypeIdentifier: type) { url, error in
                guard copy.wantsResult else { return }
                copy.finish(Result {
                    if let error { throw error }
                    guard let url else { throw XRackError(message: "The image provider returned no file URL.") }
                    // The provider can remove the URL when its callback returns.
                    return try XRackOpenedDocuments.copyOnWorker([url], maxTotalBytes: maxBytes)
                })
            }
            copy.setProgress(progress)
        }
    } onCancel: {
        copy.cancel()
    }
    try Task.checkCancellation()
    return batch
}

@MainActor private final class PhotoPickerRequest: NSObject, PHPickerViewControllerDelegate {
    private let picker: PHPickerViewController
    private var continuation: CheckedContinuation<Void, any Error>?
    private var providers: [NSItemProvider] = []

    init(_ configuration: PHPickerConfiguration) {
        picker = PHPickerViewController(configuration: configuration)
        super.init()
        picker.delegate = self
        picker.modalPresentationStyle = .fullScreen
    }

    func pick(from presenter: UIViewController) async throws -> [NSItemProvider] {
        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            try await withCheckedThrowingContinuation { continuation in
                self.continuation = continuation
                presenter.present(picker, animated: true)
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
        try Task.checkCancellation()
        return providers
    }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        guard continuation != nil else { return }
        providers = results.map(\.itemProvider)
        finish(.success(()))
    }

    private func finish(_ result: Result<Void, any Error>) {
        guard let continuation else { return }
        self.continuation = nil
        if picker.presentingViewController != nil {
            picker.dismiss(animated: true) { continuation.resume(with: result) }
        } else {
            continuation.resume(with: result)
        }
    }
}

/// Provider callbacks and task cancellation can complete on different threads.
private final class ImageProviderCopy: Sendable {
    private typealias Completion = CheckedContinuation<XRackOpenedDocuments, any Error>
    private struct State {
        var completion: Completion?
        var progress: Progress?
        var canceled = false
    }
    private let state = Mutex(State())

    var wantsResult: Bool { state.withLock { $0.completion != nil } }

    func start(_ completion: CheckedContinuation<XRackOpenedDocuments, any Error>) -> Bool {
        let started = state.withLock { state in
            guard !state.canceled else { return false }
            state.completion = completion
            return true
        }
        if !started { completion.resume(throwing: CancellationError()) }
        return started
    }

    func setProgress(_ progress: Progress) {
        let canceled = state.withLock { state in
            if state.completion != nil { state.progress = progress }
            return state.canceled
        }
        if canceled { progress.cancel() }
    }

    func finish(_ result: Result<XRackOpenedDocuments, any Error>) {
        let completion = state.withLock { state in
            let completion = state.completion
            state.completion = nil
            state.progress = nil
            return completion
        }
        completion?.resume(with: result)
    }

    func cancel() {
        let (completion, progress) = state.withLock { state in
            let pending = (state.completion, state.progress)
            state.canceled = true
            state.completion = nil
            state.progress = nil
            return pending
        }
        progress?.cancel()
        completion?.resume(throwing: CancellationError())
    }
}
