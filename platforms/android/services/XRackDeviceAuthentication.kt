package dev.xrack.platform

import android.Manifest
import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import java.util.UUID
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/** Presents system device-owner verification from a foreground Activity. */
object XRackDeviceAuthentication {
    enum class Outcome { Authenticated, Canceled, Unavailable }

    /** Call in response to a user action. Cancelling the coroutine dismisses its prompt. */
    suspend fun authenticate(activity: Activity, reason: String): Outcome =
        withContext(Dispatchers.Main.immediate) {
            suspendCancellableCoroutine { continuation ->
                val cancel = start(activity, reason) { result ->
                    result.fold(continuation::resume, continuation::resumeWithException)
                }
                continuation.invokeOnCancellation { activity.runOnUiThread(cancel) }
            }
        }

    // All requests and Activity callbacks run on Android's main thread.
    internal class Request(val reason: String, val reply: (Result<Outcome>) -> Unit) {
        val id: String = UUID.randomUUID().toString()
        var presenter: XRackAuthenticationActivity? = null
    }

    private var current: Request? = null

    internal fun start(activity: Activity, reason: String, reply: (Result<Outcome>) -> Unit): () -> Unit {
        val request = Request(reason.trim(), reply)
        if (request.reason.isEmpty() || activity.isFinishing || activity.isDestroyed || current != null) {
            reply(Result.failure(IllegalStateException("Device authentication requires a reason and an active, idle Activity.")))
            return {}
        }
        val keyguard = activity.getSystemService(KeyguardManager::class.java)
        if (keyguard?.isDeviceSecure != true) {
            reply(Result.success(Outcome.Unavailable))
            return {}
        }
        if (Build.VERSION.SDK_INT >= 30 &&
            activity.checkSelfPermission(Manifest.permission.USE_BIOMETRIC) != PackageManager.PERMISSION_GRANTED) {
            reply(Result.failure(IllegalStateException("Declare android.permission.USE_BIOMETRIC in AndroidManifest.xml.")))
            return {}
        }
        current = request
        try {
            activity.startActivity(Intent(activity, XRackAuthenticationActivity::class.java).putExtra(EXTRA_REQUEST, request.id))
        } catch (error: RuntimeException) {
            finish(request, Result.failure(error))
        }
        return { finish(request, Result.success(Outcome.Canceled)) }
    }

    internal fun claim(intent: Intent): Request? = current?.takeIf {
        it.id == intent.getStringExtra(EXTRA_REQUEST) && it.presenter == null
    }

    internal fun finish(request: Request, result: Result<Outcome>) {
        if (current !== request) return
        current = null
        request.presenter?.closePrompt()
        request.presenter = null
        request.reply(result)
    }

    private const val EXTRA_REQUEST = "dev.xrack.platform.AUTHENTICATION_REQUEST"
}

/** Private, transient host for verification even when the application's Activity uses NativeActivity. */
class XRackAuthenticationActivity : Activity() {
    private var request: XRackDeviceAuthentication.Request? = null
    private var dismiss: (() -> Unit)? = null
    private var launched = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pending = XRackDeviceAuthentication.claim(intent)
        if (pending == null) {
            finish()
            return
        }
        request = pending
        pending.presenter = this
    }

    @Suppress("DEPRECATION")
    override fun onPostResume() {
        super.onPostResume()
        val pending = request ?: return
        if (launched) return
        launched = true
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                dismiss = BiometricAuthentication.show(this, pending.reason, ::complete)
            } else {
                val keyguard = getSystemService(KeyguardManager::class.java)
                val challenge = keyguard?.createConfirmDeviceCredentialIntent(pending.reason, null)
                if (challenge == null) {
                    complete(Result.success(XRackDeviceAuthentication.Outcome.Unavailable))
                    return
                }
                startActivityForResult(challenge, CREDENTIAL_REQUEST)
                dismiss = { finishActivity(CREDENTIAL_REQUEST) }
            }
        } catch (error: RuntimeException) {
            complete(Result.failure(error))
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        super.onActivityResult(code, result, data)
        if (code == CREDENTIAL_REQUEST) {
            dismiss = null
            complete(Result.success(if (result == RESULT_OK) XRackDeviceAuthentication.Outcome.Authenticated
                else XRackDeviceAuthentication.Outcome.Canceled))
        }
    }

    override fun onDestroy() {
        complete(Result.success(XRackDeviceAuthentication.Outcome.Canceled))
        super.onDestroy()
    }

    private fun complete(result: Result<XRackDeviceAuthentication.Outcome>) {
        request?.let { XRackDeviceAuthentication.finish(it, result) }
    }

    internal fun closePrompt() {
        request = null
        val dismiss = dismiss
        this.dismiss = null
        dismiss?.invoke()
        if (!isFinishing && !isDestroyed) finish()
    }

    private object BiometricAuthentication {
        fun show(activity: Activity, reason: String, reply: (Result<XRackDeviceAuthentication.Outcome>) -> Unit): () -> Unit {
            val signal = CancellationSignal()
            val prompt = BiometricPrompt.Builder(activity).setTitle(reason)
                .setAllowedAuthenticators(Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL)
                .build()
            prompt.authenticate(signal, activity.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) =
                    reply(Result.success(XRackDeviceAuthentication.Outcome.Authenticated))

                override fun onAuthenticationError(code: Int, message: CharSequence) {
                    val result = when (code) {
                        BiometricPrompt.BIOMETRIC_ERROR_CANCELED, BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED ->
                            Result.success(XRackDeviceAuthentication.Outcome.Canceled)
                        BiometricPrompt.BIOMETRIC_ERROR_NO_DEVICE_CREDENTIAL ->
                            Result.success(XRackDeviceAuthentication.Outcome.Unavailable)
                        else -> Result.failure(IllegalStateException(message.toString()))
                    }
                    reply(result)
                }
            })
            return { signal.cancel() }
        }
    }

    private companion object { const val CREDENTIAL_REQUEST = 1 }
}
