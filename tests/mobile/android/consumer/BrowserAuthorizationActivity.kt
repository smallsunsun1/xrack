package dev.xrack.sdk.consumer

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import dev.xrack.platform.XRackAppLinks
import dev.xrack.platform.XRackAuthorizationResponse
import dev.xrack.platform.XRackBrowserAuthorization
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File

class BrowserAuthorizationActivity : Activity() {
    private lateinit var view: XRackSurfaceView
    private var pending: XRackBrowserAuthorization? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "browser-authorization.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "BrowserSignIn")
        view.on("begin") { begin(); null }
        view.on("cancel") { finishAuthorization("Sign-in canceled"); null }
        setContentView(view)
        receive(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        receive(intent)
    }

    override fun onDestroy() {
        pending?.close()
        view.close()
        super.onDestroy()
    }

    private fun begin() {
        try {
            val authorization = XRackBrowserAuthorization(
                "https://localhost:9443/authorize", "xrack-demo", "dev.xrack.oauth-sdk://return/sign-in", "read",
            )
            pending?.close()
            pending = authorization
            view.setValue("waiting", XRackValue.Bool(true))
            view.setValue("status", XRackValue.String("Waiting for the browser"))
            if (!XRackAppLinks.openExternalUrl(this, authorization.authorizationUrl.toString())) {
                finishAuthorization("Could not open the system browser")
            }
        } catch (_: RuntimeException) {
            finishAuthorization("Could not start browser authorization")
        }
    }

    private fun receive(intent: Intent?) {
        val url = XRackAppLinks.incomingUrl(intent) ?: return
        when (pending?.receive(url)) {
            is XRackAuthorizationResponse.Code -> finishAuthorization("Authorization code received")
            is XRackAuthorizationResponse.Denied -> finishAuthorization("Authorization declined")
            null -> {}
        }
    }

    private fun finishAuthorization(status: String) {
        pending?.close()
        pending = null
        view.setValue("waiting", XRackValue.Bool(false))
        view.setValue("status", XRackValue.String(status))
    }
}
