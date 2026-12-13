import MapKit
import StoreKit
import UIKit

@MainActor
public enum XRackSystemDestinations {
    @discardableResult
    public static func showLocation(latitude: Double, longitude: Double) throws -> Bool {
        let coordinate = CLLocationCoordinate2D(latitude: latitude, longitude: longitude)
        guard CLLocationCoordinate2DIsValid(coordinate) else { throw XRackError(message: "Invalid coordinates") }
        let item: MKMapItem
        #if compiler(>=6.2)
        if #available(iOS 26, *) {
            item = MKMapItem(location: CLLocation(latitude: latitude, longitude: longitude), address: nil)
        } else {
            item = MKMapItem(placemark: MKPlacemark(coordinate: coordinate))
        }
        #else
        item = MKMapItem(placemark: MKPlacemark(coordinate: coordinate))
        #endif
        return item.openInMaps(launchOptions: nil)
    }

    /// Present Apple's subscription management UI in the calling scene.
    public static func manageSubscriptions(in scene: UIWindowScene) async throws {
        try await AppStore.showManageSubscriptions(in: scene)
    }
}
