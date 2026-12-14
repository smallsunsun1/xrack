package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackColor
import dev.xrack.platform.XRackColorScheme
import dev.xrack.platform.XRackConnection
import dev.xrack.platform.XRackRowKey
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackSystemBarContent
import dev.xrack.platform.XRackSystemBars
import dev.xrack.sdk.consumer.records.XRackUI
import java.io.File
import java.time.LocalDate
import java.time.LocalTime
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout

class RecordModelsActivity : Activity() {
    private lateinit var view: XRackSurfaceView
    private var pinned: XRackConnection? = null
    private val observations = mutableListOf<XRackConnection>()
    private val scope = MainScope()

    private fun updateBars(scheme: XRackColorScheme) {
        val icons = when (scheme) {
            XRackColorScheme.DARK -> XRackSystemBarContent.Light
            XRackColorScheme.LIGHT -> XRackSystemBarContent.Dark
            XRackColorScheme.SYSTEM -> XRackSystemBarContent.System
        }
        XRackSystemBars(content = icons).applyTo(window)
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "record-models.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        val original = XRackUI.RecordModelsConsumer(view, module)
        val previous = original.globalOrderBook()
        previous.setModelStatus("Pin order")
        previous.setScheme(XRackColorScheme.DARK)
        previous.setDelivery(LocalDate.of(2028, 2, 29))
        check(previous.getBlockedDays().isEmpty())
        val blocked = listOf(LocalDate.of(2028, 2, 29), LocalDate.of(2028, 3, 1))
        previous.setBlockedDays(blocked)
        previous.setPickup(LocalTime.of(16, 45, 21))
        previous.modelSaved().append(XRackUI.Order("Seed", XRackColor(0x334455ffu)))
        val stateBytes = view.saveState(
            "model-status", "OrderBook.model-status", "OrderBook.saved",
            "OrderBook.scheme", "OrderBook.delivery", "OrderBook.pickup", "OrderBook.blocked-days",
        )
        val stale = previous.connectPinned { error("Retired listener received an event") }
        val retiredFlow = previous.watchModelStatus()
        val retiring = previous.observeModelStatus(emitInitial = false) {
            error("Retired component delivered an observation")
        }
        previous.setModelStatus("A queued change")
        val ui = XRackUI.RecordModelsConsumer(view, module, restoring = stateBytes)
        check(!stale.isConnected && !retiring.isConnected)
        check(runCatching { original.watchOrderView() }.isFailure)
        check(runCatching { original.setModelStatus("Wrong window") }.isFailure)
        check(runCatching { original.invokeReplaceModel() }.isFailure)
        check(runCatching { previous.setModelStatus("Wrong tree") }.isFailure)
        check(runCatching { original.globalOrderBook().getSavedCount() }.isFailure)
        val book = ui.globalOrderBook()
        check(book.getModelStatus() == "Pin order" && book.getSavedCount() == 1L)
        check(book.getScheme() == XRackColorScheme.DARK)
        observations += book.observeScheme { updateBars(it) }
        check(book.getDelivery() == LocalDate.of(2028, 2, 29))
        check(book.getBlockedDays() == blocked)
        book.setBlockedDays(emptyList())
        check(book.getBlockedDays().isEmpty())
        check(book.getPickup() == LocalTime.of(16, 45, 21))
        check(book.modelSaved().row(0).title == "Seed")
        check(runCatching { view.global("OrderBook").getValue("hidden") }.isFailure)
        check(runCatching { view.global("OrderBook").observe("hidden") {} }.isFailure)
        view.onObservationError = { _, error -> throw error }
        var changes = 0
        observations += ui.observeOrderView { orders ->
            changes++
            ui.setRowsStatus("Update $changes · " + (orders.firstOrNull()?.title ?: "Empty"))
        }
        check(changes == 1)
        observations += book.observeSaved(emitInitial = false) { saved ->
            ui.setPinStatus("Saved " + (saved.firstOrNull()?.title ?: "Empty"))
        }
        val cancelled = book.observeModelStatus(false) { error("Cancelled observation ran") }
        book.setModelStatus("Temporary")
        cancelled.disconnect()
        book.setModelStatus("Pin order")
        // A new list with equal contents should not produce another update.
        ui.setOrders(ui.getOrders())
        book.onFormatLabel { title -> "Pinned $title" }
        check(book.invokeFormatLabel("Test") == "Pinned Test")
        pinned = book.connectPinned { title ->
            val rows = book.modelSaved()
            val key = rows.key(0)
            rows.append(XRackUI.Order(title, XRackColor(0x6158abffu)))
            rows.move(1, 0)
            check(rows.indexOf(key) == 1 && rows.row(0).title == title)
            book.setScheme(XRackColorScheme.LIGHT)
        }
        val rejected = runCatching {
            view.open(module, "RecordModelsConsumer", restoring = null, expectedInterface = "{}")
        }.exceptionOrNull()
        check(rejected?.message?.contains("public interface differs") == true)
        // A rejected replacement must leave the previously opened component active.
        val orders = ui.modelOrders()
        val mirror = ui.modelOrderView()
        var previousKey: XRackRowKey? = null

        ui.onApplyEdits {
            val first = orders.key(0)
            val second = mirror.key(1)
            check(mirror.count() == 2 && orders.key(1) == second)
            orders.append(XRackUI.Order("Third", XRackColor(0x263c83ffu)))
            orders.move(1, 0)
            check(orders.indexOf(second) == 0)
            val row = checkNotNull(orders.row(second))
            check(orders.replace(second, row.copy(title = "Second updated")))
            check(orders.remove(first))
            check(mirror.count() == 2 && mirror.key(0) == second && mirror.indexOf(first) == null)
            check(mirror.row(0).title == "Second updated")
            previousKey = second
            ui.setModelStatus("Typed edits applied")
        }
        ui.onReplaceModel {
            val oldKey = checkNotNull(previousKey)
            val fresh = XRackUI.Order("Fresh row", XRackColor(0x445577ffu))
            ui.setOrders(listOf(fresh))
            check(orders.indexOf(oldKey) == null && !orders.replace(oldKey, fresh))
            check(mirror.row(0) == fresh)
            ui.setModelStatus("Old row key rejected")
        }
        setContentView(view)
        scope.launch {
            withTimeout(10_000) {
                check(retiredFlow.toList().isEmpty())
                verifyFlowLifetime(module)
            }
            ui.watchOrderView().combine(book.watchSavedCount()) { orders, count ->
                "Stream · ${orders.firstOrNull()?.title ?: "Empty"} · $count saved"
            }.collect { ui.setAsyncStatus(it) }
        }
    }

    private suspend fun verifyFlowLifetime(module: File) = coroutineScope {
        val probe = XRackSurfaceView(this@RecordModelsActivity)
        try {
            val page = XRackUI.RecordModelsConsumer(probe, module)
            val book = page.globalOrderBook()
            val labels = book.watchModelStatus()
            book.setModelStatus("Initial")
            check(withContext(Dispatchers.Default) { labels.first() } == "Initial")
            val updates = Channel<String>(Channel.UNLIMITED)
            val live = async {
                labels.onEach { updates.send(it) }.toList()
            }
            check(updates.receive() == "Initial")
            val second = CompletableDeferred<Unit>()
            val cancelled = launch {
                labels.collect {
                    check(!second.isCompleted)
                    second.complete(Unit)
                }
            }
            second.await()
            cancelled.cancelAndJoin()
            val invalid = probe.watch("OrderBook.hidden")
            check(runCatching { invalid.first() }.exceptionOrNull() is IllegalStateException)
            val paused = CompletableDeferred<Unit>()
            val resume = CompletableDeferred<Unit>()
            val slow = async {
                labels.onEach {
                    if (it == "Initial") {
                        paused.complete(Unit)
                        resume.await()
                    }
                }.take(2).toList()
            }
            paused.await()
            book.setModelStatus("Intermediate")
            book.setModelStatus("Final")
            check(updates.receive() == "Final")
            book.setModelStatus("Latest")
            check(updates.receive() == "Latest")
            resume.complete(Unit)
            check(slow.await() == listOf("Initial", "Latest"))
            book.setModelStatus("Queued for the retired page")
            XRackUI.RecordModelsConsumer(probe, module)
            check(live.await() == listOf("Initial", "Final", "Latest"))
        } finally {
            probe.close()
        }
        Unit
    }

    override fun onDestroy() {
        scope.cancel()
        pinned?.disconnect()
        observations.forEach { it.disconnect() }
        view.close()
        super.onDestroy()
    }
}
