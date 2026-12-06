package dev.xrack.platform

import android.content.Context
import android.content.Intent
import java.io.File

/** Entry point for an Android app using the XRack runtime AAR. */
object XRackSdk {
    /**
     * Opens a compiled XR module from an app-owned file. Keep its resources alongside
     * the module until the XRack activity closes.
     */
    @JvmStatic
    fun createIntent(context: Context, module: File, exportedComponent: String): Intent {
        require(exportedComponent.isNotBlank()) { "Specify an exported XRack component." }
        return Intent(context, XRackActivity::class.java)
            .putExtra("dev.xrack.sdk.module", module.absolutePath)
            .putExtra("dev.xrack.sdk.component", exportedComponent)
    }
}
