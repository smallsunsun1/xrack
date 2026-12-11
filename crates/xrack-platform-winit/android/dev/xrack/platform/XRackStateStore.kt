package dev.xrack.platform

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Stores explicit UI snapshots in the application's private files directory. */
class XRackStateStore(context: Context) {
    private val directory = context.applicationContext.filesDir.absolutePath

    init {
        System.loadLibrary("xrack_mobile_runtime")
    }

    /** Read a snapshot for [XRackSurfaceView.open], or null if the key is absent. */
    suspend fun load(key: String): ByteArray? = withContext(Dispatchers.IO) {
        nativeLoad(directory, key)
    }

    /** Replace the snapshot atomically. Capture the component state on the UI thread first. */
    suspend fun save(key: String, state: ByteArray) {
        val snapshot = state.copyOf()
        withContext(Dispatchers.IO) { nativeSave(directory, key, snapshot) }
    }

    /** Delete the snapshot and report whether it existed. */
    suspend fun remove(key: String): Boolean = withContext(Dispatchers.IO) {
        nativeRemove(directory, key)
    }

    private external fun nativeLoad(directory: String, key: String): ByteArray?
    private external fun nativeSave(directory: String, key: String, state: ByteArray)
    private external fun nativeRemove(directory: String, key: String): Boolean
}
