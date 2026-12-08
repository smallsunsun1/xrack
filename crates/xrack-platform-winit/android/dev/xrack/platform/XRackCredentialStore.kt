package dev.xrack.platform

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Application-private storage for small credentials on this device. */
class XRackCredentialStore(context: Context) {
    private val application = context.applicationContext

    /** Returns null for a missing credential and an empty array for a stored empty value. */
    suspend fun read(name: String): ByteArray? = access(XRackCredentials.READ, name)

    /** Atomically creates a credential or replaces its previous value. */
    suspend fun write(name: String, value: ByteArray) {
        access(XRackCredentials.WRITE, name, value.copyOf())
    }

    /** Removing a missing credential succeeds. */
    suspend fun remove(name: String) {
        access(XRackCredentials.REMOVE, name)
    }

    private suspend fun access(operation: Int, name: String, value: ByteArray? = null): ByteArray? {
        require(name.isNotEmpty() && '\u0000' !in name) {
            "A credential name must be nonempty and contain no NUL characters."
        }
        return withContext(Dispatchers.IO) { XRackCredentials.access(application, operation, name, value) }
    }
}
