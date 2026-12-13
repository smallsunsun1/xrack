package dev.xrack.platform

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import kotlinx.coroutines.flow.Flow

/** Check media permissions after the host's runtime permission callback. */
object XRackMediaPermissions {
    enum class Permission(val manifestPermission: String) {
        CAMERA(Manifest.permission.CAMERA),
        MICROPHONE(Manifest.permission.RECORD_AUDIO),
    }

    enum class Status { NOT_DECLARED, DENIED, GRANTED }

    fun status(context: Context, permission: Permission): Status {
        val name = permission.manifestPermission
        if (!isDeclared(context, name)) return Status.NOT_DECLARED
        return if (context.checkSelfPermission(name) == PackageManager.PERMISSION_GRANTED) {
            Status.GRANTED
        } else {
            Status.DENIED
        }
    }

    /** Observe a permission when this Activity becomes active, without asking for access. */
    fun observe(activity: Activity, permission: Permission): Flow<Status> =
        observeActiveActivity(activity) { status(activity, permission) }

    @Suppress("DEPRECATION")
    internal fun isDeclared(context: Context, name: String): Boolean =
        context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
            .requestedPermissions?.contains(name) == true
}
