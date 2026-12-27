using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace Yike2Api.Windows;

public sealed partial class KeysPage : Page
{
    private MainViewModel? _vm;
    private bool _loading;

    public KeysPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        _vm = e.Parameter as MainViewModel;
        DataContext = _vm;
        _loading = true;
        KeyAuthSwitch.IsOn = _vm?.KeyAuthEnabled ?? true;
        _loading = false;
    }

    private void ShowStatus(string title, string message)
    {
        StatusBar.Title = title;
        StatusBar.Message = message;
        StatusBar.IsOpen = true;
    }

    private async void KeyAuthSwitch_Toggled(object sender, RoutedEventArgs e)
    {
        if (_loading || _vm is null) return;
        if (_vm.KeyAuthEnabled == KeyAuthSwitch.IsOn) return;
        _vm.KeyAuthEnabled = KeyAuthSwitch.IsOn;
        await _vm.RestartIfRunningAsync();
        ShowStatus(_vm.KeyAuthEnabled ? "已启用 API Key 鉴权" : "已关闭 API Key 鉴权", _vm.IsRunning ? "已重启网关并生效" : "下次启动网关时生效");
    }

    private async void NewKey_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        NewKeyNameBox.Text = "";
        NewKeyDialog.XamlRoot = XamlRoot;
        await NewKeyDialog.ShowAsync();
    }

    private async void NewKeyDialog_PrimaryButtonClick(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        if (_vm is null) return;
        var key = _vm.AddApiKey(NewKeyNameBox.Text);
        await _vm.RestartIfRunningAsync();
        ShowStatus("已创建 API Key", $"{key.Name}：{key.Key}");
    }

    private async void KeyEnabled_Toggled(object sender, RoutedEventArgs e)
    {
        if (_vm is null || sender is not ToggleSwitch toggle || toggle.Tag is not string id) return;
        var key = _vm.ApiKeys.FirstOrDefault(k => k.Id == id);
        if (key is null || key.Enabled == toggle.IsOn) return;
        _vm.SetApiKeyEnabled(id, toggle.IsOn);
        await _vm.RestartIfRunningAsync();
        ShowStatus("已更新密钥状态", _vm.IsRunning ? "已重启网关并生效" : "下次启动网关时生效");
    }

    private void CopyKey_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null || (sender as FrameworkElement)?.Tag is not string key) return;
        var package = new DataPackage();
        package.SetText(key);
        Clipboard.SetContent(package);
        ShowStatus("已复制密钥", "完整密钥已写入剪贴板，请妥善保管。");
    }

    private async void DeleteKey_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null || (sender as FrameworkElement)?.Tag is not string id) return;
        _vm.RemoveApiKey(id);
        await _vm.RestartIfRunningAsync();
        ShowStatus("已删除密钥", _vm.IsRunning ? "已重启网关并生效" : "下次启动网关时生效");
    }
}
