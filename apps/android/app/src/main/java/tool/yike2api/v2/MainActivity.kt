package tool.yike2api.v2

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.View
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import com.google.android.material.button.MaterialButton
import com.google.android.material.chip.Chip
import com.google.android.material.chip.ChipGroup
import com.google.android.material.color.MaterialColors
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : AppCompatActivity() {
    private lateinit var statusDot: View
    private lateinit var statusText: TextView
    private lateinit var apiText: TextView
    private lateinit var copyButton: ImageButton
    private lateinit var startButton: MaterialButton
    private lateinit var stopButton: MaterialButton
    private lateinit var loginButton: MaterialButton
    private lateinit var qrImage: ImageView
    private lateinit var loginStatus: TextView
    private lateinit var accountsTitle: TextView
    private lateinit var accountsContainer: LinearLayout
    private lateinit var emptyAccounts: TextView
    private lateinit var modelsTitle: TextView
    private lateinit var modelsContainer: ChipGroup

    private val client by lazy { ApiClient(Core.baseUrl(this), Core.apiKey(this)) }
    private var login: LoginInfo? = null
    private var models: List<ModelRow> = emptyList()
    private var modelsSig = ""
    private var accountsSig = ""
    private var wasRunning = false

    private val notificationPermission = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        statusDot = findViewById(R.id.statusDot)
        statusText = findViewById(R.id.statusText)
        apiText = findViewById(R.id.apiText)
        copyButton = findViewById(R.id.copyButton)
        startButton = findViewById(R.id.startButton)
        stopButton = findViewById(R.id.stopButton)
        loginButton = findViewById(R.id.loginButton)
        qrImage = findViewById(R.id.qrImage)
        loginStatus = findViewById(R.id.loginStatus)
        accountsTitle = findViewById(R.id.accountsTitle)
        accountsContainer = findViewById(R.id.accountsContainer)
        emptyAccounts = findViewById(R.id.emptyAccounts)
        modelsTitle = findViewById(R.id.modelsTitle)
        modelsContainer = findViewById(R.id.modelsContainer)
        apiText.text = "${Core.baseUrl(this)}/v1"
        setStatus(false, "正在检查...")

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }

        copyButton.setOnClickListener {
            val manager = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            manager.setPrimaryClip(ClipData.newPlainText("API", apiText.text))
            Toast.makeText(this, "已复制 API 地址", Toast.LENGTH_SHORT).show()
        }
        startButton.setOnClickListener {
            GatewayService.start(this)
            loginStatus.text = "正在启动前台服务..."
        }
        stopButton.setOnClickListener {
            GatewayService.stop(this)
            resetViews()
        }
        loginButton.setOnClickListener {
            lifecycleScope.launch {
                try {
                    val info = withContext(Dispatchers.IO) { client.startLogin() }
                    login = info
                    loginStatus.text = info.message
                    val bitmap = withContext(Dispatchers.Default) { makeQr(info.qrData) }
                    qrImage.setImageBitmap(bitmap)
                    qrImage.visibility = if (bitmap == null) View.GONE else View.VISIBLE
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

    private fun setStatus(running: Boolean, text: String) {
        statusText.text = text
        val attr = if (running) com.google.android.material.R.attr.colorPrimary else com.google.android.material.R.attr.colorOutline
        val color = MaterialColors.getColor(statusDot, attr, Color.GRAY)
        statusDot.backgroundTintList = ColorStateList.valueOf(color)
    }

    private fun resetViews() {
        wasRunning = false
        accountsSig = ""
        modelsSig = ""
        models = emptyList()
        login = null
        setStatus(false, "已停止")
        accountsContainer.removeAllViews()
        modelsContainer.removeAllViews()
        emptyAccounts.visibility = View.VISIBLE
        qrImage.setImageBitmap(null)
        qrImage.visibility = View.GONE
        loginStatus.text = ""
    }

    private suspend fun refresh() {
        try {
            val s = withContext(Dispatchers.IO) { client.status() }
            wasRunning = true
            setStatus(true, "Rust 核心运行中 · v${s.optString("version")} · 账号 ${s.optInt("accountCount")}")
            val accounts = withContext(Dispatchers.IO) { client.accounts() }
            val sig = accounts.joinToString("|") { "${it.id}:${it.status}:${it.title}" }
            if (sig != accountsSig) {
                accountsSig = sig
                renderAccounts(accounts)
            }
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
                        qrImage.visibility = View.GONE
                        loginStatus.text = "登录成功"
                        Toast.makeText(this, "登录成功", Toast.LENGTH_SHORT).show()
                        models = withContext(Dispatchers.IO) { client.models() }
                        renderModels(models)
                    }
                    "expired", "error", "cancelled" -> {
                        login = null
                        qrImage.setImageBitmap(null)
                        qrImage.visibility = View.GONE
                    }
                }
            }
        } catch (_: Exception) {
            if (wasRunning) {
                resetViews()
            }
            setStatus(false, "网关未运行")
        }
    }

    private fun renderAccounts(accounts: List<AccountRow>) {
        accountsTitle.text = "账号池（${accounts.size}）"
        accountsContainer.removeAllViews()
        emptyAccounts.visibility = if (accounts.isEmpty()) View.VISIBLE else View.GONE
        for (account in accounts) {
            val view = layoutInflater.inflate(R.layout.item_account, accountsContainer, false)
            view.findViewById<TextView>(R.id.accountName).text = account.title
            view.findViewById<TextView>(R.id.accountSubtitle).text = account.subtitle
            val status = view.findViewById<TextView>(R.id.accountStatus)
            status.text = account.status
            val chipBg = MaterialColors.getColor(view, com.google.android.material.R.attr.colorSecondaryContainer, Color.LTGRAY)
            val chipFg = MaterialColors.getColor(view, com.google.android.material.R.attr.colorOnSecondaryContainer, Color.BLACK)
            status.backgroundTintList = ColorStateList.valueOf(chipBg)
            status.setTextColor(chipFg)
            val delete = view.findViewById<ImageButton>(R.id.accountDelete)
            delete.setOnClickListener {
                delete.isEnabled = false
                lifecycleScope.launch {
                    try {
                        withContext(Dispatchers.IO) { client.deleteAccount(account.id) }
                        accountsSig = ""
                        Toast.makeText(this@MainActivity, "已删除账号", Toast.LENGTH_SHORT).show()
                    } catch (e: Exception) {
                        delete.isEnabled = true
                        Toast.makeText(this@MainActivity, "删除失败：${e.message}", Toast.LENGTH_SHORT).show()
                    }
                }
            }
            accountsContainer.addView(view)
        }
    }

    private fun renderModels(list: List<ModelRow>) {
        modelsSig = list.joinToString("|") { it.id }
        modelsTitle.text = "可用模型（${list.size}）"
        modelsContainer.removeAllViews()
        for (model in list) {
            val chip = Chip(this).apply {
                text = model.id
                isCheckable = false
                isClickable = false
                isChipIconVisible = false
                chipStrokeWidth = 0f
                textSize = 12f
            }
            modelsContainer.addView(chip)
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
                    bitmap.setPixel(x, y, if (matrix.get(x, y)) Color.BLACK else Color.WHITE)
                }
            }
            bitmap
        } catch (_: Exception) {
            null
        }
    }
}
