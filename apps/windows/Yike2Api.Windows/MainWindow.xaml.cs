using System.Collections.ObjectModel;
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
    private readonly CoreProcess _core = new();
    private CoreClient? _client;
    private readonly DispatcherTimer _timer = new();
    private readonly ObservableCollection<AccountView> _accounts = [];
    private readonly ObservableCollection<ModelView> _models = [];
    private string _loginId = "";
    private bool _busy;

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
            // older Windows builds may not support Mica
        }
        AccountsList.ItemsSource = _accounts;
        ModelsList.ItemsSource = _models;
        _timer.Interval = TimeSpan.FromSeconds(2);
        _timer.Tick += async (_, _) => await RefreshAsync(quiet: true);
        _timer.Start();
        Activated += async (_, _) => await RefreshAsync();
    }

    private void EnsureClient()
    {
        _client ??= new CoreClient(_core.BaseUrl);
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
            EnsureClient();
            var healthy = await _core.IsHealthyAsync();
            if (!healthy)
            {
                StatusText.Text = "核心未运行";
                LoginStatusText.Text = "";
                LogsBox.Text = _core.ReadLogTail();
                return;
            }
            var status = await _client!.GetStatusAsync();
            if (status is null)
            {
                return;
            }
            StatusText.Text = $"核心运行中 · v{status.Version} · {status.BaseUrl} · 账号 {status.AccountCount}";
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
                var models = await _client.GetModelsAsync();
                foreach (var model in models)
                {
                    _models.Add(model);
                }
            }
            if (!string.IsNullOrEmpty(_loginId))
            {
                await PollLoginAsync();
            }
            LogsBox.Text = _core.ReadLogTail();
        }
        catch (Exception ex)
        {
            StatusText.Text = "核心未运行或不可达";
            if (!quiet)
            {
                LoginStatusText.Text = ex.Message;
            }
            LogsBox.Text = _core.ReadLogTail();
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
            LoginStatusText.Text = "正在启动核心...";
            await _core.StartAsync();
            LoginStatusText.Text = "核心已就绪";
            await RefreshAsync();
        }
        catch (Exception ex)
        {
            LoginStatusText.Text = "启动失败：" + ex.Message;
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
            await _core.StopAsync();
            _client = null;
            _loginId = "";
            _accounts.Clear();
            _models.Clear();
            QrImage.Source = null;
            LoginStatusText.Text = "";
            await RefreshAsync();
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
            EnsureClient();
            if (!await _core.IsHealthyAsync())
            {
                LoginStatusText.Text = "请先启动核心";
                return;
            }
            var view = await _client!.StartLoginAsync();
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
        if (string.IsNullOrEmpty(_loginId) || _client is null)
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
            var png = new PngByteQRCode(data).GetGraphic(12);
            _qrPng = png;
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

    private byte[]? _qrPng;
}
