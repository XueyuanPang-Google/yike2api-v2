package tool.yike2api.v2

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import com.google.android.material.button.MaterialButton
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : AppCompatActivity() {
    private lateinit var statusText: TextView
    private lateinit var apiText: TextView
    private lateinit var startButton: MaterialButton
    private lateinit var stopButton: MaterialButton
    private lateinit var loginButton: MaterialButton
    private lateinit var qrImage: ImageView
    private lateinit var loginStatus: TextView
    private lateinit var accountsTitle: TextView
    private lateinit var accountsContainer: LinearLayout
    private lateinit var modelsTitle: TextView
    private lateinit var modelsContainer: LinearLayout

    private val client by lazy { ApiClient(Core.baseUrl(this), Core.apiKey(this)) }
    private var login: LoginInfo? = null
    private var models: List<ModelRow> = emptyList()

    private val notificationPermission = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        statusText = findViewById(R.id.statusText)
        apiText = findViewById(R.id.apiText)
        startButton = findViewById(R.id.startButton)
        stopButton = findViewById(R.id.stopButton)
        loginButton = findViewById(R.id.loginButton)
        qrImage = findViewById(R.id.qrImage)
        loginStatus = findViewById(R.id.loginStatus)
        accountsTitle = findViewById(R.id.accountsTitle)
        accountsContainer = findViewById(R.id.accountsContainer)
        modelsTitle = findViewById(R.id.modelsTitle)
        modelsContainer = findViewById(R.id.modelsContainer)
        apiText.text = "API: ${Core.baseUrl(this)}/v1"

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }

        startButton.setOnClickListener {
            GatewayService.start(this)
            loginStatus.text = "正在启动前台服务..."
        }
        stopButton.setOnClickListener {
            GatewayService.stop(this)
            statusText.text = "已停止"
            accountsContainer.removeAllViews()
            modelsContainer.removeAllViews()
        }
        loginButton.setOnClickListener {
            lifecycleScope.launch {
                try {
                    val info = withContext(Dispatchers.IO) { client.startLogin() }
                    login = info
                    loginStatus.text = info.message
                    qrImage.setImageBitmap(withContext(Dispatchers.Default) { makeQr(info.qrData) })
                } catch (e: Exception) {
                    loginStatus.text = "获取二维码失败：${e.message}"
                }
            }
        }

        lifecycleScope.launch {
            while (isActive) {
                refresh()
                delay(2000)
            }
        }
    }

    private suspend fun refresh() {
        try {
            val s = withContext(Dispatchers.IO) { client.status() }
            statusText.text = "Rust 核心运行中 · v${s.optString("version")} · 账号 ${s.optInt("accountCount")}"
            val accounts = withContext(Dispatchers.IO) { client.accounts() }
            renderAccounts(accounts)
            if (models.isEmpty()) {
                models = withContext(Dispatchers.IO) { client.models() }
                renderModels(models)
            }
            login?.let { info ->
                val next = withContext(Dispatchers.IO) { client.pollLogin(info.id) }
                loginStatus.text = next.message
                when (next.status) {
                    "success" -> {
                        login = null
                        qrImage.setImageBitmap(null)
                        loginStatus.text = "登录成功"
                        models = withContext(Dispatchers.IO) { client.models() }
                        renderModels(models)
                    }
                    "expired", "error", "cancelled" -> {
                        login = null
                        qrImage.setImageBitmap(null)
                    }
                }
            }
        } catch (_: Exception) {
            statusText.text = "核心未运行"
        }
    }

    private fun renderAccounts(accounts: List<AccountRow>) {
        accountsTitle.text = "账号池（${accounts.size}）"
        accountsContainer.removeAllViews()
        for (account in accounts) {
            val view = TextView(this).apply {
                text = "${account.title}\n${account.subtitle}\n状态：${account.status}"
                setPadding(0, 16, 0, 16)
                textSize = 13f
            }
            accountsContainer.addView(view)
        }
    }

    private fun renderModels(list: List<ModelRow>) {
        modelsTitle.text = "可用模型（${list.size}）"
        modelsContainer.removeAllViews()
        for (model in list) {
            val view = TextView(this).apply {
                text = model.id
                setPadding(0, 6, 0, 6)
                textSize = 12f
            }
            modelsContainer.addView(view)
        }
    }

    private fun makeQr(text: String): Bitmap? {
        if (text.isBlank()) return null
        return try {
            val size = 640
            val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size)
            val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
            for (x in 0 until size) {
                for (y in 0 until size) {
                    bitmap.setPixel(x, y, if (matrix.get(x, y)) android.graphics.Color.BLACK else android.graphics.Color.WHITE)
                }
            }
            bitmap
        } catch (_: Exception) {
            null
        }
    }
}
