package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackColor
import dev.xrack.platform.XRackRowKey
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.sdk.consumer.records.XRackUI
import java.io.File

class RecordModelsActivity : Activity() {
    private lateinit var view: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "record-models.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        val ui = XRackUI.RecordModelsConsumer(view, module)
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
    }

    override fun onDestroy() {
        view.close()
        super.onDestroy()
    }
}
