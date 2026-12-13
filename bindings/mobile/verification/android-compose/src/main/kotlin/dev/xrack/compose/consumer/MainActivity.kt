package dev.xrack.compose.consumer

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.xrack.compose.consumer.generated.XRackUI
import dev.xrack.platform.XRackSdk
import dev.xrack.platform.compose.XRackContent
import dev.xrack.platform.compose.XRackContentOptions
import dev.xrack.platform.compose.rememberXRackState
import java.io.File

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = XRackSdk.prepareBundledUi(this)
        if (intent.getBooleanExtra("bindings", false)) {
            setContent { BindingDemo(module) }
            return
        }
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

@Composable
private fun Action(label: String, click: () -> Unit) {
    BasicText(
        label,
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = click).padding(vertical = 12.dp),
        style = TextStyle(color = Color(0xff314fc6), fontSize = 17.sp),
    )
}

@Composable
private fun BindingDemo(module: File) {
    var identity by remember { mutableStateOf(0) }
    var page by remember { mutableStateOf<XRackUI.BindingCard?>(null) }
    Column(Modifier.fillMaxSize().background(Color.White).systemBarsPadding().padding(20.dp)) {
        BasicText("Compose / XRack", style = TextStyle(fontSize = 22.sp))
        page?.let { ui ->
            var count by rememberXRackState(ui.bindCount())
            var starred by rememberXRackState(ui.globalFavorites().bindStarred())
            val doubled by rememberXRackState(ui.bindDoubled())
            BasicText("Native $count · " + if (starred) "Starred" else "Regular", Modifier.padding(top = 16.dp))
            BasicText("Derived $doubled")
            Action("Native increment") { count++ }
            BasicText(
                "Native favorite",
                Modifier.fillMaxWidth().toggleable(starred, role = Role.Switch) { starred = it }
                    .padding(vertical = 12.dp),
                style = TextStyle(color = Color(0xff314fc6), fontSize = 17.sp),
            )
            Action("Revert write") {
                val old = count
                count = old + 10
                check(count == old + 10 && ui.getCount() == count)
                ui.setCount(old)
            }
        }
        Action("Replace component") { identity++ }
        XRackContent(identity, Modifier.fillMaxWidth().height(200.dp), onMount = { view ->
            val mounted = XRackUI.BindingCard(view, module)
            page = mounted
            val release: () -> Unit = { if (page === mounted) page = null }
            release
        })
    }
}
