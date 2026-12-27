using System.Diagnostics;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace Yike2Api.Windows;

public sealed partial class SettingsPage : Page
{
    private MainViewModel? _vm;
    private bool _loading;

    public SettingsPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        _vm = e.Parameter as MainViewModel;
        DataContext = _vm;
        _loading = true;
        ThemeBox.SelectedIndex = _vm?.Theme switch { "Light" => 0, "Dark" => 1, _ => 2 };
        NavigationBox.SelectedIndex = _vm?.NavigationStyle == "Top" ? 1 : 0;
        BindAllBox.SelectedIndex = _vm?.BindAll == true ? 1 : 0;
        ModerationBox.SelectedIndex = Math.Clamp(_vm?.ModerationRetry ?? 2, 0, 3);
        _loading = false;
    }

    private void ShowStatus(string title, string message)
    {
        SettingsStatusBar.Title = title;
        SettingsStatusBar.Message = message;
        SettingsStatusBar.IsOpen = true;
    }

    private async void BindAllBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_loading || _vm is null) return;
        var tag = (BindAllBox.SelectedItem as ComboBoxItem)?.Tag as string;
        var bindAll = tag == "Lan";
        if (_vm.BindAll == bindAll) return;
        _vm.BindAll = bindAll;
        await _vm.RestartIfRunningAsync();
        ShowStatus("监听地址已更新", _vm.IsRunning ? $"已重启网关：{_vm.ListenSummary}，{_vm.ApiUrl}" : $"{_vm.ListenSummary}，下次启动网关生效");
    }

    private async void ModerationBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_loading || _vm is null) return;
        var tag = (ModerationBox.SelectedItem as ComboBoxItem)?.Tag as string;
        if (!int.TryParse(tag, out var retry) || _vm.ModerationRetry == retry) return;
        _vm.ModerationRetry = retry;
        await _vm.RestartIfRunningAsync();
        ShowStatus("审核拒答重试已更新", _vm.IsRunning ? $"已重启网关：重试 {retry} 次" : $"重试 {retry} 次，下次启动网关生效");
    }

    private void ThemeBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_loading || _vm is null) return;
        if ((ThemeBox.SelectedItem as ComboBoxItem)?.Tag is string tag) _vm.Theme = tag;
    }

    private void NavigationBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_loading || _vm is null) return;
        if ((NavigationBox.SelectedItem as ComboBoxItem)?.Tag is string tag) _vm.NavigationStyle = tag;
    }

    private void CopyApi_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        var package = new DataPackage();
        package.SetText(_vm.ApiUrl);
        Clipboard.SetContent(package);
    }

    private void OpenDataDir_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        try
        {
            Directory.CreateDirectory(_vm.DataDir);
            Process.Start(new ProcessStartInfo("explorer.exe", $"\"{_vm.DataDir}\"") { UseShellExecute = true });
        }
        catch
        {
        }
    }
}
