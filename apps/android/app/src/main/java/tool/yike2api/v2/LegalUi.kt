package tool.yike2api.v2

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Error
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

@Composable
private fun ConsentSection(title: String, body: String) {
    Surface(shape = RoundedCornerShape(18.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
            Text(body, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
fun ConsentScreen(onAgree: () -> Unit, onExit: () -> Unit) {
    var checked by remember { mutableStateOf(false) }
    var dialog by remember { mutableStateOf<Pair<String, String>?>(null) }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(
            Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(horizontal = 20.dp, vertical = 12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Image(painterResource(R.drawable.ic_logo), contentDescription = null, modifier = Modifier.size(48.dp))
                Column {
                    Text("欢迎使用 yike2api", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    Text("首次使用前，请阅读并确认以下内容", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            Spacer(Modifier.height(12.dp))
            LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                item { ConsentSection("应用性质", "本应用是第三方开源的本地 OpenAI 兼容网关，与希沃官方无任何关联或授权。仅用于本机学习、协议研究和个人效率，不得转售、共享账号或滥用。") }
                item { ConsentSection("本机数据与凭据", "你导入的账号 token、登录凭据与设置仅保存在本机应用私有目录，不会上传给开发者或第三方。卸载应用会一并清除这些数据。") }
                item { ConsentSection("网络请求", "模型请求会由本机直接发往你配置的希沃上游服务，不经过任何自建中转服务器；上游如何处理数据受其自身条款约束。") }
                item { ConsentSection("使用风险与免责", "非官方客户端可能违反希沃服务条款，并可能触发风控、限流或封禁。请使用小号并自行承担风险；因使用本应用造成的账号或数据损失，开发者不承担责任。") }
                item { ConsentSection("权限说明", "网络用于访问上游与本机网关；通知用于保持网关前台服务常驻；忽略电池优化用于后台保活；相册仅在你主动保存登录二维码时写入，返回应用后会自动删除。") }
                item {
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        TextButton(onClick = { dialog = "用户协议" to LegalTexts.TERMS }) { Text("查看《用户协议》") }
                        TextButton(onClick = { dialog = "隐私政策" to LegalTexts.PRIVACY }) { Text("查看《隐私政策》") }
                    }
                }
            }
            Row(
                Modifier.fillMaxWidth().clickable { checked = !checked }.padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(checked = checked, onCheckedChange = { checked = it })
                Text("我已阅读并同意《用户协议》与《隐私政策》", style = MaterialTheme.typography.bodyMedium)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedButton(onClick = onExit, modifier = Modifier.weight(1f)) { Text("不同意并退出") }
                Button(onClick = onAgree, enabled = checked, modifier = Modifier.weight(1f)) { Text("同意并继续") }
            }
        }
    }
    dialog?.let { (title, body) -> LegalDialog(title, body) { dialog = null } }
}

@Composable
fun LegalDialog(title: String, body: String, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Text(
                body,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.heightIn(max = 440.dp).verticalScroll(rememberScrollState()),
            )
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("我已阅读") } },
    )
}

@Composable
fun StopConfirmDialog(neverAsk: Boolean, onNeverAskChange: (Boolean) -> Unit, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(Icons.Rounded.Error, contentDescription = null, tint = MaterialTheme.colorScheme.error) },
        title = { Text("停止网关？") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("停止后本地 OpenAI 兼容 API 将立即不可用，直到再次启动。")
                Row(
                    Modifier.clickable { onNeverAskChange(!neverAsk) }.padding(vertical = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = neverAsk, onCheckedChange = onNeverAskChange)
                    Text("以后停止时不再提示", style = MaterialTheme.typography.bodyMedium)
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onConfirm) { Text("停止", color = MaterialTheme.colorScheme.error, fontWeight = FontWeight.SemiBold) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("取消") } },
    )
}

@Composable
private fun AboutRow(icon: ImageVector, title: String, subtitle: String, onClick: () -> Unit) {
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick),
    ) {
        Row(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.bodyLarge)
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Icon(Icons.Rounded.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AboutSheet(onDismiss: () -> Unit) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val context = LocalContext.current
    var dialog by remember { mutableStateOf<Pair<String, String>?>(null) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 28.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Image(painterResource(R.drawable.ic_logo), contentDescription = null, modifier = Modifier.size(72.dp))
            Spacer(Modifier.height(8.dp))
            Text("yike2api", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            Text("版本 0.4.0 · Rust 核心 0.2.0", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text("Material 3 Expressive · 本地 OpenAI 兼容网关", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(12.dp))
            Text("本应用仅供本机学习、协议研究与个人效率使用，与希沃官方无关。", style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
            Spacer(Modifier.height(16.dp))
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                AboutRow(Icons.Rounded.Info, "用户协议", "使用规则、非官方声明与免责") { dialog = "用户协议" to LegalTexts.TERMS }
                AboutRow(Icons.Rounded.Person, "隐私政策", "本机数据、二维码清理与权限说明") { dialog = "隐私政策" to LegalTexts.PRIVACY }
                AboutRow(Icons.Rounded.AutoAwesome, "开源许可", "Material 3 · Rust · OkHttp · ZXing · 字体") { dialog = "开源许可" to LegalTexts.LICENSES }
                AboutRow(Icons.Rounded.Settings, "项目主页", "github.com/XueyuanPang-Google/yike2api-v2") {
                    try { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(GITHUB_URL)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Exception) {}
                }
            }
            Spacer(Modifier.height(10.dp))
            TextButton(onClick = onDismiss) { Text("关闭") }
        }
    }
    dialog?.let { (title, body) -> LegalDialog(title, body) { dialog = null } }
}
