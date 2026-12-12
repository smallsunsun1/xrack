package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Build
import android.os.Bundle
import dev.xrack.platform.XRackSurfaceView
import java.io.File

class AdaptiveReportsActivity : Activity() {
    private lateinit var view: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "field-reports.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "FieldReports")
        if (Build.VERSION.SDK_INT >= 33) {
            view.installSystemBack(this, ::finishAfterTransition)
        }
        setContentView(view)
    }

    override fun onDestroy() {
        view.close()
        super.onDestroy()
    }
}
