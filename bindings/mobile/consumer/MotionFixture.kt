package dev.xrack.sdk.consumer

import android.content.Context
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import dev.xrack.platform.XRackMotionSample
import dev.xrack.platform.XRackMotionSensor
import dev.xrack.platform.XRackMotionSensors
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch

internal class MotionFixture(context: Context, private val view: XRackSurfaceView) : LifecycleOwner {
    override val lifecycle = LifecycleRegistry(this)
    private val motion = XRackMotionSensors(context, lifecycle)
    private val scope = MainScope()
    private var sampling: List<Job> = emptyList()

    init {
        lifecycle.currentState = Lifecycle.State.CREATED
        view.on("start-motion") {
            start()
            null
        }
        view.on("stop-motion") {
            stop()
            status("Motion stopped")
            null
        }
    }

    fun resume() { lifecycle.currentState = Lifecycle.State.RESUMED }
    fun pause() { lifecycle.currentState = Lifecycle.State.STARTED }
    fun close() {
        lifecycle.currentState = Lifecycle.State.DESTROYED
        scope.cancel()
    }

    private fun start() {
        if (sampling.isNotEmpty()) return
        status("Motion sampling")
        sampling = XRackMotionSensor.entries.map { sensor ->
            scope.launch {
                try {
                    motion.samples(sensor).collect(::show)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    status(error.message ?: "Motion unavailable")
                }
            }
        }
    }

    private fun stop() {
        sampling.forEach { it.cancel() }
        sampling = emptyList()
    }

    private fun status(text: String) {
        view.setValue("motion-status", XRackValue.String(text))
    }

    private fun show(sample: XRackMotionSample) {
        val (property, title) = when (sample.sensor) {
            XRackMotionSensor.ACCELEROMETER -> "acceleration" to "Acceleration"
            XRackMotionSensor.GYROSCOPE -> "rotation" to "Rotation"
        }
        val text = String.format(Locale.ROOT, "%s: %.1f, %.1f, %.1f", title, sample.x, sample.y, sample.z)
        view.setValue(property, XRackValue.String(text))
    }
}
