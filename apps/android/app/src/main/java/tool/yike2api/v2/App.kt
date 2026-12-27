package tool.yike2api.v2

import android.app.Application

class App : Application() {
    lateinit var themeStore: ThemeStore
        private set
    lateinit var prefs: AppPrefs
        private set

    override fun onCreate() {
        super.onCreate()
        Core.init(this)
        themeStore = ThemeStore(this)
        prefs = AppPrefs(this)
    }
}
