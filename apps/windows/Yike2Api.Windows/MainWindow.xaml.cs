using System.Collections.ObjectModel;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using QRCoder;
using Windows.Graphics;
using Windows.Storage.Streams;
using Yike2Api.Windows.Services;

namespace Yike2Api.Windows;

public sealed partial class MainWindow : Window
{
    private const int Port = 8789;
    private readonly CoreClient _client = new($"http://127.0.0.1:{Port}");
    private readonly DispatcherTimer _timer = new();
    private readonly ObservableCollection<AccountView> _accounts = [];
    private readonly ObservableCollection<ModelView> _models = [];
    private readonly StringBuilder _log = new();
    private string _loginId = "";
    private bool _busy;
    private byte[]? _qrPng;

    public MainWindow()
    {
        InitializeComponent();
        Title = "yike2api";
        try
        {
            AppWindow.Resize(new SizeInt32(1180, 780));
            SystemBackdrop = new MicaBackdrop();
        }
        catch
        {
            // Mica is unavailable on older Windows builds.
        }
        AccountsList.ItemsSource = _accounts;
        ModelsList.ItemsSource = _models;
        _timer.Interval = TimeSpan.FromSeconds(2);
        _timer.Tick += async (_, _) => await RefreshAsync(quiet: true);
        _timer.Start();
        Activated += async (_, _) => await RefreshAsync();
    }

    private void AppendLog(string text)
    {
        _log.Insert(0, $"{DateTime.Now:HH:mm:ss} {text}{Environment.NewLine}");
        if (_log.Length > 8000)
        {
            _log.Length = 8000;
        }
        LogsBox.Text = _log.ToString();
    }

    private static string BuildConfigJson() => JsonSerializer.Serialize(new
    {
        dataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "yike2api", "data"),
        host = "127.0.0.1",
        port = Port,
        apiKey = "",
        moderationRetry = 2,
    });

    private static async Task<bool> IsHealthyAsync()
    {
        try
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromSeconds(1.5) };
            using var response = await http.GetAsync($"http://127.0.0.1:{Port}/health");
            return response.IsSuccessStatusCode;
        }
        catch
        {
            return false;
        }
    }

    private async Task RefreshAsync(bool quiet = false)
    {
        if (_busy)
        {
            return;
        }
        _busy = true;
        try
        {
            var status = await _client.GetStatusAsync();
            if (status is null)
            {
                StatusText.Text = "核心未运行";
                return;
            }
            StatusText.Text = $"Rust 核心运行中 · v{status.Version} · {status.BaseUrl} · 账号 {status.AccountCount}";
            _accounts.Clear();
            foreach (var account in status.Accounts)
            {
                _accounts.Add(new AccountView
                {
                    Title = string.IsNullOrEmpty(account.NickName) ? account.Uid : account.NickName,
                    Subtitle = $"{account.UnitName} · UID {account.Uid} · token …{account.TokenTail}",
                    Status = account.Enabled ? account.Status : "disabled",
                });
            }
            if (_models.Count == 0)
            {
                foreach (var model in await _client.GetModelsAsync())
                {
                    _models.Add(model);
                }
            }
            if (!string.IsNullOrEmpty(_loginId))
            {
                await PollLoginAsync();
            }
        }
        catch (Exception ex)
        {
            StatusText.Text = "核心未运行";
            if (!quiet)
            {
                LoginStatusText.Text = ex.Message;
            }
        }
        finally
        {
            _busy = false;
        }
    }

    private async void StartButton_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            StartButton.IsEnabled = false;
            if (await IsHealthyAsync())
            {
                AppendLog("核心已在运行");
                await RefreshAsync();
                return;
            }
            var error = NativeCore.Start(BuildConfigJson());
            if (!string.IsNullOrEmpty(error))
            {
                throw new InvalidOperationException(error);
            }
            AppendLog("Rust 核心已启动（进程内）");
            await RefreshAsync();
        }
        catch (Exception ex)
        {
            LoginStatusText.Text = "启动失败：" + ex.Message;
            AppendLog("启动失败：" + ex.Message);
        }
        finally
        {
            StartButton.IsEnabled = true;
        }
    }

    private async void StopButton_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            StopButton.IsEnabled = false;
            var error = NativeCore.Stop();
            if (!string.IsNullOrEmpty(error))
            {
                AppendLog("停止返回：" + error);
            }
            _loginId = "";
            _accounts.Clear();
            _models.Clear();
            QrImage.Source = null;
            LoginStatusText.Text = "";
            StatusText.Text = "核心已停止";
            AppendLog("Rust 核心已停止");
        }
        finally
        {
            StopButton.IsEnabled = true;
        }
    }

    private async void RefreshButton_Click(object sender, RoutedEventArgs e)
    {
        _models.Clear();
        await RefreshAsync();
    }

    private async void LoginButton_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            if (!await IsHealthyAsync())
            {
                LoginStatusText.Text = "请先启动核心";
                return;
            }
            var view = await _client.StartLoginAsync();
            if (view is null || string.IsNullOrEmpty(view.Id))
            {
                LoginStatusText.Text = "创建登录会话失败";
                return;
            }
            _loginId = view.Id;
            LoginStatusText.Text = view.Message;
            await ShowQrAsync(view.QrData);
        }
        catch (Exception ex)
        {
            LoginStatusText.Text = "获取二维码失败：" + ex.Message;
        }
    }

    private async Task PollLoginAsync()
    {
        if (string.IsNullOrEmpty(_loginId))
        {
            return;
        }
        try
        {
            var view = await _client.GetLoginAsync(_loginId);
            if (view is null)
            {
                return;
            }
            LoginStatusText.Text = string.IsNullOrEmpty(view.Message) ? view.Status : view.Message;
            if (view.Status is "success" or "expired" or "error" or "cancelled")
            {
                _loginId = "";
                _models.Clear();
                if (view.Status == "success")
                {
                    QrImage.Source = null;
                    AppendLog("扫码登录成功");
                }
                await RefreshAsync(quiet: true);
            }
        }
        catch (Exception ex)
        {
            LoginStatusText.Text = "轮询登录状态失败：" + ex.Message;
        }
    }

    private async Task ShowQrAsync(string text)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            return;
        }
        await Task.Run(() =>
        {
            using var generator = new QRCodeGenerator();
            using var data = generator.CreateQrCode(text, QRCodeGenerator.ECCLevel.M);
            _qrPng = new PngByteQRCode(data).GetGraphic(12);
        });
        if (_qrPng is null)
        {
            return;
        }
        using var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
        {
            writer.WriteBytes(_qrPng);
            await writer.StoreAsync();
            writer.DetachStream();
        }
        stream.Seek(0);
        var bitmap = new BitmapImage();
        await bitmap.SetSourceAsync(stream);
        QrImage.Source = bitmap;
    }
}
