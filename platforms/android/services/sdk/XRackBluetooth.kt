package dev.xrack.platform

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothManager
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

/** Foreground discovery. Collect inside repeatWhileActive and cancel after a bounded interval. */
object XRackBluetooth {
    data class Advertisement(val identifier: String, val name: String?, val rssi: Int)

    fun permissions(): List<String> = if (Build.VERSION.SDK_INT >= 31) {
        listOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
    } else {
        listOf(Manifest.permission.ACCESS_FINE_LOCATION)
    }

    @SuppressLint("MissingPermission")
    fun advertisements(context: Context): Flow<Advertisement> = callbackFlow {
        if (permissions().any { context.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }) {
            throw SecurityException("Grant Bluetooth discovery permissions before scanning")
        }
        val manager = context.getSystemService(BluetoothManager::class.java)
        val scanner = checkNotNull(manager?.adapter?.bluetoothLeScanner) { "Bluetooth LE unavailable or disabled" }
        val callback = object : ScanCallback() {
            override fun onScanResult(type: Int, result: ScanResult) {
                try {
                    trySend(Advertisement(result.device.address, result.scanRecord?.deviceName, result.rssi))
                } catch (error: SecurityException) {
                    close(error)
                }
            }
            override fun onScanFailed(errorCode: Int) {
                close(IllegalStateException("Bluetooth LE scan failed ($errorCode)"))
            }
        }
        scanner.startScan(callback)
        awaitClose {
            try { scanner.stopScan(callback) } catch (_: SecurityException) {
                // A runtime permission may have been revoked during the scan.
            }
        }
    }
}
