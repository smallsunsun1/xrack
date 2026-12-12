package dev.xrack.platform

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import java.io.File
import java.io.IOException
import java.util.UUID
import androidx.annotation.WorkerThread
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

enum class XRackDownloadState { Queued, Running, Completed, Failed }

data class XRackDownloadStatus(
    val state: XRackDownloadState,
    val receivedBytes: Long,
    val totalBytes: Long?,
    val file: File? = null,
    val errorCode: Int? = null,
)

/** Downloads owned by the system and associated with the host application. */
class XRackDownloads(context: Context) {
    private val app = context.applicationContext
    private val manager: DownloadManager = checkNotNull(app.getSystemService(DownloadManager::class.java))
    private val files = app.getSharedPreferences("dev.xrack.platform.downloads", Context.MODE_PRIVATE)

    /** Enqueue an HTTP or HTTPS download and return the ID to save with the app's state. */
    suspend fun enqueue(url: Uri, title: String? = null): Long {
        var enqueued: Long? = null
        try {
            return withContext(Dispatchers.IO) { enqueueOnWorker(url, title).also { enqueued = it } }
        } catch (error: CancellationException) {
            // Cancellation can discard the result as withContext returns to the caller.
            enqueued?.let { id ->
                withContext(NonCancellable) {
                    try {
                        remove(id)
                    } catch (cleanup: Exception) {
                        error.addSuppressed(cleanup)
                    }
                }
            }
            throw error
        }
    }

    @WorkerThread
    internal fun enqueueOnWorker(url: Uri, title: String?): Long {
        require((url.scheme == "http" || url.scheme == "https") && !url.host.isNullOrEmpty()) {
            "A download needs an HTTP or HTTPS URL."
        }
        val directory = downloadDirectory() ?: throw IOException("The downloads directory is unavailable.")
        if (!directory.isDirectory && !directory.mkdirs() && !directory.isDirectory) {
            throw IOException("Could not create the downloads directory.")
        }
        val fileName = UUID.randomUUID().toString()
        val request = DownloadManager.Request(url)
            .setDestinationInExternalFilesDir(app, null, "$directoryName/$fileName")
        if (title != null) request.setTitle(title)
        val id = manager.enqueue(request)
        if (id < 0) throw IOException("Android could not enqueue the download.")
        if (!files.edit().putString(id.toString(), fileName).commit()) {
            manager.remove(id)
            throw IOException("Could not save the download ID.")
        }
        return id
    }

    /** Query a saved ID, including after a process restart. */
    suspend fun status(id: Long): XRackDownloadStatus? = withContext(Dispatchers.IO) { statusOnWorker(id) }

    /** Cancel an active download or remove its completed file. */
    suspend fun remove(id: Long): Boolean = withContext(Dispatchers.IO) { removeOnWorker(id) }

    @WorkerThread
    internal fun removeOnWorker(id: Long): Boolean {
        val key = id.toString()
        if (!files.contains(key)) return false
        manager.remove(id)
        if (!files.edit().remove(key).commit()) throw IOException("Could not forget the download ID.")
        return true
    }

    private fun downloadDirectory(): File? = app.getExternalFilesDir(null)?.resolve(directoryName)

    @WorkerThread
    internal fun statusOnWorker(id: Long): XRackDownloadStatus? {
        // The provider may omit COLUMN_LOCAL_URI while a task is queued or after failure.
        val fileName = files.getString(id.toString(), null) ?: return null
        return manager.query(DownloadManager.Query().setFilterById(id))?.use { row ->
            if (!row.moveToFirst()) return null
            val received = row.getLong(row.getColumnIndexOrThrow(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR))
            val total = row.getLong(row.getColumnIndexOrThrow(DownloadManager.COLUMN_TOTAL_SIZE_BYTES))
                .takeIf { it >= 0 }
            when (row.getInt(row.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS))) {
                DownloadManager.STATUS_SUCCESSFUL -> {
                    val file = downloadDirectory()?.resolve(fileName)
                    if (file?.isFile == true) {
                        XRackDownloadStatus(XRackDownloadState.Completed, received, total, file = file)
                    } else {
                        XRackDownloadStatus(XRackDownloadState.Failed, received, total, errorCode = DownloadManager.ERROR_FILE_ERROR)
                    }
                }
                DownloadManager.STATUS_FAILED -> XRackDownloadStatus(
                    XRackDownloadState.Failed, received, total,
                    errorCode = row.getInt(row.getColumnIndexOrThrow(DownloadManager.COLUMN_REASON)),
                )
                DownloadManager.STATUS_RUNNING -> XRackDownloadStatus(XRackDownloadState.Running, received, total)
                else -> XRackDownloadStatus(XRackDownloadState.Queued, received, total)
            }
        }
    }

    private companion object {
        const val directoryName = "xrack-downloads"
    }
}
