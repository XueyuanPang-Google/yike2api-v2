package tool.yike2api.v2

import android.content.Context
import org.json.JSONObject
import java.io.File
import mobile.Mobile

object Core {
    private const val PREFS = "gateway"
    @Volatile private var started = false
    private lateinit var appContext: Context

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    fun dataDir(context: Context = appContext): File = File(context.noBackupFilesDir, "yike2api")

    fun port(context: Context = appContext): Int =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getInt("port", 8789)

    fun apiKey(context: Context = appContext): String =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("apiKey", "") ?: ""

    fun baseUrl(context: Context = appContext): String = "http://127.0.0.1:${port(context)}"

    fun configJson(context: Context = appContext): String = JSONObject()
        .put("dataDir", dataDir(context).absolutePath)
        .put("host", "127.0.0.1")
        .put("port", port(context))
        .put("apiKey", apiKey(context))
        .put("moderationRetry", 2)
        .toString()

    @Synchronized
    fun start(context: Context = appContext) {
        if (started) return
        dataDir(context).mkdirs()
        Mobile.start(configJson(context))
        started = true
    }

    @Synchronized
    fun stop() {
        if (!started) return
        try {
            Mobile.stop()
        } finally {
            started = false
        }
    }

    fun status(): String = Mobile.status()
}
