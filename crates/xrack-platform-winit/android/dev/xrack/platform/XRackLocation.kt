package dev.xrack.platform

import android.Manifest
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Looper
import android.os.SystemClock
import android.util.LongSparseArray
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal class XRackLocation(private val activity: XRackActivity) {
    private val pending = LongSparseArray<FixRequest>()
    private var foreground = false

    fun setForeground(active: Boolean) {
        foreground = active
        if (!active) cancelAll("Location request stopped when the app left the foreground.")
    }

    fun request(token: Long, continuous: Boolean, distance: Float) {
        try {
            check(!activity.isFinishing && !activity.isDestroyed) { "The Android activity is closing." }
            check(foreground) { "Request a location from the active application." }
            check(activity.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) ==
                PackageManager.PERMISSION_GRANTED) { "Location permission has not been granted." }
            val manager = checkNotNull(activity.getSystemService(LocationManager::class.java)) {
                "Android location services are unavailable."
            }
            val provider = provider(manager)
            val request = FixRequest(token, manager, continuous)
            pending.put(token, request)
            request.start(provider, distance)
        } catch (error: RuntimeException) {
            complete(token, null, error.toString())
        }
    }

    private fun provider(manager: LocationManager): String {
        val enabled = manager.getProviders(true)
        return when {
            Build.VERSION.SDK_INT >= 31 && LocationManager.FUSED_PROVIDER in enabled -> LocationManager.FUSED_PROVIDER
            LocationManager.GPS_PROVIDER in enabled &&
                activity.checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) ==
                PackageManager.PERMISSION_GRANTED -> LocationManager.GPS_PROVIDER
            LocationManager.NETWORK_PROVIDER in enabled -> LocationManager.NETWORK_PROVIDER
            else -> error("No location provider is enabled for the current permission.")
        }
    }

    fun cancel(token: Long) {
        val request = pending[token] ?: return
        pending.remove(token)
        request.stop()
    }

    fun cancelAll(reason: String) {
        while (pending.size() != 0) complete(pending.keyAt(0), null, reason)
    }

    private fun complete(token: Long, fix: Location?, error: String?) {
        cancel(token)
        if (fix != null && fix.hasAccuracy()) {
            report(token, fix)
        } else {
            activity.finishXrackLocation(token, 0.0, 0.0, 0.0, 0,
                error ?: "Android could not determine the current location.")
        }
    }

    private fun report(token: Long, fix: Location) =
        activity.finishXrackLocation(token, fix.latitude, fix.longitude, fix.accuracy.toDouble(), fix.time, null)

    private inner class FixRequest(
        private val token: Long,
        private val manager: LocationManager,
        private val continuous: Boolean,
    ) : LocationListener {
        private var timeout: Job? = null
        private var signal: CancellationSignal? = null

        fun start(provider: String, distance: Float) {
            if (!continuous) {
                timeout = activity.lifecycleScope.launch {
                    delay(30_000)
                    finish(null, "The Android location request timed out.")
                }
            }
            if (!continuous && Build.VERSION.SDK_INT >= 30) {
                val cancellation = CancellationSignal()
                signal = cancellation
                manager.getCurrentLocation(provider, cancellation, activity.mainExecutor) { fix -> finish(fix, null) }
            } else {
                manager.requestLocationUpdates(provider, 0, distance, this, Looper.getMainLooper())
            }
        }

        fun stop() {
            timeout?.cancel()
            signal?.cancel() ?: manager.removeUpdates(this)
        }

        private fun finish(fix: Location?, error: String?) {
            if (pending[token] === this) complete(token, fix, error)
        }

        override fun onLocationChanged(fix: Location) {
            if (continuous) {
                if (pending[token] === this && fix.hasAccuracy()) report(token, fix)
            } else if (SystemClock.elapsedRealtimeNanos() - fix.elapsedRealtimeNanos <= 10_000_000_000L) {
                // Older versions may return a cached fix to a newly registered listener.
                finish(fix, null)
            }
        }

        override fun onProviderDisabled(provider: String) =
            finish(null, "The Android location provider was disabled.")
        override fun onProviderEnabled(provider: String) = Unit
        @Deprecated("Retained for older Android releases")
        override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) = Unit
    }
}
