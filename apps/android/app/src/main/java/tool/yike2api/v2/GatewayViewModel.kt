package tool.yike2api.v2

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

data class GatewayUiState(
    val running: Boolean = false,
    val starting: Boolean = false,
    val version: String = "",
    val accountCount: Int = 0,
    val accounts: List<AccountRow> = emptyList(),
    val models: List<ModelRow> = emptyList(),
    val login: LoginInfo? = null,
    val loginMessage: String = "",
    val modelSyncMessage: String = "",
)

class GatewayViewModel(app: Application) : AndroidViewModel(app) {
    private val appContext: Application = app
    private val client = ApiClient(Core.baseUrl(app), Core.apiKey(app))
    private val _state = MutableStateFlow(GatewayUiState())
    val state: StateFlow<GatewayUiState> = _state.asStateFlow()

    init {
        viewModelScope.launch {
            while (isActive) {
                refresh()
                delay(2000)
            }
        }
    }

    private suspend fun refresh() {
        val current = _state.value
        try {
            val s = withContext(Dispatchers.IO) { client.status() }
            val accounts = try {
                withContext(Dispatchers.IO) { client.accounts() }
            } catch (_: Exception) {
                current.accounts
            }
            var login = current.login
            var loginMessage = current.loginMessage
            var justLoggedIn = false
            if (login != null) {
                val next = withContext(Dispatchers.IO) { client.pollLogin(login.id) }
                loginMessage = next.message
                when (next.status) {
                    "success" -> {
                        login = null
                        justLoggedIn = true
                        loginMessage = "登录成功"
                    }
                    "expired", "error", "cancelled" -> login = null
                    else -> login = next
                }
            }
            // /api/models returns 401 while the account pool is empty; never let that mark the gateway as stopped.
            val models = if ((current.models.isEmpty() || justLoggedIn) && accounts.isNotEmpty()) {
                try {
                    withContext(Dispatchers.IO) { client.models(false) }
                } catch (_: Exception) {
                    current.models
                }
            } else if (accounts.isEmpty()) {
                emptyList()
            } else {
                current.models
            }
            _state.value = current.copy(
                running = true,
                starting = false,
                version = s.optString("version"),
                accountCount = s.optInt("accountCount"),
                accounts = accounts,
                models = models,
                login = login,
                loginMessage = loginMessage,
            )
        } catch (_: Exception) {
            if (current.running || current.starting) {
                _state.value = current.copy(running = false, starting = false)
            }
        }
    }

    fun startGateway() {
        if (_state.value.starting) return
        _state.value = _state.value.copy(starting = true)
        GatewayService.start(appContext)
        viewModelScope.launch {
            delay(1500)
            _state.value = _state.value.copy(starting = false)
        }
    }

    fun stopGateway() {
        GatewayService.stop(appContext)
        _state.value = GatewayUiState()
    }

    fun refreshModels() {
        if (!_state.value.running) {
            _state.value = _state.value.copy(modelSyncMessage = "请先启动网关")
            return
        }
        viewModelScope.launch {
            try {
                val models = withContext(Dispatchers.IO) { client.models(true) }
                _state.value = _state.value.copy(models = models, modelSyncMessage = "已同步 ${models.size} 个模型")
            } catch (e: Exception) {
                _state.value = _state.value.copy(modelSyncMessage = "同步失败：${e.message}")
            }
        }
    }

    fun startLogin() {
        viewModelScope.launch {
            try {
                val info = withContext(Dispatchers.IO) { client.startLogin() }
                _state.value = _state.value.copy(login = info, loginMessage = info.message)
            } catch (e: Exception) {
                _state.value = _state.value.copy(loginMessage = "获取二维码失败：${e.message}")
            }
        }
    }

    fun cancelLogin() {
        val id = _state.value.login?.id ?: return
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { client.cancelLogin(id) }
            } catch (_: Exception) {
            }
            _state.value = _state.value.copy(login = null, loginMessage = "")
        }
    }

    fun deleteAccount(id: String) {
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { client.deleteAccount(id) }
                refresh()
            } catch (e: Exception) {
                _state.value = _state.value.copy(loginMessage = "删除失败：${e.message}")
            }
        }
    }
}

