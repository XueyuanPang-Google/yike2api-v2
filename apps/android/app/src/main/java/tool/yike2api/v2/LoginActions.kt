package tool.yike2api.v2

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.widget.Toast

fun copyText(context: Context, text: String, toast: String = "已复制") {
    val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    manager.setPrimaryClip(ClipData.newPlainText("yike2api", text))
    Toast.makeText(context, toast, Toast.LENGTH_SHORT).show()
}

/** Saves the login QR into Pictures/yike2api. Returns the MediaStore uri, or null on failure. */
fun saveQrToGallery(context: Context, bitmap: Bitmap): String? {
    val name = "yike2api-login-${System.currentTimeMillis()}.png"
    return try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply {
                put(MediaStore.Images.Media.DISPLAY_NAME, name)
                put(MediaStore.Images.Media.MIME_TYPE, "image/png")
                put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/yike2api")
                put(MediaStore.Images.Media.IS_PENDING, 1)
            }
            val resolver = context.contentResolver
            val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values) ?: return null
            resolver.openOutputStream(uri)?.use { out -> bitmap.compress(Bitmap.CompressFormat.PNG, 100, out) }
            values.clear()
            values.put(MediaStore.Images.Media.IS_PENDING, 0)
            resolver.update(uri, values, null, null)
            uri.toString()
        } else {
            @Suppress("DEPRECATION")
            val uri = MediaStore.Images.Media.insertImage(context.contentResolver, bitmap, name, "yike2api login QR")
            uri?.toString()
        }
    } catch (_: Exception) {
        null
    }
}

fun deleteQrUri(context: Context, uriString: String?) {
    if (uriString.isNullOrBlank()) return
    try { context.contentResolver.delete(Uri.parse(uriString), null, null) } catch (_: Exception) {}
}

fun markQrAwaitingReturn(context: Context, uri: String?) {
    context.getSharedPreferences("qr_state", Context.MODE_PRIVATE).edit()
        .putBoolean("awaiting_return", true)
        .putString("saved_uri", uri ?: "")
        .apply()
}

/** Returns null when no return is pending, an empty string when only the live QR should be cleared, else the saved uri. */
fun consumeQrReturnUri(context: Context): String? {
    val p = context.getSharedPreferences("qr_state", Context.MODE_PRIVATE)
    if (!p.getBoolean("awaiting_return", false)) return null
    val uri = p.getString("saved_uri", "") ?: ""
    p.edit().putBoolean("awaiting_return", false).remove("saved_uri").apply()
    return uri
}

fun normalizeLoginUrl(raw: String): String? {
    val text = raw.trim()
    return if (text.startsWith("http://") || text.startsWith("https://") || text.startsWith("weixin://")) text else null
}

fun openLoginInBrowser(context: Context, rawUrl: String): Boolean {
    val url = normalizeLoginUrl(rawUrl)
    if (url == null) {
        copyText(context, rawUrl, "登录链接已复制，请粘贴到微信或浏览器打开")
        return false
    }
    return try {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        true
    } catch (_: Exception) {
        copyText(context, url, "未找到浏览器，登录链接已复制")
        false
    }
}

/** Tries the WeChat package first, then falls back to the default browser. */
fun openLoginInWeChat(context: Context, rawUrl: String): String {
    val url = normalizeLoginUrl(rawUrl)
    if (url == null) {
        copyText(context, rawUrl, "登录链接已复制，请粘贴到微信打开")
        return "copied"
    }
    try {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).setPackage("com.tencent.mm").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(intent)
        return "wechat"
    } catch (_: Exception) {}
    return if (openLoginInBrowser(context, url)) "browser" else "copied"
}

/** Opens the Seewo Whiteboard app when installed; the caller falls back to opening the URL. */
fun openSeewoWhiteboard(context: Context): Boolean {
    val packages = listOf("com.seewo.easinote5", "com.seewo.easinote", "com.seewo.en", "com.seewo.easinote5.hd", "com.seewo.enmobile")
    for (pkg in packages) {
        val intent = context.packageManager.getLaunchIntentForPackage(pkg) ?: continue
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (runCatching { context.startActivity(intent) }.isSuccess) return true
    }
    return false
}
