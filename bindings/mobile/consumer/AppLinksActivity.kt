package dev.xrack.sdk.consumer

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import dev.xrack.platform.XRackAppLinks
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File

/** Hosts the same link demo that the SwiftPM consumer loads. */
class AppLinksActivity : Activity() {
    private lateinit var view: XRackSurfaceView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = File(cacheDir, "app-links.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "AppLinksConsumer")
        if (savedInstanceState == null) {
            receive(intent)
        } else {
            savedInstanceState.getString("route")?.let { view.setValue("route", XRackValue.String(it)) }
            view.setInt("deliveries", savedInstanceState.getLong("deliveries"))
        }
        val host = this
        val targets: Map<String, () -> Boolean> = mapOf(
            "open-browser" to { XRackAppLinks.openExternalUrl(host, "http://127.0.0.1:9/") },
            "open-settings" to { XRackAppLinks.openAppSettings(host) },
            "open-unhandled" to { XRackAppLinks.openExternalUrl(host, "xrack-unhandled-link://test") },
            "open-blocked" to { XRackAppLinks.openExternalUrl(host, "file:///xrack-test") },
        )
        for ((callback, launch) in targets) {
            view.on(callback) {
                val status = try {
                    if (launch()) "System accepted the request" else "No app could open the link"
                } catch (_: IllegalArgumentException) {
                    "Link was rejected"
                }
                view.setValue("status", XRackValue.String(status))
                null
            }
        }
        setContentView(view)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        receive(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        val route = view.getValue("route") as? XRackValue.String
        outState.putString("route", route?.value)
        outState.putLong("deliveries", view.getInt("deliveries"))
    }

    override fun onDestroy() {
        view.close()
        super.onDestroy()
    }

    private fun receive(intent: Intent?) {
        val link = XRackAppLinks.incomingUrl(intent) ?: return
        if (link.scheme != "xrack-sdk-links" || link.host != "orders") return
        val order = link.pathSegments.singleOrNull()?.toIntOrNull() ?: return
        val note = link.getQueryParameter("note").orEmpty()
        view.setValue("route", XRackValue.String("Order $order: $note"))
        view.setInt("deliveries", view.getInt("deliveries") + 1)
    }
}
