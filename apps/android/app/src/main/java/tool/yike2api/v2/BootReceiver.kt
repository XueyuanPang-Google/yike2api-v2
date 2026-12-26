package tool.yike2api.v2

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_BOOT_COMPLETED) {
            try {
                GatewayService.start(context)
            } catch (_: Exception) {
                // Android may restrict background foreground-service starts on some OEM builds.
            }
        }
    }
}
