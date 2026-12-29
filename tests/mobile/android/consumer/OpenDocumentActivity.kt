package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackDocumentPicker
import dev.xrack.platform.XRackOpenDocument
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class OpenDocumentActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var document: XRackOpenDocument? = null
    private var busy = false
    private val preferences get() = getSharedPreferences("xrack-document-editor", MODE_PRIVATE)
    private val bookmark get() = preferences.getString("bookmark", null)

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "open-document.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "OpenDocumentDemo")
        view.on("open-document") { submit { open(writable = true) }; null }
        view.on("open-read-only") { submit { open(writable = false) }; null }
        view.on("restore-document") {
            submit {
                val saved = bookmark ?: error("No saved document")
                val restored = XRackOpenDocument.restore(
                    this@OpenDocumentActivity, saved, preferences.getBoolean("writable", false),
                )
                bind(restored, restored.read(MAX_BYTES).decodeToString(throwOnInvalidSequence = true))
                "Document restored"
            }
            null
        }
        view.on("save-document") {
            submit {
                val data = (view.getValue("draft") as XRackValue.String).value.encodeToByteArray()
                require(data.size <= MAX_BYTES) { "The editor accepts at most 1 MiB." }
                checkNotNull(document) { "No document open" }.replace(data)
                "Document saved"
            }
            null
        }
        view.on("forget-document") {
            submit {
                bookmark?.let { XRackOpenDocument.releaseAccess(this@OpenDocumentActivity, it) }
                withContext(Dispatchers.IO) {
                    check(preferences.edit().remove("bookmark").remove("writable").commit()) {
                        "Could not forget the document bookmark."
                    }
                }
                bind(null, "")
                "Document forgotten"
            }
            null
        }
        setContentView(view)
    }

    private suspend fun open(writable: Boolean): String {
        val previous = bookmark
        val selected = XRackDocumentPicker.openDocument(this, listOf("text/plain"), writable)
            ?: return "Selection canceled"
        val text = selected.read(MAX_BYTES).decodeToString(throwOnInvalidSequence = true)
        withContext(Dispatchers.IO) {
            check(preferences.edit().putString("bookmark", selected.bookmark).putBoolean("writable", writable).commit()) {
                "Could not save the document bookmark."
            }
        }
        bind(selected, text)
        if (previous != null && previous != selected.bookmark) XRackOpenDocument.releaseAccess(this, previous)
        return if (writable) "Opened original" else "Opened read-only"
    }

    private fun bind(open: XRackOpenDocument?, text: String) {
        document = open
        view.setValue("document-name", XRackValue.String(open?.name ?: "No document open"))
        view.invoke("replace-draft", XRackValue.String(text))
        view.setValue("opened", XRackValue.Bool(open != null))
        view.setValue("writable", XRackValue.Bool(open?.isWritable == true))
    }

    private fun submit(operation: suspend () -> String) {
        if (busy) return
        busy = true
        view.setValue("busy", XRackValue.Bool(true))
        scope.launch {
            try {
                val status = operation()
                view.setValue("status", XRackValue.String(status))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                view.setValue("status", XRackValue.String(error.message ?: "Document operation failed"))
            } finally {
                busy = false
                if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        super.onDestroy()
    }

    companion object {
        private const val MAX_BYTES = 1024 * 1024
    }
}
