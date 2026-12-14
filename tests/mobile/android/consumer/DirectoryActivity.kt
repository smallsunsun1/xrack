package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import android.provider.DocumentsContract
import dev.xrack.platform.XRackDocumentDirectory
import dev.xrack.platform.XRackDocumentPicker
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class DirectoryActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var folder: XRackDocumentDirectory? = null

    private val preferences get() = getSharedPreferences("xrack-folder-fixture", MODE_PRIVATE)
    private val bookmark get() = preferences.getString("folder", null)
    private val writable get() = preferences.getBoolean("writable", false)

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "directory.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "DirectoryConsumer")
        refresh()
        view.on("choose-folder") {
            submit { remember(writable = false) }
            null
        }
        view.on("choose-writable-folder") {
            submit { remember(writable = true) }
            null
        }
        view.on("restore-folder") {
            submit {
                folder = XRackDocumentDirectory.restore(this@DirectoryActivity, checkNotNull(bookmark), writable)
                "Folder restored"
            }
            null
        }
        view.on("read-note") {
            submit { readNote(4096) }
            null
        }
        view.on("read-limited") {
            submit { readNote(1) }
            null
        }
        view.on("save-report") {
            submit {
                val destination = checkNotNull(folder)
                val exports = destination.entries().firstOrNull { it.name == "exports" }
                    ?: destination.createDirectory("exports")
                exports.createFile("report.txt", "text/plain", "Saved report in authorized directory".encodeToByteArray())
                "Report saved"
            }
            null
        }
        view.on("read-report") {
            submit {
                val exports = checkNotNull(folder).entries().single { it.name == "exports" }
                exports.entries().single { it.name == "report.txt" }.read(4096).decodeToString()
            }
            null
        }
        view.on("forget-folder") {
            submit {
                val saved = checkNotNull(bookmark)
                XRackDocumentDirectory.releaseAccess(this@DirectoryActivity, saved)
                preferences.edit().remove("folder").remove("writable").apply()
                folder = null
                val restored = runCatching { XRackDocumentDirectory.restore(this@DirectoryActivity, saved) }
                val failure = restored.exceptionOrNull()
                if (failure is CancellationException) throw failure
                check(failure?.message == "Android no longer grants read access to this folder.") {
                    "The released folder still has a read grant."
                }
                "Folder access released"
            }
            null
        }
        setContentView(view)
    }

    private suspend fun remember(writable: Boolean): String {
        val documents = DocumentsContract.buildDocumentUri(
            "com.android.externalstorage.documents", "primary:Documents",
        )
        val selected = XRackDocumentPicker.pickDirectory(this, documents, writable)
            ?: return "Folder selection canceled"
        preferences.edit().putString("folder", selected.bookmark).putBoolean("writable", selected.isWritable).apply()
        folder = selected
        return "Folder remembered"
    }

    private suspend fun readNote(limit: Int): String {
        val notes = checkNotNull(folder).entries().single { it.name == "notes" && it.isDirectory }
        val file = notes.entries().single { it.name == "field-note.txt" && !it.isDirectory }
        return file.read(limit).decodeToString()
    }

    private fun refresh() {
        view.setValue("opened", XRackValue.Bool(folder != null))
        view.setValue("remembered", XRackValue.Bool(bookmark != null))
    }

    private fun submit(operation: suspend () -> String) {
        view.setValue("busy", XRackValue.Bool(true))
        scope.launch {
            try {
                val message = operation()
                refresh()
                view.setValue("status", XRackValue.String(message))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                view.setValue("status", XRackValue.String(error.message ?: "Folder operation failed"))
            } finally {
                if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        super.onDestroy()
    }
}
