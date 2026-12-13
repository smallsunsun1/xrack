package dev.xrack.platform

import android.net.Uri

sealed interface XRackAuthorizationResponse {
    /** Pass the code and verifier only to the configured token endpoint. */
    class Code(val code: String, val verifier: String, val redirectUri: String) : XRackAuthorizationResponse
    class Denied(val error: String) : XRackAuthorizationResponse
}

/** Open [authorizationUrl] in the system browser. Close when canceling or after receiving a reply. */
class XRackBrowserAuthorization(
    endpoint: String,
    clientId: String,
    redirectUri: String,
    scope: String = "",
) : AutoCloseable {
    private var handle = XRackBrowserAuthorizationNative.begin(endpoint, clientId, redirectUri, scope)
    val authorizationUrl: Uri = try {
        Uri.parse(XRackBrowserAuthorizationNative.url(handle))
    } catch (error: RuntimeException) {
        close()
        throw error
    }

    /** Pass incoming app links here. An unrelated or invalid link returns null. */
    @Synchronized
    fun receive(callback: Uri): XRackAuthorizationResponse? {
        if (handle == 0L) return null
        val fields = XRackBrowserAuthorizationNative.receive(handle, callback.toString()) ?: return null
        close()
        return when (fields[0]) {
            "code" -> XRackAuthorizationResponse.Code(fields[1], fields[2], fields[3])
            else -> XRackAuthorizationResponse.Denied(fields[1])
        }
    }

    @Synchronized
    override fun close() {
        if (handle != 0L) {
            XRackBrowserAuthorizationNative.drop(handle)
            handle = 0L
        }
    }
}

private object XRackBrowserAuthorizationNative {
    init { System.loadLibrary("xrack_mobile_runtime") }
    external fun begin(endpoint: String, clientId: String, redirectUri: String, scope: String): Long
    external fun url(handle: Long): String
    external fun receive(handle: Long, callback: String): Array<String>?
    external fun drop(handle: Long)
}
