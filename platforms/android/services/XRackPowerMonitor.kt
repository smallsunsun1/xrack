package dev.xrack.platform

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.PowerManager
import androidx.annotation.RequiresApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

enum class XRackThermalState(internal val code: Int) {
    Nominal(0), Fair(1), Serious(2), Critical(3),
}

/** Operating-system power policy and thermal pressure. */
data class XRackPowerStatus(
    val lowPowerMode: Boolean,
    val thermalState: XRackThermalState?,
)

/** Observe power and thermal conditions for the host app. Close when finished. */
class XRackPowerMonitor internal constructor(
    context: Context,
    private val onChange: (XRackPowerStatus) -> Unit,
) : AutoCloseable {
    constructor(context: Context) : this(context, {})

    private val application = context.applicationContext
    private val power = checkNotNull(application.getSystemService(PowerManager::class.java))
    private val lock = Any()
    private val state = MutableStateFlow(read())
    val status: StateFlow<XRackPowerStatus> = state.asStateFlow()
    private var closed = false
    private var registered = false
    private var thermal: AutoCloseable? = null
    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == PowerManager.ACTION_POWER_SAVE_MODE_CHANGED) refresh()
        }
    }

    init {
        synchronized(lock) {
            try {
                val filter = IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
                if (Build.VERSION.SDK_INT >= 33) {
                    application.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
                } else {
                    application.registerReceiver(receiver, filter)
                }
                registered = true
                if (Build.VERSION.SDK_INT >= 29) {
                    thermal = Thermal.observe(power, ::refresh)
                }
                val initial = read()
                state.value = initial
                onChange(initial)
            } catch (error: RuntimeException) {
                close()
                throw error
            }
        }
    }

    private fun read(): XRackPowerStatus = XRackPowerStatus(
        lowPowerMode = power.isPowerSaveMode,
        thermalState = if (Build.VERSION.SDK_INT >= 29) Thermal.read(power) else null,
    )

    private fun refresh() {
        synchronized(lock) {
            if (closed) return
            val next = read()
            if (next != state.value) {
                state.value = next
                onChange(next)
            }
        }
    }

    override fun close() {
        synchronized(lock) {
            if (closed) return
            closed = true
            if (registered) application.unregisterReceiver(receiver)
            thermal?.close()
        }
    }

    @RequiresApi(29)
    private object Thermal {
        fun read(power: PowerManager): XRackThermalState? = when (power.currentThermalStatus) {
            PowerManager.THERMAL_STATUS_NONE -> XRackThermalState.Nominal
            PowerManager.THERMAL_STATUS_LIGHT, PowerManager.THERMAL_STATUS_MODERATE -> XRackThermalState.Fair
            PowerManager.THERMAL_STATUS_SEVERE -> XRackThermalState.Serious
            PowerManager.THERMAL_STATUS_CRITICAL, PowerManager.THERMAL_STATUS_EMERGENCY,
            PowerManager.THERMAL_STATUS_SHUTDOWN -> XRackThermalState.Critical
            else -> null
        }

        fun observe(power: PowerManager, update: () -> Unit): AutoCloseable {
            val listener = PowerManager.OnThermalStatusChangedListener { update() }
            power.addThermalStatusListener(listener)
            return AutoCloseable { power.removeThermalStatusListener(listener) }
        }
    }
}
