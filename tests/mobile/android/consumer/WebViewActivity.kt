package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import android.widget.FrameLayout
import dev.xrack.platform.XRackAnchoredWebView
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

class WebViewActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var web: XRackAnchoredWebView? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "web-view.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "AnchoredWebConsumer")
        val host = FrameLayout(this)
        host.addView(view, FrameLayout.LayoutParams(-1, -1))
        setContentView(host)
        val url = checkNotNull(intent.getStringExtra("xrack-web-url"))
        web = view.attachWebView("portal", url, enableMessages = true)
        view.on("send-to-web") {
            web?.postMessage("你好 🌐")
            null
        }
        view.on("close-web") {
            web?.close()
            web = null
            setValue("web-status", XRackValue.String("Webpage closed"))
            null
        }
        scope.launch {
            var visible = false
            while (isActive) {
                val handle = web
                val next = handle?.isVisible == true
                if (next != visible) {
                    visible = next
                    view.setValue("portal-visible", XRackValue.Bool(next))
                }
                handle?.takeMessage()?.let { view.setValue("web-status", XRackValue.String(it)) }
                delay(50)
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        web?.close()
        view.close()
        super.onDestroy()
    }
}
