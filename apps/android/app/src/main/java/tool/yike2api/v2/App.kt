package tool.yike2api.v2

import android.app.Application

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        Core.init(this)
    }
}
