package dev.xrack.platform

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

enum class XRackNetworkAvailability(internal val code: Int) {
    Unknown(0),
    Unavailable(1),
    Available(2),
}

data class XRackNetworkStatus(
    val availability: XRackNetworkAvailability,
    val metered: Boolean? = null,
)

/** Tracks the app's default network. The app declares ACCESS_NETWORK_STATE and closes this object when done. */
class XRackNetworkMonitor internal constructor(
    context: Context,
    private val onChange: (XRackNetworkStatus) -> Unit,
) : AutoCloseable {
    constructor(context: Context) : this(context, {})

    private val manager = checkNotNull(context.applicationContext.getSystemService(ConnectivityManager::class.java))
    private val lock = Any()
    private val state = MutableStateFlow(XRackNetworkStatus(XRackNetworkAvailability.Unknown))

    /** The latest state. Callbacks start on the Android main looper. */
    val status: StateFlow<XRackNetworkStatus> = state.asStateFlow()

    private var closed = false
    private var current: Network? = null
    private var capabilities: NetworkCapabilities? = null
    private var blocked = false

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            synchronized(lock) {
                if (!closed && current != network) {
                    current = network
                    capabilities = null
                    blocked = false
                }
            }
        }

        override fun onCapabilitiesChanged(network: Network, updated: NetworkCapabilities) {
            synchronized(lock) {
                if (closed || network != current) return
                capabilities = updated
                publish()
            }
        }

        override fun onBlockedStatusChanged(network: Network, isBlocked: Boolean) {
            synchronized(lock) {
                if (closed || network != current) return
                blocked = isBlocked
                publish()
            }
        }

        override fun onLost(network: Network) {
            synchronized(lock) {
                if (closed || network != current) return
                current = null
                capabilities = null
                blocked = false
                publish()
            }
        }
    }

    init {
        synchronized(lock) {
            manager.registerDefaultNetworkCallback(callback, Handler(Looper.getMainLooper()))
            try {
                // Seed the offline case, which has no initial onAvailable callback.
                current = manager.activeNetwork
                capabilities = current?.let(manager::getNetworkCapabilities)
                publish()
            } catch (error: RuntimeException) {
                close()
                throw error
            }
        }
    }

    private fun publish() {
        val network = capabilities
        val value = when {
            current == null || blocked -> XRackNetworkStatus(XRackNetworkAvailability.Unavailable)
            network == null -> XRackNetworkStatus(XRackNetworkAvailability.Unknown)
            network.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) -> XRackNetworkStatus(
                XRackNetworkAvailability.Available,
                !network.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED),
            )
            else -> XRackNetworkStatus(XRackNetworkAvailability.Unavailable)
        }
        if (value == state.value) return
        state.value = value
        onChange(value)
    }

    override fun close() {
        synchronized(lock) {
            if (closed) return
            closed = true
            manager.unregisterNetworkCallback(callback)
        }
    }
}
