package dev.xrack.extensions

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.util.Log
import android.widget.Button
import android.widget.FrameLayout
import dev.xrack.platform.*
import java.io.File
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout

class RefreshOrders : XRackBackgroundJob() {
    override suspend fun execute(id: Int): Boolean {
        // A real app syncs its data here and emits only a stable work identifier.
        val inserted = XRackDeliveryInbox(this).enqueue(XRackDelivery("refresh-$id", "orders/42"))
        Log.i("Orders", "refresh completed inserted=$inserted")
        return true
    }
}

class OrdersActivity : Activity() {
    private val scope = MainScope()
    private var delivery: Job? = null
    private val incoming = Channel<XRackDelivery>(128)
    private lateinit var host: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "orders.mlir")
        assets.open(module.name).use { input -> module.outputStream().use { input.copyTo(it) } }
        host = XRackSurfaceView(this)
        host.frameProfiler = XRackFrameProfiler()
        val probe = intent.getBooleanExtra("clip-probe", false)
        val motion = intent.getStringExtra("motion")
        if (motion in setOf("MotionList", "MotionCards", "MotionDrag")) {
            host.open(module, checkNotNull(motion))
            setContentView(host)
            scope.launch { profileMotion(motion) }
            return
        }
        host.open(module, if (probe) "NativeClipProbe" else "OrderWorkspace", state?.getByteArray("orders"))
        setContentView(FrameLayout(this).apply { addView(host, FrameLayout.LayoutParams(-1, -1)) })
        val registry = XRackNativeViews()
        registry.register("repeat-order") { ui ->
            val button = Button(this).apply {
                text = "Open same order"
                isAllCaps = false
                setOnClickListener {
                    ui.invoke("open-order", ui.getValue("current-order"))
                    ui.frameProfiler?.summary()?.let { stats ->
                        val summary = "Host P95 %.1f ms • %d submissions / %d samples".format(
                            stats.p95Ms, stats.submitted, stats.samples,
                        )
                        ui.setValue("frame-report", XRackValue.String(summary))
                    }
                }
            }
            XRackNativeContent(button, { Log.i("Orders", "visible=$it") }, { Log.i("Orders", "disposed") })
        }
        val overlay = registry.mount(host, "portal", "repeat-order")
        if (probe) {
            host.on("release-view") { overlay.close(); null }
            return
        }
        if (intent.getBooleanExtra("verify", false)) verifyAudio()
        if (intent.getBooleanExtra("profile-orders", false)) scope.launch { profileVisits() }
        scope.launch {
            val inbox = XRackDeliveryInbox(this@OrdersActivity)
            for (event in incoming) {
                try {
                    inbox.enqueue(event)
                } catch (problem: Exception) {
                    Log.e("Orders", "Could not persist incoming order: ${problem.javaClass.simpleName}")
                }
            }
        }
        receive(intent)
        if (state == null && intent.getBooleanExtra("refresh", false)) {
            val id = intent.getIntExtra("refresh-id", 42)
            check(XRackBackgroundJob.schedule(this, RefreshOrders::class.java, id, network = false))
        }
    }

    // Standalone benchmark mode. Advance only after a submitted drawable, never
    // by a fixed guess at the refresh rate. No logging inside the measured loop.
    private suspend fun profileVisits() {
        val sampler = checkNotNull(host.frameProfiler)
        withTimeout(30000) { while (host.submittedFrameCount == 0L) delay(8) }
        delay(600)
        val rows = mutableListOf("step,action_ns," + sampler.csv().lineSequence().first())
        repeat(72) { step ->
            delay(40)
            val before = host.submittedFrameCount
            sampler.reset()
            val start = System.nanoTime()
            if (step % 2 == 0) host.invoke("open-order", XRackValue.String("57"))
            else host.invoke("pop-visit")
            val action = System.nanoTime() - start
            withTimeout(10000) { while (host.submittedFrameCount == before) delay(4) }
            check(host.getInt("depth") == if (step % 2 == 0) 2L else 1L)
            val row = sampler.csv().lineSequence().first { it.startsWith("1,") }
            rows.add("$step,$action,$row")
        }
        rows.forEach { Log.i("XRackBench", it) }
        Log.i("XRackBench", "complete")
    }

    private suspend fun profileMotion(name: String) {
        val sampler = checkNotNull(host.frameProfiler)
        withTimeout(30000) { while (host.submittedFrameCount == 0L) delay(8) }
        delay(450)
        sampler.reset()
        Log.i("XRackMotion", "ready $name")
        if (name == "MotionCards") host.invoke("start")
        delay(5000)
        val rows = sampler.csv().trim().lines()
        for (line in rows) Log.i("XRackMotion", line)
        Log.i("XRackMotion", "done ${host.getInt("changes")} ${rows.size - 1}")
    }

    private fun verifyAudio() {
        val buffer = XRackVoiceJitterBuffer(prefill = 3, capacity = 8)
        fun frame(sequence: Long) = XRackVoiceFrame(sequence, FloatArray(480) { 0.125f })
        check(buffer.offer(frame(12)))
        check(buffer.offer(frame(10)))
        check(buffer.nextFrame() == null)
        check(buffer.offer(frame(11)))
        check(!buffer.offer(frame(11)))
        check((10L..12L).all { buffer.nextFrame()?.sequence == it })
        check(buffer.offer(frame(14)))
        check(buffer.nextFrame()?.samples?.all { it == 0f } == true)
        check(buffer.nextFrame()?.sequence == 14L)
        check(!buffer.offer(frame(13)))
        check(buffer.concealedFrames == 1L && buffer.droppedFrames == 2L)
        check(buffer.offer(frame(1024)) && buffer.nextFrame() == null)
        buffer.reset()
        check(buffer.droppedFrames == 0L && buffer.concealedFrames == 0L)
        val packet = frame(1)
        check(buffer.offer(packet))
        packet.samples[0] = 0.75f
        check(buffer.offer(frame(2)) && buffer.offer(frame(3)))
        check(buffer.nextFrame()?.samples?.first() == 0.125f)
        check(XRackDelivery.fromPush(mapOf("xrack_id" to "bad\nkey", "xrack_route" to "orders/1")) == null)
        val profiler = XRackFrameProfiler(2)
        check(profiler.summary().samples == 0 && profiler.csv().trim().lines().size == 1)
        Log.i("Orders", "voice buffer verified")
    }

    private fun notification(intent: Intent): XRackDelivery? {
        val id = intent.getStringExtra("xrack_id") ?: return null
        val route = intent.getStringExtra("xrack_route") ?: return null
        return XRackDelivery.fromPush(mapOf("xrack_id" to id, "xrack_route" to route))
    }

    private fun receive(intent: Intent) {
        val event = notification(intent) ?: return
        if (incoming.trySend(event).isFailure) Log.w("Orders", "Incoming queue full, sync required")
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    override fun onResume() {
        super.onResume()
        if (intent.hasExtra("motion") || intent.getBooleanExtra("profile-orders", false) || intent.getBooleanExtra("clip-probe", false)) return
        delivery = scope.launch {
            val inbox = XRackDeliveryInbox(this@OrdersActivity)
            inbox.consume { event ->
                if (event.route.matches(Regex("orders/[1-9][0-9]{0,17}"))) {
                    host.invoke("open-order", XRackValue.String(event.route.substringAfter('/')))
                }
            }
        }
    }

    override fun onSaveInstanceState(out: Bundle) {
        if (!intent.hasExtra("motion") && !intent.getBooleanExtra("clip-probe", false)) {
            out.putByteArray("orders", host.saveState("visits", "serial", "show-native"))
        }
        super.onSaveInstanceState(out)
    }

    override fun onPause() {
        delivery?.cancel()
        delivery = null
        Log.i("Orders", "profile=" + host.frameProfiler?.summary())
        super.onPause()
    }

    override fun onDestroy() {
        scope.cancel()
        host.close()
        super.onDestroy()
    }
}
