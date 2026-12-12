package dev.xrack.platform

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.net.Uri
import androidx.annotation.WorkerThread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

data class XRackAppShortcut(val id: String, val title: String, val route: String, val subtitle: String? = null)

/** Dynamic actions on the application's launcher icon. */
object XRackAppShortcuts {
    /** Replace the app's dynamic actions. The launcher activity receives each route as ACTION_VIEW. */
    suspend fun replace(context: Context, launcher: ComponentName, actions: List<XRackAppShortcut>): Boolean {
        val snapshot = actions.toList()
        return withContext(Dispatchers.IO) { replaceOnWorker(context, launcher, snapshot) }
    }

    @WorkerThread
    internal fun replaceOnWorker(context: Context, launcher: ComponentName, actions: List<XRackAppShortcut>): Boolean {
        require(launcher.packageName == context.packageName) {
            "A shortcut must target a launcher activity in this app."
        }
        val manager = checkNotNull(context.getSystemService(ShortcutManager::class.java))
        val ids = HashSet<String>()
        val shortcuts = actions.mapIndexed { order, action ->
            require(action.id.isNotBlank() && action.title.isNotBlank() && ids.add(action.id)) {
                "Give each shortcut a unique, nonempty ID and a title."
            }
            val route = requireNotNull(XRackAppLinks.externalUri(Uri.parse(action.route))) {
                "A shortcut requires an absolute app link."
            }
            val intent = Intent(Intent.ACTION_VIEW, route).setComponent(launcher)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            ShortcutInfo.Builder(context, action.id)
                .setActivity(launcher)
                .setShortLabel(action.title)
                .setIntent(intent)
                .setRank(order)
                .apply { action.subtitle?.takeUnless(String::isBlank)?.let(::setLongLabel) }
                .build()
        }
        return manager.setDynamicShortcuts(shortcuts)
    }
}
