package dev.xrack.platform

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.ContextWrapper
import android.net.Uri
import android.webkit.MimeTypeMap
import java.io.File
import java.util.Locale
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine

internal data class XRackDialogRequest(
    val id: Long,
    val mode: Int,
    val title: String,
    val text: String,
    val directory: String,
    val extensions: Array<String>,
    val exportSource: String,
    val exportName: String,
)

internal tailrec fun Context.xrackHostActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> if (baseContext !== this) baseContext.xrackHostActivity() else null
    else -> null
}

internal class XRackNativeDialogs(
    private val context: Context,
    private val token: () -> Long,
    private val take: (Long) -> XRackDialogRequest?,
    private val isCurrent: (Long, Long) -> Boolean,
    private val finish: (Long, Long, Int, Array<String>, String) -> Boolean,
    private val wake: () -> Unit,
) {
    private data class Pending(val token: Long, val id: Long, val job: Job)

    private val scope = CoroutineScope(Dispatchers.Main.immediate)
    private val copies = mutableListOf<XRackOpenedDocuments>()
    private var pending: Pending? = null

    fun synchronize(canPresent: Boolean) {
        val mounted = token()
        pending?.let {
            if (it.token != mounted || !isCurrent(it.token, it.id)) it.job.cancel()
            return
        }
        if (mounted == 0L || !canPresent) return
        val request = take(mounted) ?: return
        val job = scope.launch(start = CoroutineStart.LAZY) { deliver(mounted, request) }
        pending = Pending(mounted, request.id, job)
        job.start()
    }

    fun cancel() { pending?.job?.cancel() }

    fun close() {
        val previous = pending
        pending = null
        previous?.job?.cancel()
        copies.forEach(XRackOpenedDocuments::close)
        copies.clear()
    }

    private suspend fun deliver(mounted: Long, request: XRackDialogRequest) {
        var batch: XRackOpenedDocuments? = null
        var code = -2
        var error = ""
        try {
            val activity = checkNotNull(context.xrackHostActivity()) { "The system dialog requires an Android Activity." }
            code = when (request.mode) {
                in 0..3 -> {
                    batch = openDocuments(activity, request)
                    if (batch == null) 0 else 1
                }
                4 -> throw IllegalStateException(request.text.ifEmpty { "Set an export source to save a file on Android." })
                9 -> if (XRackDocumentPicker.exportFile(
                        activity, File(request.exportSource), request.exportName, null, Long.MAX_VALUE,
                    )) 6 else 0
                else -> showMessage(activity, request)
            }
        } catch (canceled: CancellationException) {
            throw canceled
        } catch (failure: Exception) {
            code = -1
            error = failure.message ?: "Could not present the system dialog."
        } finally {
            try {
                if (pending?.id == request.id && token() == mounted) {
                    pending = null
                    val paths = batch?.files?.map(File::getAbsolutePath)?.toTypedArray() ?: emptyArray()
                    if (finish(mounted, request.id, code, paths, error) && token() == mounted) {
                        batch?.let { copies += it }
                        batch = null
                    }
                    wake()
                }
            } finally {
                batch?.close()
            }
        }
    }

    private suspend fun openDocuments(activity: Activity, request: XRackDialogRequest): XRackOpenedDocuments? {
        val initial = Uri.parse(request.directory).takeIf { it.scheme == "content" }
        if (request.mode >= 2) {
            return XRackDocumentPicker.importFolders(activity, initial, request.mode == 3) { count ->
                when (alert(
                    activity, activity.getString(R.string.xrack_folder_batch_title),
                    activity.getString(R.string.xrack_folder_batch_count, count),
                    R.string.xrack_folder_batch_import, R.string.xrack_folder_batch_add, true,
                )) {
                    2 -> XRackDocumentPicker.FolderChoice.IMPORT
                    4 -> XRackDocumentPicker.FolderChoice.ADD
                    else -> XRackDocumentPicker.FolderChoice.CANCEL
                }
            }
        }
        val extensions = request.extensions.map { it.lowercase(Locale.ROOT) }.toSet()
        val filter = extensions.isNotEmpty() && "*" !in extensions
        val types = if (filter) extensions.map(MimeTypeMap.getSingleton()::getMimeTypeFromExtension) else emptyList()
        val mime = if (types.isEmpty() || types.any { it == null }) listOf("*/*") else types.filterNotNull().distinct()
        return XRackDocumentPicker.pickFiles(
            activity, mime, if (request.mode == 0) 1 else 32, 64L * 1024 * 1024, request.title, initial,
        ) { file ->
            check(!filter || file.extension.lowercase(Locale.ROOT) in extensions) {
                "The selected document does not match the requested file types."
            }
            file
        }
    }

    private suspend fun showMessage(activity: Activity, request: XRackDialogRequest): Int {
        val question = request.mode == 7 || request.mode == 8
        val button = alert(
            activity, request.title, request.text,
            if (question) R.string.xrack_dialog_yes else android.R.string.ok,
            if (question) R.string.xrack_dialog_no else null,
            request.mode == 6 || request.mode == 8,
        )
        return if (button == 2 && question) 3 else button
    }

    private suspend fun alert(
        activity: Activity, title: String, message: String, positive: Int, negative: Int?, cancel: Boolean,
    ): Int = suspendCancellableCoroutine { reply ->
        check(!activity.isDestroyed && !activity.isFinishing) { "The system dialog requires an active Android Activity." }
        var selection = 5
        val builder = AlertDialog.Builder(activity)
            .setTitle(title.takeIf(String::isNotEmpty))
            .setMessage(message.takeIf(String::isNotEmpty))
            .setPositiveButton(positive) { _, _ -> selection = 2 }
        if (negative != null) builder.setNegativeButton(negative) { _, _ -> selection = 4 }
        if (cancel) builder.setNeutralButton(android.R.string.cancel) { _, _ -> selection = 5 }
        val panel = builder.create()
        panel.setOnDismissListener { if (reply.isActive) reply.resume(selection) }
        reply.invokeOnCancellation { activity.runOnUiThread { panel.dismiss() } }
        if (reply.isActive) panel.show()
    }
}
