package dev.xrack.platform

import android.app.Activity
import android.content.pm.PackageManager
import android.graphics.pdf.PdfRenderer
import android.os.Bundle
import android.os.CancellationSignal
import android.os.OperationCanceledException
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintJob
import android.print.PrintJobInfo
import android.print.PrintManager
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Submit a local PDF through the system print panel. */
object XRackPdfPrinting {
    private val presenting = mutableSetOf<Activity>()

    /** Returns true after the system accepts the job, including Save as PDF. */
    suspend fun print(activity: Activity, pdf: File, title: String): Boolean =
        withContext(Dispatchers.Main.immediate) {
            require(pdf.isAbsolute && title.isNotBlank()) { "Printing requires an absolute PDF path and a job name." }
            check(activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PRINTING)) {
                "Printing is unavailable on this device."
            }
            check(!activity.isFinishing && !activity.isDestroyed && presenting.add(activity)) {
                "Printing requires a visible Activity with no open print panel."
            }
            var snapshot: File? = null
            try {
                val (file, pages) = withContext(Dispatchers.IO) {
                    require(pdf.isFile) { "Choose an existing PDF file." }
                    val copy = File.createTempFile("xrack-print-", ".pdf", activity.cacheDir)
                    snapshot = copy
                    pdf.copyTo(copy, overwrite = true)
                    copy to pageCount(copy)
                }
                coroutineScope {
                    val adapter = PdfAdapter(file, pages, title, this)
                    val manager = checkNotNull(activity.getSystemService(PrintManager::class.java)) {
                        "Android's print service is unavailable."
                    }
                    val job = checkNotNull(manager.print(title, adapter, null)) {
                        "Android could not open the print panel."
                    }
                    waitForSubmission(job, adapter)
                }
            } finally {
                presenting.remove(activity)
                withContext(Dispatchers.IO + NonCancellable) { snapshot?.delete() }
            }
        }

    private fun pageCount(file: File): Int {
        val descriptor = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        val renderer = try {
            PdfRenderer(descriptor)
        } catch (error: Exception) {
            descriptor.close()
            throw error
        }
        return renderer.use {
            check(it.pageCount > 0) { "The PDF has no pages." }
            it.pageCount
        }
    }

    private suspend fun waitForSubmission(job: PrintJob, adapter: PdfAdapter): Boolean =
        withContext(Dispatchers.IO) {
            var state = job.info.state
            while (state == PrintJobInfo.STATE_CREATED) {
                val finishedAt = adapter.finishedAt
                if (finishedAt != 0L && SystemClock.elapsedRealtime() - finishedAt > 5000L) {
                    throw IOException("Android did not report the print job outcome.")
                }
                delay(120)
                state = job.info.state
            }
            if (state == PrintJobInfo.STATE_FAILED) throw IOException("Android could not submit the PDF.")
            state != PrintJobInfo.STATE_CANCELED
        }

    private class PdfAdapter(
        private val file: File,
        private val pageCount: Int,
        private val title: String,
        private val operations: CoroutineScope,
    ) : PrintDocumentAdapter() {
        @Volatile var finishedAt = 0L
            private set

        override fun onLayout(
            oldAttributes: PrintAttributes?, newAttributes: PrintAttributes,
            signal: CancellationSignal, callback: LayoutResultCallback, extras: Bundle?,
        ) {
            if (signal.isCanceled) {
                callback.onLayoutCancelled()
                return
            }
            val document = PrintDocumentInfo.Builder(title)
                .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
                .setPageCount(pageCount)
                .build()
            // A fixed PDF retains its original page geometry when print attributes change.
            callback.onLayoutFinished(document, oldAttributes != newAttributes)
        }

        override fun onWrite(
            pages: Array<out PageRange>, destination: ParcelFileDescriptor,
            signal: CancellationSignal, callback: WriteResultCallback,
        ) {
            operations.launch(start = CoroutineStart.UNDISPATCHED) {
                try {
                    ParcelFileDescriptor.AutoCloseOutputStream(destination).use { output ->
                        withContext(Dispatchers.IO) {
                            file.inputStream().use { input ->
                                val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                                while (true) {
                                    signal.throwIfCanceled()
                                    val count = input.read(buffer)
                                    if (count < 0) break
                                    output.write(buffer, 0, count)
                                }
                            }
                        }
                    }
                    signal.throwIfCanceled()
                    // The spooler trims the file using the actual range we wrote.
                    callback.onWriteFinished(arrayOf(PageRange(0, pageCount - 1)))
                } catch (_: OperationCanceledException) {
                    callback.onWriteCancelled()
                } catch (error: CancellationException) {
                    callback.onWriteCancelled()
                    throw error
                } catch (error: IOException) {
                    callback.onWriteFailed(error.message ?: "Could not write the PDF.")
                }
            }
        }

        override fun onFinish() {
            finishedAt = SystemClock.elapsedRealtime()
        }
    }
}
