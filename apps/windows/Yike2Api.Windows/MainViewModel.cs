using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Text.Json;
using Microsoft.UI.Xaml.Media.Imaging;
using QRCoder;
using Windows.Storage;
using Windows.Storage.Streams;
using Yike2Api.Windows.Services;

namespace Yike2Api.Windows;

public sealed class MainViewModel : INotifyPropertyChanged
{
    private const int Port = 8789;
    private readonly CoreClient _client = new($"http://127.0.0.1:{Port}");
    private bool _isRunning;
    private bool _isStarting;
    private string _version = "";
    private string _errorMessage = "";
    private string _loginMessage = "";
    private string _loginId = "";
    private string _modelFilter = "";
    private BitmapImage? _loginQrImage;
    private string _theme = "System";

    public ObservableCollection<AccountView> Accounts { get; } = [];
    public ObservableCollection<ModelView> Models { get; } = [];
    public ObservableCollection<ModelView> FilteredModels { get; } = [];

    public string ApiUrl => $"http://127.0.0.1:{Port}/v1";
    public string DataDir => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "yike2api", "data");

    public string Theme
    {
        get => _theme;
        set
        {
            if (_theme == value) return;
            _theme = value;
            ApplicationData.Current.LocalSettings.Values["theme"] = value;
            OnPropertyChanged();
        }
    }

    public bool IsRunning
    {
        get => _isRunning;
        private set { if (_isRunning == value) return; _isRunning = value; OnPropertyChanged(); OnPropertyChanged(nameof(StatusText)); OnPropertyChanged(nameof(CanStart)); }
    }

    public bool IsStarting
    {
        get => _isStarting;
        private set { if (_isStarting == value) return; _isStarting = value; OnPropertyChanged(); OnPropertyChanged(nameof(StatusText)); OnPropertyChanged(nameof(CanStart)); }
    }

    public bool CanStart => !IsRunning && !IsStarting;
    public string StatusText => IsStarting ? "启动中…" : IsRunning ? "运行中" : "未运行";
    public string Version { get => _version; private set { if (_version == value) return; _version = value; OnPropertyChanged(); } }
    public int AccountCount => Accounts.Count;
    public int ModelCount => Models.Count;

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

    public MainViewModel()
    {
        if (ApplicationData.Current.LocalSettings.Values["theme"] is string saved && !string.IsNullOrEmpty(saved))
        {
            _theme = saved;
        }
    }

    public event PropertyChangedEventHandler? PropertyChanged;
    private void OnPropertyChanged([CallerMemberName] string? name = null) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

    private static string BuildConfigJson() => JsonSerializer.Serialize(new
    {
        dataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "yike2api", "data"),
        host = "127.0.0.1",
        port = Port,
        apiKey = "",
        moderationRetry = 2,
    });

    public async Task StartCoreAsync()
    {
        if (IsRunning || IsStarting) return;
        IsStarting = true;
        ErrorMessage = "";
        try
        {
            var error = await Task.Run(() => NativeCore.Start(BuildConfigJson()));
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
        OnPropertyChanged(nameof(AccountCount));
        OnPropertyChanged(nameof(ModelCount));
        LoginQrImage = null;
        _loginId = "";
        LoginMessage = "";
    }

    public async Task RefreshAsync()
    {
        try
        {
            var status = await _client.GetStatusAsync();
            if (status is null) return;
            IsRunning = true;
            Version = status.Version;
            var next = status.Accounts.Select(a => new AccountView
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
                OnPropertyChanged(nameof(AccountCount));
            }
            if (Models.Count == 0)
            {
                var models = await _client.GetModelsAsync();
                Models.Clear();
                foreach (var m in models) Models.Add(m);
                OnPropertyChanged(nameof(ModelCount));
                ApplyFilter();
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

    public async Task StartLoginAsync()
    {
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
            LoginQrImage = MakeQrImage(view.QrData);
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
                LoginMessage = "登录成功";
                Models.Clear();
                await RefreshAsync();
            }
            else if (view.Status is "expired" or "error" or "cancelled")
            {
                _loginId = "";
                LoginQrImage = null;
            }
        }
        catch
        {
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
        LoginMessage = "";
        if (string.IsNullOrEmpty(id)) return;
        try { await _client.CancelLoginAsync(id); } catch { }
    }

    public void SetModelFilter(string query)
    {
        _modelFilter = query ?? "";
        ApplyFilter();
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
    }

    private static BitmapImage? MakeQrImage(string? text)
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
                writer.StoreAsync().AsTask().GetAwaiter().GetResult();
                writer.DetachStream();
            }
            stream.Seek(0);
            bitmap.SetSourceAsync(stream).AsTask().GetAwaiter().GetResult();
            return bitmap;
        }
        catch
        {
            return null;
        }
    }
}
