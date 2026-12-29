using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Runtime.CompilerServices;
using System.Security.Cryptography;
using System.Text.Json;
using Microsoft.UI.Xaml.Media.Imaging;
using QRCoder;
using Windows.Storage.Streams;
using Yike2Api.Windows.Services;

namespace Yike2Api.Windows;

public sealed class MainViewModel : INotifyPropertyChanged
{
    private const int Port = 8789;
    private readonly CoreClient _client = new($"http://127.0.0.1:{Port}");
    private readonly string _lanIp = DetectLanIp();
    private bool _isRunning;
    private bool _isStarting;
    private string _version = "";
    private string _errorMessage = "";
    private string _loginMessage = "";
    private string _loginId = "";
    private string _loginUrl = "";
    private string _importMessage = "";
    private string _modelFilter = "";
    private BitmapImage? _loginQrImage;
    private string _theme = "System";
    private string _navigationStyle = "Left";
    private bool _bindAll;
    private int _moderationRetry = 2;
    private bool _keyAuthEnabled = true;

    public ObservableCollection<AccountView> Accounts { get; } = [];
    public ObservableCollection<ModelView> Models { get; } = [];
    public ObservableCollection<ModelView> FilteredModels { get; } = [];
    public ObservableCollection<ApiKeyView> ApiKeys { get; } = [];

    public string DataDir => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "yike2api", "data");
    public string LocalApiUrl => $"http://127.0.0.1:{Port}/v1";
    public string LanApiUrl => _lanIp.Length > 0 ? $"http://{_lanIp}:{Port}/v1" : "未检测到局域网地址";
    public string ApiUrl => BindAll && _lanIp.Length > 0 ? LanApiUrl : LocalApiUrl;
    public string ApiUrlDetail => BindAll ? $"本机 {LocalApiUrl} · 局域网 {LanApiUrl}" : LocalApiUrl;
    public string ListenHost => BindAll ? "0.0.0.0" : "127.0.0.1";
    public string ListenSummary => BindAll ? "监听 0.0.0.0 · 局域网可访问" : "监听 127.0.0.1 · 仅本机";

    private static string DetectLanIp()
    {
        try
        {
            var candidates = NetworkInterface.GetAllNetworkInterfaces()
                .Where(n => n.OperationalStatus == OperationalStatus.Up && n.NetworkInterfaceType != NetworkInterfaceType.Loopback)
                .SelectMany(n => n.GetIPProperties().UnicastAddresses)
                .Where(a => a.Address.AddressFamily == AddressFamily.InterNetwork && !IPAddress.IsLoopback(a.Address))
                .Select(a => a.Address.ToString())
                .Where(ip => !ip.StartsWith("169.254."))
                .ToList();
            return candidates.FirstOrDefault(ip => ip.StartsWith("192.168."))
                ?? candidates.FirstOrDefault(ip => ip.StartsWith("10."))
                ?? candidates.FirstOrDefault()
                ?? "";
        }
        catch
        {
            return "";
        }
    }

    public string Theme
    {
        get => _theme;
        set
        {
            if (_theme == value) return;
            _theme = value;
            SaveUiSettings();
            OnPropertyChanged();
        }
    }

    public string NavigationStyle
    {
        get => _navigationStyle;
        set
        {
            if (_navigationStyle == value) return;
            _navigationStyle = value == "Top" ? "Top" : "Left";
            SaveUiSettings();
            OnPropertyChanged();
        }
    }

    public bool BindAll
    {
        get => _bindAll;
        set
        {
            if (_bindAll == value) return;
            _bindAll = value;
            SaveUiSettings();
            OnPropertyChanged();
            OnPropertyChanged(nameof(ListenHost));
            OnPropertyChanged(nameof(ListenSummary));
            OnPropertyChanged(nameof(ApiUrl));
            OnPropertyChanged(nameof(ApiUrlDetail));
        }
    }

    public int ModerationRetry
    {
        get => _moderationRetry;
        set
        {
            var next = Math.Clamp(value, 0, 3);
            if (_moderationRetry == next) return;
            _moderationRetry = next;
            SaveUiSettings();
            OnPropertyChanged();
        }
    }

    public bool KeyAuthEnabled
    {
        get => _keyAuthEnabled;
        set
        {
            if (_keyAuthEnabled == value) return;
            _keyAuthEnabled = value;
            SaveApiKeys();
            OnPropertyChanged();
            NotifyKeys();
        }
    }

    public string ApiKeySummary => $"{ApiKeys.Count} 个密钥，{ApiKeys.Count(k => k.Enabled)} 个启用";
    public string KeyAuthSummary => !KeyAuthEnabled ? "未启用鉴权，任何请求都可调用" : (ApiKeys.Any(k => k.Enabled) ? "已启用 API Key 鉴权" : "没有启用的密钥，当前不校验鉴权");
    public bool HasKeyAuthWarning => !KeyAuthEnabled || !ApiKeys.Any(k => k.Enabled);
    public bool HasApiKeys => ApiKeys.Count > 0;

    public bool IsRunning
    {
        get => _isRunning;
        private set { if (_isRunning == value) return; _isRunning = value; NotifyStatus(); }
    }

    public bool IsStarting
    {
        get => _isStarting;
        private set { if (_isStarting == value) return; _isStarting = value; NotifyStatus(); }
    }

    private void NotifyStatus()
    {
        OnPropertyChanged(nameof(StatusText));
        OnPropertyChanged(nameof(CanStart));
        OnPropertyChanged(nameof(CanToggle));
        OnPropertyChanged(nameof(PrimaryActionText));
    }

    public bool CanStart => !IsRunning && !IsStarting;
    public bool CanToggle => !IsStarting;
    public string PrimaryActionText => IsStarting ? "启动中…" : IsRunning ? "停止网关" : "启动网关";
    public string StatusText => IsStarting ? "启动中…" : IsRunning ? "运行中" : "未运行";
    public string Version
    {
        get => _version;
        private set
        {
            if (_version == value) return;
            _version = value;
            OnPropertyChanged();
            OnPropertyChanged(nameof(VersionSummary));
        }
    }
    public int AccountCount => Accounts.Count;
    public int ModelCount => Models.Count;
    public string AccountSummary => $"账号 {Accounts.Count}";
    public string ModelSummary => $"模型 {Models.Count}";
    public string AccountsTileDescription => Accounts.Count > 0 ? $"{Accounts.Count} 个账号 · 点击管理" : "还没有账号 · 点击添加";
    public string ModelsTileDescription => Models.Count > 0 ? $"{Models.Count} 个可用模型 · 点击查看" : "还没有模型 · 启动后同步";
    public string KeysTileDescription => KeyAuthEnabled ? $"{ApiKeys.Count(k => k.Enabled)} 个启用密钥 · 鉴权开启" : $"{ApiKeys.Count} 个密钥 · 鉴权已关闭";
    public string VersionSummary => string.IsNullOrEmpty(Version) ? "版本 —" : $"版本 {Version}";
    public bool HasAccounts => Accounts.Count > 0;
    public bool HasModels => Models.Count > 0;
    public bool HasFilteredModels => FilteredModels.Count > 0;
    public string ModelFilter => _modelFilter;

    public string ErrorMessage
    {
        get => _errorMessage;
        private set { if (_errorMessage == value) return; _errorMessage = value; OnPropertyChanged(); OnPropertyChanged(nameof(HasError)); }
    }
    public bool HasError => !string.IsNullOrEmpty(_errorMessage);

    public string LoginMessage
    {
        get => _loginMessage;
        private set { if (_loginMessage == value) return; _loginMessage = value; OnPropertyChanged(); }
    }
    public BitmapImage? LoginQrImage
    {
        get => _loginQrImage;
        private set { if (ReferenceEquals(_loginQrImage, value)) return; _loginQrImage = value; OnPropertyChanged(); }
    }
    public string LoginUrl => _loginUrl;
    public bool HasLoginUrl => !string.IsNullOrEmpty(_loginUrl);

    public string ImportMessage
    {
        get => _importMessage;
        private set { if (_importMessage == value) return; _importMessage = value; OnPropertyChanged(); }
    }

    public MainViewModel()
    {
        LoadUiSettings();
        LoadApiKeys();
    }

    private static string UiSettingsDir => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "yike2api");
    private static string UiSettingsPath => Path.Combine(UiSettingsDir, "ui-settings.json");
    private static string ApiKeysPath => Path.Combine(UiSettingsDir, "sk-keys.json");

    private static readonly JsonSerializerOptions KeyJsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = true,
        WriteIndented = true,
    };


    // Unpackaged WinUI apps have no package identity, so ApplicationData.Current is unavailable.
    private void LoadUiSettings()
    {
        try
        {
            if (!File.Exists(UiSettingsPath)) return;
            using var doc = JsonDocument.Parse(File.ReadAllText(UiSettingsPath));
            var root = doc.RootElement;
            if (root.TryGetProperty("theme", out var themeEl) && themeEl.GetString() is string saved && !string.IsNullOrEmpty(saved))
            {
                _theme = saved;
            }
            if (root.TryGetProperty("navigationStyle", out var navEl) && navEl.GetString() is string savedNav && !string.IsNullOrEmpty(savedNav))
            {
                _navigationStyle = savedNav == "Top" ? "Top" : "Left";
            }
            if (root.TryGetProperty("bindAll", out var bindEl) && (bindEl.ValueKind == JsonValueKind.True || bindEl.ValueKind == JsonValueKind.False))
            {
                _bindAll = bindEl.GetBoolean();
            }
            if (root.TryGetProperty("moderationRetry", out var retryEl) && retryEl.TryGetInt32(out var retry))
            {
                _moderationRetry = Math.Clamp(retry, 0, 3);
            }
        }
        catch
        {
        }
    }

    private void SaveUiSettings()
    {
        try
        {
            Directory.CreateDirectory(UiSettingsDir);
            File.WriteAllText(UiSettingsPath, JsonSerializer.Serialize(new
            {
                theme = _theme,
                navigationStyle = _navigationStyle,
                bindAll = _bindAll,
                moderationRetry = _moderationRetry,
            }));
        }
        catch
        {
        }
    }

    private void LoadApiKeys()
    {
        try
        {
            if (File.Exists(ApiKeysPath))
            {
                var file = JsonSerializer.Deserialize<KeysFile>(File.ReadAllText(ApiKeysPath), KeyJsonOptions);
                if (file is not null)
                {
                    _keyAuthEnabled = file.Enabled;
                    foreach (var key in file.Keys ?? [])
                    {
                        if (string.IsNullOrWhiteSpace(key.Key)) continue;
                        if (string.IsNullOrEmpty(key.Id)) key.Id = Guid.NewGuid().ToString("N");
                        if (string.IsNullOrEmpty(key.Name)) key.Name = "密钥";
                        ApiKeys.Add(key);
                    }
                }
            }
        }
        catch
        {
        }
        if (ApiKeys.Count == 0)
        {
            ApiKeys.Add(NewApiKey("默认密钥"));
            SaveApiKeys();
        }
    }

    private void SaveApiKeys()
    {
        try
        {
            Directory.CreateDirectory(UiSettingsDir);
            var file = new KeysFile { Enabled = _keyAuthEnabled, Keys = ApiKeys.ToList() };
            File.WriteAllText(ApiKeysPath, JsonSerializer.Serialize(file, KeyJsonOptions));
        }
        catch
        {
        }
    }

    private static ApiKeyView NewApiKey(string name)
    {
        var hex = Convert.ToHexString(RandomNumberGenerator.GetBytes(16)).ToLowerInvariant();
        return new ApiKeyView
        {
            Id = Guid.NewGuid().ToString("N"),
            Name = string.IsNullOrWhiteSpace(name) ? "新密钥" : name.Trim(),
            Key = $"sk-yike-{hex}",
            Enabled = true,
        };
    }

    public ApiKeyView AddApiKey(string name)
    {
        var key = NewApiKey(name);
        ApiKeys.Add(key);
        SaveApiKeys();
        NotifyKeys();
        return key;
    }

    public void RemoveApiKey(string id)
    {
        var key = ApiKeys.FirstOrDefault(k => k.Id == id);
        if (key is null) return;
        ApiKeys.Remove(key);
        SaveApiKeys();
        NotifyKeys();
    }

    public void SetApiKeyEnabled(string id, bool enabled)
    {
        var key = ApiKeys.FirstOrDefault(k => k.Id == id);
        if (key is null || key.Enabled == enabled) return;
        key.Enabled = enabled;
        SaveApiKeys();
        NotifyKeys();
    }

    private void NotifyKeys()
    {
        OnPropertyChanged(nameof(ApiKeySummary));
        OnPropertyChanged(nameof(KeysTileDescription));
        OnPropertyChanged(nameof(KeyAuthSummary));
        OnPropertyChanged(nameof(HasKeyAuthWarning));
        OnPropertyChanged(nameof(HasApiKeys));
    }

    public event Action<string>? NavigateRequested;
    public void RequestNavigation(string tag) => NavigateRequested?.Invoke(tag);

    public event PropertyChangedEventHandler? PropertyChanged;
    private void OnPropertyChanged([CallerMemberName] string? name = null) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

    private string BuildConfigJson()
    {
        var keys = KeyAuthEnabled
            ? ApiKeys.Where(k => k.Enabled && !string.IsNullOrWhiteSpace(k.Key)).Select(k => k.Key).ToArray()
            : [];
        return JsonSerializer.Serialize(new
        {
            dataDir = DataDir,
            host = ListenHost,
            port = Port,
            apiKey = "",
            apiKeys = keys,
            moderationRetry = _moderationRetry,
        });
    }

    public async Task StartCoreAsync()
    {
        if (IsRunning || IsStarting) return;
        IsStarting = true;
        ErrorMessage = "";
        try
        {
            var config = BuildConfigJson();
            var error = await Task.Run(() => NativeCore.Start(config));
            if (!string.IsNullOrEmpty(error))
            {
                ErrorMessage = error;
                return;
            }
            await Task.Delay(900);
            await RefreshAsync();
        }
        catch (Exception ex)
        {
            ErrorMessage = "启动失败：" + ex.Message;
        }
        finally
        {
            IsStarting = false;
        }
    }

    public async Task StopCoreAsync()
    {
        try
        {
            await Task.Run(() => NativeCore.Stop());
        }
        catch (Exception ex)
        {
            ErrorMessage = "停止失败：" + ex.Message;
        }
        IsRunning = false;
        IsStarting = false;
        Version = "";
        Accounts.Clear();
        Models.Clear();
        FilteredModels.Clear();
        NotifyAccounts();
        NotifyModels();
        OnPropertyChanged(nameof(HasFilteredModels));
        LoginQrImage = null;
        _loginId = "";
        SetLoginUrl("");
        LoginMessage = "";
        ImportMessage = "";
    }

    public async Task RestartIfRunningAsync()
    {
        if (!IsRunning || IsStarting) return;
        await StopCoreAsync();
        await StartCoreAsync();
    }

    public async Task RefreshAsync()
    {
        try
        {
            var status = await _client.GetStatusAsync();
            if (status is null) return;
            IsRunning = true;
            Version = status.Version;
            var next = (status.Accounts ?? []).Select(a => new AccountView
            {
                Id = a.Id,
                Title = string.IsNullOrEmpty(a.NickName) ? a.Uid : a.NickName,
                Subtitle = $"{a.UnitName} · UID {a.Uid} · token …{a.TokenTail}",
                Status = a.Enabled ? a.Status : "disabled",
            }).ToList();
            if (next.Count != Accounts.Count || next.Where((a, i) => a.Id != Accounts[i].Id || a.Status != Accounts[i].Status || a.Title != Accounts[i].Title).Any())
            {
                Accounts.Clear();
                foreach (var item in next) Accounts.Add(item);
                NotifyAccounts();
            }
            if (next.Count == 0 && Models.Count > 0)
            {
                Models.Clear();
                FilteredModels.Clear();
                NotifyModels();
                OnPropertyChanged(nameof(HasFilteredModels));
            }
            // With no accounts /api/models returns 401; a model-list failure must not mark the gateway as stopped.
            if (Models.Count == 0 && next.Count > 0)
            {
                await SyncModelsAsync(false);
            }
            if (!string.IsNullOrEmpty(_loginId))
            {
                await PollLoginAsync();
            }
            ErrorMessage = "";
        }
        catch
        {
            if (IsRunning || IsStarting)
            {
                IsRunning = false;
                IsStarting = false;
            }
        }
    }

    public async Task<string> SyncModelsAsync(bool force)
    {
        if (!IsRunning) return "请先启动网关";
        try
        {
            var models = await _client.GetModelsAsync(force);
            Models.Clear();
            foreach (var m in models) Models.Add(m);
            NotifyModels();
            ApplyFilter();
            return Models.Count > 0 ? $"已同步 {Models.Count} 个模型" : "已同步，但上游未返回可用模型";
        }
        catch (Exception ex)
        {
            return "同步失败：" + ex.Message;
        }
    }

    private void SetLoginUrl(string value)
    {
        if (_loginUrl == value) return;
        _loginUrl = value;
        OnPropertyChanged(nameof(LoginUrl));
        OnPropertyChanged(nameof(HasLoginUrl));
    }

    public async Task StartLoginAsync()
    {
        if (!IsRunning)
        {
            LoginMessage = "请先启动网关，再获取登录二维码";
            return;
        }
        try
        {
            var view = await _client.StartLoginAsync();
            if (view is null || string.IsNullOrEmpty(view.Id))
            {
                LoginMessage = "创建登录会话失败";
                return;
            }
            _loginId = view.Id;
            LoginMessage = string.IsNullOrEmpty(view.Message) ? "等待扫码" : view.Message;
            SetLoginUrl(string.IsNullOrEmpty(view.QrData) ? view.QrDataUrl : view.QrData);
            var qrImage = await MakeQrImageAsync(view.QrData);
            if (qrImage is null && !string.IsNullOrWhiteSpace(view.QrData))
            {
                LoginMessage = "二维码生成失败，请复制下方登录链接在微信中打开";
            }
            LoginQrImage = qrImage;
        }
        catch (Exception ex)
        {
            LoginMessage = "获取二维码失败：" + ex.Message;
        }
    }

    private async Task PollLoginAsync()
    {
        try
        {
            var view = await _client.GetLoginAsync(_loginId);
            if (view is null) return;
            LoginMessage = string.IsNullOrEmpty(view.Message) ? view.Status : view.Message;
            if (view.Status == "success")
            {
                _loginId = "";
                LoginQrImage = null;
                SetLoginUrl("");
                LoginMessage = "登录成功";
                Models.Clear();
                await RefreshAsync();
            }
            else if (view.Status is "expired" or "error" or "cancelled")
            {
                _loginId = "";
                LoginQrImage = null;
                SetLoginUrl("");
            }
        }
        catch
        {
        }
    }

    public void ClearImportMessage() => ImportMessage = "";

    public async Task<bool> ImportTokenAsync(string token)
    {
        var trimmed = (token ?? "").Trim();
        if (trimmed.Length == 0)
        {
            ImportMessage = "请填写 x-auth-token";
            return false;
        }
        if (!IsRunning)
        {
            ImportMessage = "请先启动网关，再导入 Token";
            return false;
        }
        try
        {
            ImportMessage = await _client.ImportTokenAsync(trimmed);
            Models.Clear();
            await RefreshAsync();
            return true;
        }
        catch (Exception ex)
        {
            ImportMessage = "导入失败：" + ex.Message;
            return false;
        }
    }

    public async Task DeleteAccountAsync(string id)
    {
        try
        {
            await _client.DeleteAccountAsync(id);
            await RefreshAsync();
        }
        catch (Exception ex)
        {
            ErrorMessage = "删除失败：" + ex.Message;
        }
    }

    public async Task CancelLoginAsync()
    {
        var id = _loginId;
        _loginId = "";
        LoginQrImage = null;
        SetLoginUrl("");
        LoginMessage = "";
        if (string.IsNullOrEmpty(id)) return;
        try { await _client.CancelLoginAsync(id); } catch { }
    }

    public void SetModelFilter(string query)
    {
        _modelFilter = query ?? "";
        OnPropertyChanged(nameof(ModelFilter));
        ApplyFilter();
    }

    private void NotifyAccounts()
    {
        OnPropertyChanged(nameof(AccountCount));
        OnPropertyChanged(nameof(AccountSummary));
        OnPropertyChanged(nameof(AccountsTileDescription));
        OnPropertyChanged(nameof(HasAccounts));
    }

    private void NotifyModels()
    {
        OnPropertyChanged(nameof(ModelCount));
        OnPropertyChanged(nameof(ModelSummary));
        OnPropertyChanged(nameof(ModelsTileDescription));
        OnPropertyChanged(nameof(HasModels));
    }

    private void ApplyFilter()
    {
        FilteredModels.Clear();
        foreach (var model in Models)
        {
            if (string.IsNullOrWhiteSpace(_modelFilter) || model.Id.Contains(_modelFilter.Trim(), StringComparison.OrdinalIgnoreCase))
            {
                FilteredModels.Add(model);
            }
        }
        OnPropertyChanged(nameof(HasFilteredModels));
    }

    private static async Task<BitmapImage?> MakeQrImageAsync(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return null;
        try
        {
            using var generator = new QRCodeGenerator();
            using var data = generator.CreateQrCode(text, QRCodeGenerator.ECCLevel.M);
            var png = new PngByteQRCode(data).GetGraphic(12);
            var bitmap = new BitmapImage();
            using var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
            {
                writer.WriteBytes(png);
                await writer.StoreAsync();
                writer.DetachStream();
            }
            stream.Seek(0);
            await bitmap.SetSourceAsync(stream);
            return bitmap;
        }
        catch
        {
            return null;
        }
    }
}
