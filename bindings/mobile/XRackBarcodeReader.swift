#if targetEnvironment(simulator)
import CoreML
#endif
import Foundation
import ImageIO
import UIKit
import Vision
import XRackMobileCore

public enum XRackBarcodeFormat: String, Hashable, Sendable {
    case aztec, code128, code39, code93, ean13, ean8, pdf417, qr, upce
    case dataMatrix = "data-matrix"
}

public struct XRackDecodedBarcode: Hashable, Sendable {
    public let format: XRackBarcodeFormat
    public let text: String
}

/// Read textual barcodes from a photo or a live camera.
public enum XRackBarcodeReader {
    /// Present the camera scanner from an active view controller and return one code.
    @MainActor public static func scan(from presenter: UIViewController) async throws -> XRackDecodedBarcode? {
        try Task.checkCancellation()
        guard xrack_ios_barcode_camera_available() != 0 else {
            throw XRackError(message: "No camera is available for barcode scanning.")
        }
        guard try await XRackMediaPermissions.request(.camera) == .granted else {
            throw XRackError(message: "Camera access is unavailable.")
        }
        guard presenter.viewIfLoaded?.window != nil, presenter.presentedViewController == nil,
              !presenter.isBeingPresented, !presenter.isBeingDismissed else {
            throw XRackError(message: "The barcode scanner requires a visible, idle view controller.")
        }
        return try await BarcodeScanRequest().present(from: presenter)
    }

    public static func decodeImage(from url: URL) async throws -> [XRackDecodedBarcode] {
        try Task.checkCancellation()
        let result = try await Task.detached(priority: .userInitiated) {
            try autoreleasepool { try readImage(url) }
        }.value
        try Task.checkCancellation()
        return result
    }

    private static func readImage(_ url: URL) throws -> [XRackDecodedBarcode] {
        guard url.isFileURL, let source = CGImageSourceCreateWithURL(url as CFURL, nil) else {
            throw XRackError(message: "ImageIO cannot read this photo.")
        }
        let options: [String: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways as String: true,
            kCGImageSourceCreateThumbnailWithTransform as String: true,
            kCGImageSourceThumbnailMaxPixelSize as String: 2048,
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            throw XRackError(message: "ImageIO cannot decode this photo.")
        }
        let formats: [VNBarcodeSymbology: XRackBarcodeFormat] = [
            .aztec: .aztec, .code128: .code128, .code39: .code39, .code93: .code93,
            .dataMatrix: .dataMatrix, .ean13: .ean13, .ean8: .ean8, .pdf417: .pdf417,
            .qr: .qr, .upce: .upce,
        ]
        let request = VNDetectBarcodesRequest()
        #if targetEnvironment(simulator)
        // The simulator's newer detector revisions rely on an unavailable inference backend.
        request.revision = 2
        for (stage, devices) in try request.supportedComputeStageDevices {
            let cpu = devices.first {
                if case .cpu = $0 { return true }
                return false
            }
            if let cpu { request.setComputeDevice(cpu, for: stage) }
        }
        #endif
        request.symbologies = Array(formats.keys)
        try VNImageRequestHandler(cgImage: image).perform([request])
        let codes = (request.results ?? []).compactMap { result -> XRackDecodedBarcode? in
            guard let format = formats[result.symbology], let text = result.payloadStringValue else { return nil }
            return XRackDecodedBarcode(format: format, text: text)
        }
        return Set(codes).sorted { ($0.format.rawValue, $0.text) < ($1.format.rawValue, $1.text) }
    }
}

@MainActor private final class BarcodeScanRequest {
    private var controller: UIViewController?
    private var completion: CheckedContinuation<XRackDecodedBarcode?, any Error>?

    func present(from presenter: UIViewController) async throws -> XRackDecodedBarcode? {
        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { reply in
                completion = reply
                let scanner = xrack_ios_barcode_scanner_create { [weak self] format, text, error in
                    if let error {
                        self?.finish(.failure(XRackError(message: error)))
                    } else if let text {
                        guard let format, let decoded = XRackBarcodeFormat(rawValue: format) else {
                            self?.finish(.failure(XRackError(message: "The scanner returned an unknown barcode format.")))
                            return
                        }
                        self?.finish(.success(XRackDecodedBarcode(format: decoded, text: text)))
                    } else {
                        self?.finish(.success(nil))
                    }
                }
                controller = scanner
                presenter.present(scanner, animated: true)
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
    }

    private func finish(_ result: Result<XRackDecodedBarcode?, any Error>) {
        guard let reply = completion else { return }
        completion = nil
        let scanner = controller
        controller = nil
        if let scanner, scanner.presentingViewController != nil {
            scanner.dismiss(animated: true) { reply.resume(with: result) }
        } else {
            reply.resume(with: result)
        }
    }
}
