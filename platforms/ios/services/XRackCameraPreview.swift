import AVFoundation
import UIKit

/// A viewfinder, without recording. Request video access from a user action before mounting.
@MainActor
public final class XRackCameraPreview: UIView {
    public override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    private var rotation: AVCaptureDevice.RotationCoordinator?

    // Configuration is complete before publication. Only the serial queue starts and stops the session.
    private final class Worker: @unchecked Sendable {
        let session = AVCaptureSession()
        private let queue = DispatchQueue(label: "dev.xrack.camera-preview")
        func setRunning(_ running: Bool) {
            queue.async { [self] in
                if running && !session.isRunning { session.startRunning() }
                if !running && session.isRunning { session.stopRunning() }
            }
        }
    }

    public static func content(front: Bool = false) throws -> XRackNativeContent {
        guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized else {
            throw XRackError(message: "Camera permission is required")
        }
        guard let camera = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: front ? .front : .back) else {
            throw XRackError(message: "Requested camera unavailable")
        }
        let worker = Worker()
        let input = try AVCaptureDeviceInput(device: camera)
        guard worker.session.canAddInput(input) else { throw XRackError(message: "Cannot add the camera input") }
        worker.session.addInput(input)
        let view = XRackCameraPreview(frame: .zero)
        guard let preview = view.layer as? AVCaptureVideoPreviewLayer else {
            throw XRackError(message: "Missing video preview layer")
        }
        preview.session = worker.session
        preview.videoGravity = .resizeAspectFill
        view.rotation = AVCaptureDevice.RotationCoordinator(device: camera, previewLayer: preview)
        return XRackNativeContent(view, onVisibility: { visible in
            worker.setRunning(visible)
        }, onClose: {
            worker.setRunning(false)
            preview.session = nil
        })
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        guard let angle = rotation?.videoRotationAngleForHorizonLevelPreview,
              let connection = (layer as? AVCaptureVideoPreviewLayer)?.connection,
              connection.isVideoRotationAngleSupported(angle) else { return }
        connection.videoRotationAngle = angle
    }
}
