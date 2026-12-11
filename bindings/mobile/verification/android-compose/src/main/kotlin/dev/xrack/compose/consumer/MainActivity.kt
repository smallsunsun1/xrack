package dev.xrack.compose.consumer

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.xrack.platform.XRackSdk
import dev.xrack.platform.compose.XRackContent
import dev.xrack.platform.compose.XRackContentOptions

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = XRackSdk.prepareBundledUi(this)
        val options = XRackContentOptions(sizeToContent = true, allowParentScrollInterception = true)
        setContent {
            val list = rememberLazyListState()
            Column(Modifier.fillMaxSize().systemBarsPadding()) {
                val parentMoved = list.firstVisibleItemIndex != 0 || list.firstVisibleItemScrollOffset != 0
                BasicText(if (parentMoved) "Compose parent moved" else "Compose parent at top")
                LazyColumn(state = list) {
                    item("sized") {
                        XRackContent(identity = "sized", options = options, onMount = { view ->
                            view.open(module, "SizedCard")
                            null
                        })
                    }
                    item("footer") { BasicText("Compose sizing footer") }
                    item("viewport") {
                        XRackContent(identity = "viewport", options = options, onMount = { view ->
                            view.open(module, "ViewportCard")
                            null
                        })
                    }
                    items(24) { index ->
                        BasicText("Compose row ${index + 1}", modifier = Modifier.height(52.dp))
                    }
                }
            }
        }
    }
}
