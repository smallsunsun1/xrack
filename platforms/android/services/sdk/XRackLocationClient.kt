package dev.xrack.platform

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOn

/** Foreground location bound to the host Activity's lifecycle. */
class XRackLocationClient(private val activity: Activity, private val lifecycle: Lifecycle) {
    enum class Authorization { UNAVAILABLE, APPROXIMATE, PRECISE }

    data class Fix(
        val latitude: Double,
        val longitude: Double,
        val horizontalAccuracyMeters: Double,
        val measuredAtMillis: Long,
    )

    /** Query after the host's runtime permission callback. */
    fun authorization(): Authorization = when {
        activity.checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED ->
            Authorization.PRECISE
        activity.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED ->
            Authorization.APPROXIMATE
        else -> Authorization.UNAVAILABLE
    }

    /** Refresh the current accuracy grant when this Activity becomes active. */
    fun observeAuthorization(): Flow<Authorization> = observeActiveActivity(activity, ::authorization)

    suspend fun current(): Fix = fixes(continuous = false, distance = 0f).first()

    /** Starts on collection. Cancellation or pausing the host releases the system listener. */
    fun updates(minimumDistanceMeters: Float = 0f): Flow<Fix> {
        require(minimumDistanceMeters.isFinite() && minimumDistanceMeters >= 0f) {
            "Minimum location distance must be finite and nonnegative."
        }
        return fixes(continuous = true, distance = minimumDistanceMeters)
    }

    private fun fixes(continuous: Boolean, distance: Float): Flow<Fix> = callbackFlow {
        check(lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) {
            "Request a location from the active application."
        }
        val source = XRackLocation(activity) { _, location, error ->
            if (location == null) {
                close(IllegalStateException(error ?: "Android did not return a location."))
            } else {
                trySend(Fix(location.latitude, location.longitude, location.accuracy.toDouble(), location.time))
                if (!continuous) close()
            }
        }
        val observer = object : DefaultLifecycleObserver {
            override fun onPause(owner: LifecycleOwner) = source.setForeground(false)
        }
        lifecycle.addObserver(observer)
        try {
            source.setForeground(true)
            source.request(1, continuous, distance)
            awaitClose()
        } finally {
            lifecycle.removeObserver(observer)
            source.cancel(1)
        }
    }.buffer(Channel.CONFLATED).flowOn(Dispatchers.Main.immediate)
}
