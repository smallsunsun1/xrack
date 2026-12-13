package dev.xrack.platform

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Declare the app's concrete subclass as a service protected by BIND_JOB_SERVICE. */
abstract class XRackBackgroundJob : JobService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val running = mutableMapOf<Int, Job>()

    /** Runs on Dispatchers.IO. Return false to ask the system to retry. */
    protected abstract suspend fun execute(id: Int): Boolean

    final override fun onStartJob(params: JobParameters): Boolean {
        val id = params.jobId
        val job = scope.launch(start = CoroutineStart.LAZY) {
            val success = try {
                withContext(Dispatchers.IO) { execute(id) }
            } catch (_: CancellationException) {
                // A timed out worker may still have an active parent job. Only
                // a stopped/cancelled system job should skip jobFinished.
                coroutineContext.ensureActive()
                false
            } catch (_: Exception) {
                false
            }
            if (running[id] === coroutineContext[Job]) {
                running.remove(id)
                jobFinished(params, !success)
            }
        }
        running.put(id, job)?.cancel()
        job.start()
        return true
    }

    final override fun onStopJob(params: JobParameters): Boolean {
        val job = running.remove(params.jobId) ?: return false
        job.cancel()
        return true
    }

    override fun onDestroy() {
        running.clear()
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        @JvmOverloads
        fun schedule(context: Context, service: Class<out XRackBackgroundJob>, id: Int,
                     delayMillis: Long = 0, network: Boolean = true, persistAfterReboot: Boolean = false): Boolean {
            require(delayMillis >= 0)
            val builder = JobInfo.Builder(id, ComponentName(context, service))
                .setMinimumLatency(delayMillis)
                .setPersisted(persistAfterReboot)
            if (network) builder.setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            val scheduler = checkNotNull(context.getSystemService(JobScheduler::class.java))
            return scheduler.schedule(builder.build()) == JobScheduler.RESULT_SUCCESS
        }

        fun cancel(context: Context, id: Int) = checkNotNull(context.getSystemService(JobScheduler::class.java)).cancel(id)
    }
}
