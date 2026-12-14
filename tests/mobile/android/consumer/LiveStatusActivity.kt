package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackSurfaceView
import java.io.File

class LiveStatusActivity : Activity() {
    private lateinit var view: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "live-status.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "LiveStatusConsumer")
        setContentView(view)
    }

    override fun onDestroy() {
        view.close()
        super.onDestroy()
    }
}
