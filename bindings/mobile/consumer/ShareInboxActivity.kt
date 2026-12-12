package dev.xrack.sdk.consumer

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import dev.xrack.platform.XRackShareInbox
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

class ShareInboxActivity : Activity() {
    private val scope = MainScope()
    private val serial = Mutex()
    private lateinit var inbox: XRackShareInbox
    private lateinit var view: XRackSurfaceView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        inbox = XRackShareInbox(this)
        val module = File(cacheDir, "share-inbox.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "ShareInboxPage")
        view.on("refresh") {
            update { null }
            null
        }
        view.on("acknowledge") { values ->
            val id = (values.single() as XRackValue.String).value
            update {
                inbox.acknowledge(id)
                "Share imported"
            }
            null
        }
        setContentView(view)
        if (savedInstanceState == null) receive(intent) else update { null }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    private fun receive(intent: Intent) {
        update {
            if (!XRackShareInbox.accepts(intent)) return@update null
            inbox.accept(intent, maxTotalBytes = 4096L)
            "Share saved"
        }
    }

    private fun update(operation: suspend () -> String?) {
        scope.launch {
            serial.withLock {
                try {
                    val status = try {
                        operation()
                    } catch (canceled: CancellationException) {
                        throw canceled
                    } catch (error: Exception) {
                        "Inbox operation failed: ${error.message}"
                    }
                    val pending = inbox.pending()
                    val share = pending.firstOrNull()
                    val contents = withContext(Dispatchers.IO) {
                        share?.let { item ->
                            (listOfNotNull(item.text) + item.files.map { it.readText().trim() }).joinToString(" | ")
                        }.orEmpty()
                    }
                    view.setInt("pending", pending.size.toLong())
                    view.setValue("delivery-id", XRackValue.String(share?.id.orEmpty()))
                    view.setValue("contents", XRackValue.String(contents))
                    status?.let { view.setValue("status", XRackValue.String(it)) }
                } catch (canceled: CancellationException) {
                    throw canceled
                } catch (error: Exception) {
                    view.setValue("status", XRackValue.String(error.message ?: "Could not read the inbox"))
                }
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        super.onDestroy()
    }
}
