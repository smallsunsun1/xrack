package dev.xrack.platform

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Build
import android.os.ext.SdkExtensions
import android.provider.MediaStore

/** Select images using the system picker and copy them into app-private storage. */
object XRackPhotoPicker {
    /** Returns null when the picker is dismissed. Keep the batch open while using its files. */
    suspend fun pickImages(
        activity: Activity,
        limit: Int = 1,
        maxTotalBytes: Long = 64L * 1024 * 1024,
    ): XRackOpenedDocuments? {
        require(limit in 1..32) { "The photo selection limit must be between 1 and 32." }
        require(maxTotalBytes > 0) { "The photo selection byte limit must be positive." }
        return XRackPicker.open(activity, { host, code -> launch(host, code, limit) }, XRackOpenedDocuments::close) { host, data ->
            val uris = XRackPicker.selectedUris(data)
            require(uris.size <= limit) { "Choose no more than $limit photos." }
            XRackOpenedDocuments.copyFromUris(host, uris, maxTotalBytes)
        }
    }

    @Suppress("DEPRECATION")
    internal fun launch(activity: Activity, requestCode: Int, limit: Int) {
        val extension = if (Build.VERSION.SDK_INT >= 30) SdkExtensions.getExtensionVersion(30) else 0
        if (Build.VERSION.SDK_INT >= 33 || extension >= 2) {
            val picker = Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*")
            if (limit > 1) {
                picker.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, minOf(limit, MediaStore.getPickImagesMaxLimit()))
                if (Build.VERSION.SDK_INT >= 35 || extension >= 12) {
                    picker.putExtra(MediaStore.EXTRA_PICK_IMAGES_IN_ORDER, true)
                }
            }
            try {
                activity.startActivityForResult(picker, requestCode)
                return
            } catch (_: ActivityNotFoundException) {
                // Some Android distributions ship without the Photo Picker activity.
            }
        }
        val fallback = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType("image/*").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, limit > 1)
        activity.startActivityForResult(fallback, requestCode)
    }
}
