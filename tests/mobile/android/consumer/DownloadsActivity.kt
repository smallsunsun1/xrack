package dev.xrack.sdk.consumer

import android.app.Activity
import android.net.Uri
import android.os.Bundle
import dev.xrack.platform.XRackDownloadState
import dev.xrack.platform.XRackDownloads
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class DownloadsActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private lateinit var downloads: XRackDownloads
    private var poll: Job? = null
    private var command: Job? = null
    private val preferences get() = getSharedPreferences("offline-download-demo", MODE_PRIVATE)
    private val downloadId get() = preferences.getLong("download", -1).takeIf { it >= 0 }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        downloads = XRackDownloads(this)
        val module = File(cacheDir, "offline-download.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "DownloadPage")
        view.on("start") {
            submit {
                val endpoint = intent.getStringExtra("download-url") ?: "http://10.0.2.2:8844/file"
                val newId = downloads.enqueue(Uri.parse(endpoint), "XRack offline sample")
                withContext(Dispatchers.IO) {
                    check(preferences.edit().putLong("download", newId).commit()) { "Could not save the download ID." }
                }
                watch()
            }
            null
        }
        view.on("remove") {
            submit {
                poll?.cancel()
                downloadId?.let { downloads.remove(it) }
                withContext(Dispatchers.IO) { preferences.edit().remove("download").commit() }
                report("Download removed")
            }
            null
        }
        view.on("preview") {
            submit {
                val file = downloadId?.let { downloads.status(it)?.file } ?: return@submit
                val header = withContext(Dispatchers.IO) {
                    file.inputStream().use { input ->
                        val bytes = ByteArray(64)
                        val count = input.read(bytes).coerceAtLeast(0)
                        bytes.decodeToString(0, count).substringBefore('\n')
                    }
                }
                view.setValue("details", XRackValue.String(header))
            }
            null
        }
        setContentView(view)
    }

    override fun onStart() {
        super.onStart()
        watch()
    }

    override fun onStop() {
        poll?.cancel()
        super.onStop()
    }

    private fun watch() {
        poll?.cancel()
        val current = downloadId ?: return
        poll = scope.launch {
            try {
                while (true) {
                    val status = downloads.status(current)
                    if (downloadId != current) break
                    val title = when (status?.state) {
                        XRackDownloadState.Queued -> "Queued"
                        XRackDownloadState.Running -> "Downloading"
                        XRackDownloadState.Completed -> "Downloaded"
                        XRackDownloadState.Failed -> "Download failed (${status.errorCode})"
                        null -> "Download unavailable"
                    }
                    val active = status?.state == XRackDownloadState.Queued || status?.state == XRackDownloadState.Running
                    val bytes = status?.receivedBytes ?: 0
                    val total = status?.totalBytes ?: 0
                    report(title, active, status?.file != null, bytes, total)
                    if (!active) break
                    delay(250)
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                report(error.message ?: "Download status unavailable")
            }
        }
    }

    private fun report(title: String, active: Boolean = false, hasFile: Boolean = false, bytes: Long = 0, total: Long = 0) {
        view.setValue("status", XRackValue.String(title))
        view.setValue("active", XRackValue.Bool(active))
        view.setValue("has-file", XRackValue.Bool(hasFile))
        view.setValue("details", XRackValue.String(if (bytes > 0) "$bytes bytes received" else ""))
        view.setValue("fraction", XRackValue.Float(if (total > 0) bytes.toDouble() / total else 0.0))
    }

    private fun submit(action: suspend () -> Unit) {
        if (command?.isActive == true) return
        command = scope.launch {
            try {
                action()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                report(error.message ?: "Download operation failed")
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        super.onDestroy()
    }
}
