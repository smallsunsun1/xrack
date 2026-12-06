package dev.xrack.platform

import android.graphics.Bitmap
import android.net.Uri
import android.view.Gravity
import android.view.ViewGroup
import android.webkit.WebMessage
import android.webkit.WebMessagePort
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import java.util.UUID

internal class XRackWebView(activity: XRackActivity, token: Long, origin: String) : WebView(activity) {
    companion object {
        private val installBridge = """
            window.addEventListener('message', function xrackMessagePort(event) {
                if (event.data !== '__XRACK_HANDSHAKE__' || event.ports.length !== 1) return;
                window.removeEventListener('message', xrackMessagePort);
                const port = event.ports[0];
                window.xrackPostMessage = text => {
                    if (typeof text === 'string') port.postMessage(text);
                };
                window.dispatchEvent(new Event('xrack-ready'));
            });
        """.trimIndent()
    }

    private var port: WebMessagePort? = null
    private var navigation = 0
    private var disposed = false

    init {
        visibility = GONE
        settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
        }
        webViewClient = object : WebViewClient() {
            override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                navigation++
                closePort()
            }

            override fun onPageFinished(view: WebView, url: String?) {
                if (origin.isEmpty() || disposed || port != null) return
                val generation = navigation
                // A per-document token prevents frames from supplying the bridge's port.
                val handshake = "xrack:message-port:${UUID.randomUUID()}"
                view.evaluateJavascript(installBridge.replace("__XRACK_HANDSHAKE__", handshake)) {
                    if (disposed || navigation != generation || port != null) return@evaluateJavascript
                    val (incoming, outgoing) = view.createWebMessageChannel()
                    port = incoming
                    incoming.setWebMessageCallback(object : WebMessagePort.WebMessageCallback() {
                        override fun onMessage(source: WebMessagePort, message: WebMessage) {
                            val text = message.data
                            if (port == incoming && !disposed && text != null && text.length <= 64 * 1024) {
                                activity.webViewEvent(token, 2, text)
                            }
                        }
                    })
                    view.postWebMessage(WebMessage(handshake, arrayOf(outgoing)), Uri.parse(origin))
                }
            }
        }
    }

    fun place(x: Int, y: Int, width: Int, height: Int, visible: Boolean) {
        if (visible) {
            layoutParams = FrameLayout.LayoutParams(
                width.coerceAtLeast(1), height.coerceAtLeast(1), Gravity.TOP or Gravity.LEFT,
            ).apply {
                leftMargin = x
                topMargin = y
            }
        }
        visibility = if (visible) VISIBLE else GONE
    }

    private fun closePort() {
        port?.close()
        port = null
    }

    fun dispose() {
        disposed = true
        closePort()
        stopLoading()
        (parent as? ViewGroup)?.removeView(this)
        destroy()
    }
}
