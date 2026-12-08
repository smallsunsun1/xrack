package dev.xrack.sdk.consumer

import android.Manifest
import android.app.Activity
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import dev.xrack.platform.XRackLocationClient
import dev.xrack.platform.XRackAppLinks
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch

internal class LocationFixture(activity: Activity, private val view: XRackSurfaceView) : LifecycleOwner {
    companion object {
        const val PERMISSION = 618
    }

    override val lifecycle = LifecycleRegistry(this)
    private val client = XRackLocationClient(activity, lifecycle)
    private val scope = MainScope()
    private var tracking: Job? = null

    init {
        lifecycle.currentState = Lifecycle.State.CREATED
        scope.launch {
            client.observeAuthorization().collect { authorization ->
                val detail = when (authorization) {
                    XRackLocationClient.Authorization.UNAVAILABLE -> "Location accuracy: Unavailable"
                    XRackLocationClient.Authorization.APPROXIMATE -> "Location accuracy: Approximate"
                    XRackLocationClient.Authorization.PRECISE -> "Location accuracy: Precise"
                }
                view.setValue("permission-detail", XRackValue.String(detail))
                view.setValue("allowed", XRackValue.Bool(authorization != XRackLocationClient.Authorization.UNAVAILABLE))
            }
        }
        view.on("open-location-settings") {
            XRackAppLinks.openAppSettings(activity)
            null
        }
        view.on("check-access") {
            if (client.authorization() == XRackLocationClient.Authorization.UNAVAILABLE) {
                activity.requestPermissions(
                    arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION),
                    PERMISSION,
                )
            } else {
                reportAuthorization()
            }
            null
        }
        view.on("get-location") {
            view.setValue("busy", XRackValue.Bool(true))
            scope.launch {
                try {
                    show(client.current())
                    status("Location received")
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    status(error.message ?: "Location failed")
                } finally {
                    if (lifecycle.currentState != Lifecycle.State.DESTROYED) view.setValue("busy", XRackValue.Bool(false))
                }
            }
            null
        }
        view.on("toggle-tracking") {
            val active = tracking
            if (active != null) {
                active.cancel()
                status("Location tracking stopped")
            } else {
                view.setValue("tracking", XRackValue.Bool(true))
                status("Tracking location")
                tracking = scope.launch {
                    try {
                        client.updates().collect(::show)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Exception) {
                        status(error.message ?: "Location failed")
                    } finally {
                        tracking = null
                        if (lifecycle.currentState != Lifecycle.State.DESTROYED) view.setValue("tracking", XRackValue.Bool(false))
                    }
                }
            }
            null
        }
    }

    fun resume() { lifecycle.currentState = Lifecycle.State.RESUMED }
    fun pause() { lifecycle.currentState = Lifecycle.State.STARTED }
    fun close() {
        lifecycle.currentState = Lifecycle.State.DESTROYED
        scope.cancel()
    }

    fun reportAuthorization() {
        val allowed = client.authorization() != XRackLocationClient.Authorization.UNAVAILABLE
        view.setValue("allowed", XRackValue.Bool(allowed))
        status(if (allowed) "Location access granted" else "Location access is unavailable")
    }

    private fun show(fix: XRackLocationClient.Fix) {
        val coordinates = String.format(Locale.ROOT, "%.6f, %.6f", fix.latitude, fix.longitude)
        val accuracy = String.format(Locale.ROOT, "Horizontal accuracy %.1f m", fix.horizontalAccuracyMeters)
        view.setValue("coordinates", XRackValue.String(coordinates))
        view.setValue("accuracy", XRackValue.String(accuracy))
    }

    private fun status(message: String) { view.setValue("status", XRackValue.String(message)) }
}
