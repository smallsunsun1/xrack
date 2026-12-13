package dev.xrack.platform

import android.content.Context
import android.content.Intent
import android.content.res.AssetManager
import java.io.File
import java.io.IOException
import java.nio.file.Files

/** Entry point for an Android app using the XRack runtime AAR. */
object XRackSdk {
    /** Make the Gradle-generated module and its resources available as app-private files. */
    @JvmStatic
    @Throws(IOException::class)
    @Suppress("DEPRECATION")
    fun prepareBundledUi(context: Context): File {
        val updated = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime
        val directory = File(context.noBackupFilesDir, "xrack-ui-$updated")
        val module = File(directory, "ui.mlir")
        if (module.isFile) return module

        val staging = Files.createTempDirectory(context.noBackupFilesDir.toPath(), ".xrack-ui-").toFile()
        try {
            copyAssets(context.assets, "xrack", staging)
            if (!File(staging, "ui.mlir").isFile) throw IOException("The APK has no compiled XRack UI")
            if (!staging.renameTo(directory) && !module.isFile) {
                throw IOException("Could not install the compiled XRack UI")
            }
            return module
        } finally {
            staging.deleteRecursively()
        }
    }

    private fun copyAssets(assets: AssetManager, path: String, destination: File) {
        val children = assets.list(path).orEmpty()
        if (children.isEmpty()) {
            assets.open(path).use { input -> destination.outputStream().use { input.copyTo(it) } }
            return
        }
        if (!destination.isDirectory && !destination.mkdir()) throw IOException("Could not create $destination")
        for (name in children) copyAssets(assets, "$path/$name", File(destination, name))
    }

    /**
     * Opens a compiled XR module from an app-owned file. Keep its resources alongside
     * the module until the XRack activity closes.
     */
    @JvmStatic
    fun createIntent(context: Context, module: File, exportedComponent: String): Intent {
        require(exportedComponent.isNotBlank()) { "Specify an exported XRack component." }
        return Intent(context, XRackActivity::class.java)
            .putExtra("dev.xrack.sdk.module", module.absolutePath)
            .putExtra("dev.xrack.sdk.component", exportedComponent)
    }
}
