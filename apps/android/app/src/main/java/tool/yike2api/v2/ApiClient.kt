package tool.yike2api.v2

import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.TimeUnit

data class AccountRow(val id: String, val title: String, val subtitle: String, val status: String)
data class LoginInfo(val id: String, val status: String, val message: String, val qrData: String)

class ApiClient(private val baseUrl: String, private val apiKey: String) {
    private val http = OkHttpClient.Builder()
        .connectTimeout(2, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .build()

    private fun execute(request: Request): JSONObject {
        http.newCall(request).execute().use { response ->
            val body = response.body?.string().orEmpty()
            if (!response.isSuccessful) {
                throw RuntimeException("HTTP ${response.code}: ${body.take(200)}")
            }
            return JSONObject(body)
        }
    }

    private fun get(path: String): JSONObject =
        execute(Request.Builder().url(baseUrl + path).get().build())

    private fun post(path: String, body: String = "{}"): JSONObject =
        execute(
            Request.Builder()
                .url(baseUrl + path)
                .post(body.toRequestBody("application/json".toMediaType()))
                .build()
        )

    fun status(): JSONObject = get("/health")

    fun accounts(): List<AccountRow> {
        val array = get("/api/accounts").optJSONArray("accounts") ?: JSONArray()
        val out = mutableListOf<AccountRow>()
        for (i in 0 until array.length()) {
            val o = array.optJSONObject(i) ?: continue
            val nick = o.optString("nickName")
            val uid = o.optString("uid")
            out += AccountRow(
                id = o.optString("id"),
                title = nick.ifEmpty { uid },
                subtitle = "${o.optString("unitName")} · UID $uid · token …${o.optString("tokenTail")}",
                status = if (o.optBoolean("enabled", true)) o.optString("status") else "disabled",
            )
        }
        return out
    }

    fun models(refresh: Boolean = false): List<ModelRow> {
        val path = if (refresh) "/api/models?refresh=true" else "/api/models"
        val array = get(path).optJSONArray("data") ?: JSONArray()
        val out = mutableListOf<ModelRow>()
        for (i in 0 until array.length()) {
            val o = array.optJSONObject(i) ?: continue
            val id = o.optString("id")
            if (id.isEmpty()) continue
            val meta = ModelCatalog.info(id, o.optString("owned_by"))
            out += ModelRow(id, meta.provider, meta.contextLength, meta.description, meta.color, meta.logoRes)
        }
        return out
    }

    private fun parseLogin(o: JSONObject) = LoginInfo(
        id = o.optString("id"),
        status = o.optString("status"),
        message = o.optString("message"),
        qrData = o.optString("qrData"),
    )

    fun startLogin(): LoginInfo = parseLogin(post("/api/login"))

    fun pollLogin(id: String): LoginInfo = parseLogin(get("/api/login/$id"))

    fun cancelLogin(id: String) {
        http.newCall(Request.Builder().url("$baseUrl/api/login/$id").delete().build()).execute().close()
    }

    fun deleteAccount(id: String) {
        http.newCall(Request.Builder().url("$baseUrl/api/accounts/$id").delete().build()).execute().close()
    }

    fun logout() { post("/api/logout") }
    fun verify() { post("/api/verify") }
}
