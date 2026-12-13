import CoreBluetooth
import Foundation

/// Own this scanner for the duration of a foreground scan. One active scan per instance.
@MainActor
public final class XRackBluetooth: NSObject, @preconcurrency CBCentralManagerDelegate {
    public struct Advertisement: Sendable {
        public let identifier: UUID
        public let name: String?
        public let rssi: Int
    }
    public typealias Stream = AsyncThrowingStream<Advertisement, Error>
    private var manager: CBCentralManager?
    private var sink: Stream.Continuation?
    private var generation = UUID()

    public func advertisements() -> Stream {
        stop()
        let id = UUID()
        generation = id
        let (stream, continuation) = Stream.makeStream(bufferingPolicy: .bufferingNewest(64))
        sink = continuation
        continuation.onTermination = { [weak self] _ in
            Task { @MainActor in
                if self?.generation == id { self?.stop() }
            }
        }
        manager = CBCentralManager(delegate: self, queue: .main,
                                   options: [CBCentralManagerOptionShowPowerAlertKey: false])
        return stream
    }

    public func stop() {
        if manager?.isScanning == true { manager?.stopScan() }
        manager?.delegate = nil
        manager = nil
        sink?.finish()
        sink = nil
    }

    public func centralManagerDidUpdateState(_ central: CBCentralManager) {
        guard central === manager else { return }
        switch central.state {
        case .poweredOn:
            if !central.isScanning { central.scanForPeripherals(withServices: nil) }
        case .unknown, .resetting: break
        default:
            sink?.finish(throwing: XRackError(message: "Bluetooth unavailable (state \(central.state.rawValue))"))
            stop()
        }
    }

    public func centralManager(_ central: CBCentralManager, didDiscover peripheral: CBPeripheral,
                               advertisementData: [String: Any], rssi RSSI: NSNumber) {
        guard central === manager else { return }
        let name = advertisementData[CBAdvertisementDataLocalNameKey] as? String
        sink?.yield(Advertisement(identifier: peripheral.identifier, name: name, rssi: RSSI.intValue))
    }
}
