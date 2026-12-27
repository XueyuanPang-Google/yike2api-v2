using System.Diagnostics;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace Yike2Api.Windows;

public sealed partial class OverviewPage : Page
{
    private readonly DispatcherTimer _copiedTimer = new() { Interval = TimeSpan.FromSeconds(2.5) };
    private MainViewModel? _vm;

    public OverviewPage()
    {
        InitializeComponent();
        _copiedTimer.Tick += (_, _) =>
        {
            _copiedTimer.Stop();
            CopiedBar.IsOpen = false;
        };
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        _vm = e.Parameter as MainViewModel;
        DataContext = _vm;
        LoginDialog.DataContext = _vm;
    }

    private void StartStop_Click(object sender, RoutedEventArgs e)
    {
        _ = ToggleGatewayAsync();
    }

    private async Task ToggleGatewayAsync()
    {
        if (_vm is null) return;
        if (_vm.IsRunning) await _vm.StopCoreAsync();
        else await _vm.StartCoreAsync();
    }

    private void CopyApi_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        CopyText(_vm.ApiUrl);
        ShowCopied("已复制 API 地址", _vm.ApiUrl);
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

    private async void LoginButton_Click(object sender, RoutedEventArgs e)
    {
        LoginDialog.XamlRoot = XamlRoot;
        await LoginDialog.ShowAsync();
        if (_vm is not null) await _vm.CancelLoginAsync();
    }

    private async void LoginStart_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is not null) await _vm.StartLoginAsync();
    }

    private void FilterBar_SelectionChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (AccountsPanel is null || ModelsPanel is null) return;
        var showModels = ReferenceEquals(sender.SelectedItem, ModelsTab);
        AccountsPanel.Visibility = showModels ? Visibility.Collapsed : Visibility.Visible;
        ModelsPanel.Visibility = showModels ? Visibility.Visible : Visibility.Collapsed;
    }

    private async void DeleteButton_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        if ((sender as FrameworkElement)?.Tag is string id) await _vm.DeleteAccountAsync(id);
    }

    private void ModelsGrid_ItemClick(object sender, ItemClickEventArgs e)
    {
        if (e.ClickedItem is not ModelView model) return;
        CopyText(model.Id);
        ShowCopied("已复制模型 ID", model.Id);
    }

    private static void CopyText(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
    }

    private void ShowCopied(string title, string message)
    {
        CopiedBar.Title = title;
        CopiedBar.Message = message;
        CopiedBar.IsOpen = true;
        _copiedTimer.Stop();
        _copiedTimer.Start();
    }
}
