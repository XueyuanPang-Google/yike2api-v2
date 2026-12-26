package tool.yike2api.v2

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            YikeTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    GatewayScreen()
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GatewayScreen() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var statusText by remember { mutableStateOf("正在检查...") }
    var accounts by remember { mutableStateOf<List<AccountRow>>(emptyList()) }
    var models by remember { mutableStateOf<List<ModelRow>>(emptyList()) }
    var login by remember { mutableStateOf<LoginInfo?>(null) }
    var message by remember { mutableStateOf("") }
    var qrBitmap by remember { mutableStateOf<Bitmap?>(null) }
    val client = remember { ApiClient(Core.baseUrl(context), Core.apiKey(context)) }

    val notificationPermission = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { }
    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    LaunchedEffect(Unit) {
        while (true) {
            try {
                val s = withContext(Dispatchers.IO) { client.status() }
                statusText = "核心运行中 · v${s.optString("version")} · 账号 ${s.optInt("accountCount")}"
                accounts = withContext(Dispatchers.IO) { client.accounts() }
                if (models.isEmpty()) {
                    models = withContext(Dispatchers.IO) { client.models() }
                }
                login?.let { info ->
                    val next = withContext(Dispatchers.IO) { client.pollLogin(info.id) }
                    login = next
                    when (next.status) {
                        "success" -> {
                            qrBitmap = null
                            message = "登录成功"
                            models = withContext(Dispatchers.IO) { client.models() }
                        }
                        "expired", "error", "cancelled" -> {
                            qrBitmap = null
                            message = next.message
                        }
                    }
                }
            } catch (_: Exception) {
                statusText = "核心未运行"
            }
            delay(2000)
        }
    }

    Scaffold(topBar = { TopAppBar(title = { Text("yike2api") }) }) { padding ->
        Column(
            modifier = Modifier
                .padding(padding)
                .padding(16.dp)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(statusText, style = MaterialTheme.typography.bodyMedium)
            Text("API: ${Core.baseUrl(context)}/v1", style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = {
                    GatewayService.start(context)
                    message = "正在启动前台服务..."
                }) { Text("启动网关") }
                OutlinedButton(onClick = {
                    GatewayService.stop(context)
                    statusText = "已停止"
                }) { Text("停止") }
            }
            HorizontalDivider()
            Text("登录", style = MaterialTheme.typography.titleMedium)
            Button(onClick = {
                scope.launch {
                    try {
                        val info = withContext(Dispatchers.IO) { client.startLogin() }
                        login = info
                        message = info.message
                        qrBitmap = withContext(Dispatchers.Default) { makeQr(info.qrData) }
                    } catch (e: Exception) {
                        message = "获取二维码失败：${e.message}"
                    }
                }
            }) { Text("获取登录二维码") }
            qrBitmap?.let {
                Image(
                    bitmap = it.asImageBitmap(),
                    contentDescription = "登录二维码",
                    modifier = Modifier.size(240.dp).align(Alignment.CenterHorizontally),
                )
            }
            if (message.isNotEmpty()) {
                Text(message, style = MaterialTheme.typography.bodySmall)
            }
            HorizontalDivider()
            Text("账号池（${accounts.size}）", style = MaterialTheme.typography.titleMedium)
            accounts.forEach { account ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp)) {
                        Text(account.title, style = MaterialTheme.typography.titleSmall)
                        Text(account.subtitle, style = MaterialTheme.typography.bodySmall)
                        Text("状态：${account.status}", style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            HorizontalDivider()
            Text("可用模型（${models.size}）", style = MaterialTheme.typography.titleMedium)
            models.forEach { model ->
                Text(model.id, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

fun makeQr(text: String): Bitmap? {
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
