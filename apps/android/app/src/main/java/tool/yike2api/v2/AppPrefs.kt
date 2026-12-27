package tool.yike2api.v2

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

class AppPrefs(context: Context) {
    private val prefs = context.getSharedPreferences("app_prefs", Context.MODE_PRIVATE)

    var consentAccepted by mutableStateOf(prefs.getBoolean("consent_accepted", false))
        private set

    var stopNeverAsk by mutableStateOf(prefs.getBoolean("stop_never_ask", false))
        private set

    fun acceptConsent() {
        prefs.edit().putBoolean("consent_accepted", true).apply()
        consentAccepted = true
    }

    fun setStopNeverAskEnabled(value: Boolean) {
        prefs.edit().putBoolean("stop_never_ask", value).apply()
        stopNeverAsk = value
    }
}
