import ConsumerUI
import UIKit
import XRackMobileCore

private func withBytes<T>(_ text: String, _ body: (xrack_bytes) -> T) -> T {
    text.withCString { bytes in
        body(xrack_bytes(data: bytes, size: text.utf8.count))
    }
}

@main
final class ConsumerApp: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(
        _ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        let view = UIViewController()
        view.view.backgroundColor = .systemBackground
        window.rootViewController = view
        self.window = window
        window.makeKeyAndVisible()

        let status = UILabel(frame: CGRect(x: 20, y: 400, width: 340, height: 32))
        view.view.addSubview(status)
        status.text = "XRack launch failed"
        if let image = renderUI() {
            let screen = UIImageView(image: image)
            screen.frame = CGRect(x: 0, y: 80, width: 360, height: 300)
            view.view.addSubview(screen)
            status.text = "Loaded from the XRack SDK"
            print("XRACK_IOS_CONSUMER_RENDERED")
            NSLog("XRACK_IOS_CONSUMER_RENDERED")
        }
        return true
    }

    private func renderUI() -> UIImage? {
        guard let module = UIResources.module, let interface = UIResources.interface,
              let json = try? String(contentsOf: interface, encoding: .utf8) else { return nil }
        let component = withBytes(module.path) { path in
            withBytes(json) { interface in
                withBytes("Consumer") { name in xrack_open(path, name, interface) }
            }
        }
        guard let component else { return nil }
        defer { xrack_close(component) }
        guard let view = xrack_view_new(component, 360, 300, 1) else { return nil }
        defer { xrack_view_drop(view) }
        guard let bitmap = xrack_view_render(view) else { return nil }
        defer { xrack_bitmap_drop(bitmap) }
        var width: UInt32 = 0
        var height: UInt32 = 0
        var pixels = xrack_bytes()
        guard xrack_bitmap_read(bitmap, &width, &height, &pixels) == 0, let bytes = pixels.data,
              let provider = CGDataProvider(data: Data(bytes: bytes, count: pixels.size) as CFData),
              let image = CGImage(width: Int(width), height: Int(height), bitsPerComponent: 8, bitsPerPixel: 32,
                                 bytesPerRow: Int(width) * 4, space: CGColorSpaceCreateDeviceRGB(),
                                 bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                                 provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
        else { return nil }
        return UIImage(cgImage: image)
    }
}
