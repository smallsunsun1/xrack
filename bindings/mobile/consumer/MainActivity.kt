package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackSdk
import java.io.File

class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = File(cacheDir, "consumer.mlir")
        assets.open("consumer.mlir").use { source ->
            module.outputStream().use { output -> source.copyTo(output) }
        }
        startActivity(XRackSdk.createIntent(this, module, "Consumer"))
        finish()
    }
}
