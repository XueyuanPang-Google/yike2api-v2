package tool.yike2api.v2

/// JNI bridge to the Rust core (libyike2api.so).
object NativeGateway {
    init {
        System.loadLibrary("yike2api")
    }

    @JvmStatic external fun start(configJson: String): String
    @JvmStatic external fun stop(): String
    @JvmStatic external fun status(): String
}
