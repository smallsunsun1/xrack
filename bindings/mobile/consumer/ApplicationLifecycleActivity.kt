package dev.xrack.sdk.consumer

import android.app.Activity
import android.app.AlertDialog
import android.os.Bundle
import dev.xrack.platform.XRackApplicationLifecycle
import dev.xrack.platform.XRackApplicationState
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class ApplicationLifecycleActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private lateinit var lifecycle: XRackApplicationLifecycle

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = File(cacheDir, "application-lifecycle.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "ApplicationLifecycleConsumer")
        view.setValue("can-open-dialog", XRackValue.Bool(true))
        view.on("open-dialog") {
            AlertDialog.Builder(this@ApplicationLifecycleActivity)
                .setTitle("Native dialog")
                .setPositiveButton("Close dialog", null)
                .show()
            null
        }
        view.on("check-initial-state") {
            XRackApplicationLifecycle(this@ApplicationLifecycleActivity).use { observer ->
                setValue("initial-observation", XRackValue.String("Initial state: ${observer.state.value.name}"))
            }
            null
        }
        setContentView(view)
        lifecycle = XRackApplicationLifecycle(this)
        scope.launch {
            var activations = 0L
            lifecycle.state.collect { state ->
                view.setValue("application-state", XRackValue.String(state.name))
                when (state) {
                    XRackApplicationState.Active -> {
                        activations += 1
                        view.setValue("activations", XRackValue.Int(activations))
                    }
                    XRackApplicationState.Inactive -> {
                        if (activations > 0) view.setValue("observed-inactive", XRackValue.Bool(true))
                    }
                    XRackApplicationState.Background -> {
                        if (activations > 0) view.setValue("observed-background", XRackValue.Bool(true))
                    }
                }
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        lifecycle.close()
        view.close()
        super.onDestroy()
    }
}
