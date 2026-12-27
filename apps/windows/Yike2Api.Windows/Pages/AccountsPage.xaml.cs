using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Yike2Api.Windows.Services;

namespace Yike2Api.Windows;

public sealed partial class AccountsPage : Page
{
    private MainViewModel? _vm;

    public AccountsPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        _vm = e.Parameter as MainViewModel;
        DataContext = _vm;
        LoginDialog.DataContext = _vm;
        ImportDialog.DataContext = _vm;
    }

    private void ShowStatus(string title, string message)
    {
        AccountsStatusBar.Title = title;
        AccountsStatusBar.Message = message;
        AccountsStatusBar.IsOpen = true;
    }

    private async void DeleteButton_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        if ((sender as FrameworkElement)?.Tag is string id) await _vm.DeleteAccountAsync(id);
    }

    private async void OpenLoginButton_Click(object sender, RoutedEventArgs e)
    {
        LoginDialog.XamlRoot = XamlRoot;
        await LoginDialog.ShowAsync();
        if (_vm is not null) await _vm.CancelLoginAsync();
    }

    private async void LoginStart_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is not null) await _vm.StartLoginAsync();
    }

    private void CopyLoginLink_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null || !_vm.HasLoginUrl) return;
        LoginLinkLauncher.CopyText(_vm.LoginUrl);
    }

    private void OpenWeChat_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null || !_vm.HasLoginUrl) return;
        try { LoginLinkLauncher.Open(_vm.LoginUrl); } catch { }
    }

    private async void OpenImportButton_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        _vm.ClearImportMessage();
        ImportTokenBox.Text = "";
        ImportDialog.XamlRoot = XamlRoot;
        await ImportDialog.ShowAsync();
    }

    private async void ImportDialog_PrimaryButtonClick(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        if (_vm is null) return;
        var ok = await _vm.ImportTokenAsync(ImportTokenBox.Text);
        if (!ok) ShowStatus("导入未完成", _vm.ImportMessage);
        else ShowStatus("账号已导入", _vm.ImportMessage);
    }
}
