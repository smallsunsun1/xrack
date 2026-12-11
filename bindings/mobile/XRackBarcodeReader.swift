#if targetEnvironment(simulator)
import CoreML
#endif
import Foundation
import ImageIO
import Vision

public enum XRackBarcodeFormat: String, Hashable, Sendable {
    case aztec, code128, code39, code93, ean13, ean8, pdf417, qr, upce
    case dataMatrix = "data-matrix"
}

public struct XRackDecodedBarcode: Hashable, Sendable {
    public let format: XRackBarcodeFormat
    public let text: String
}

/// Read distinct textual barcodes from a captured or picked app-local photo.
public enum XRackBarcodeReader {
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
