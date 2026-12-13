package dev.xrack.platform

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Handler
import android.os.Looper
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.flowOn

enum class XRackMotionSensor(internal val androidType: Int) {
    ACCELEROMETER(Sensor.TYPE_ACCELEROMETER),
    GYROSCOPE(Sensor.TYPE_GYROSCOPE),
}

/** Acceleration in m/s² or angular velocity in rad/s, along the device axes. */
data class XRackMotionSample(
    val sensor: XRackMotionSensor,
    val timestampSeconds: Double,
    val x: Double,
    val y: Double,
    val z: Double,
)

/** Motion subscriptions follow the host Activity's resumed state. */
class XRackMotionSensors(context: Context, private val lifecycle: Lifecycle) {
    private val manager = context.applicationContext.getSystemService(SensorManager::class.java)

    fun isAvailable(sensor: XRackMotionSensor): Boolean =
        manager?.getDefaultSensor(sensor.androidType) != null

    /** Collect the newest sample. Pausing unregisters the listener and resuming starts it again. */
    fun samples(sensor: XRackMotionSensor, intervalMillis: Int = 20): Flow<XRackMotionSample> {
        require(intervalMillis > 0) { "Motion sampling interval must be positive." }
        // Android caps the permission-free sampling rate at 200 Hz.
        val periodMicros = (intervalMillis.toLong().coerceAtLeast(5) * 1000)
            .coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
        return callbackFlow {
            val source = manager
            val device = source?.getDefaultSensor(sensor.androidType)
            if (source == null || device == null) {
                close(IllegalStateException("The ${sensor.name.lowercase()} is unavailable."))
                return@callbackFlow
            }
            if (lifecycle.currentState == Lifecycle.State.DESTROYED) {
                close()
                return@callbackFlow
            }

            var active: SensorEventListener? = null
            fun stop() {
                val listener = active ?: return
                active = null
                source.unregisterListener(listener)
            }

            val observer = object : DefaultLifecycleObserver {
                override fun onResume(owner: LifecycleOwner) {
                    if (active != null) return
                    val listener = object : SensorEventListener {
                        override fun onSensorChanged(event: SensorEvent) {
                            if (active !== this || event.values.size < 3) return
                            val (x, y, z) = event.values
                            if (!x.isFinite() || !y.isFinite() || !z.isFinite()) return
                            trySend(XRackMotionSample(
                                sensor, event.timestamp / 1_000_000_000.0,
                                x.toDouble(), y.toDouble(), z.toDouble(),
                            ))
                        }

                        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) = Unit
                    }
                    try {
                        if (source.registerListener(listener, device, periodMicros, Handler(Looper.getMainLooper()))) {
                            active = listener
                        } else {
                            close(IllegalStateException("Android could not start the ${sensor.name.lowercase()}."))
                        }
                    } catch (error: SecurityException) {
                        close(error)
                    }
                }

                override fun onPause(owner: LifecycleOwner) = stop()

                override fun onDestroy(owner: LifecycleOwner) {
                    stop()
                    close()
                }
            }
            try {
                lifecycle.addObserver(observer)
                awaitClose()
            } finally {
                lifecycle.removeObserver(observer)
                stop()
            }
        }.buffer(Channel.CONFLATED).flowOn(Dispatchers.Main.immediate)
    }
}

/** Cancellable subscription kept by the Rust Activity host. */
internal class XRackMotionMonitor(private val job: Job) {
    fun close() = job.cancel()
}
