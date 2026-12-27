using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace Yike2Api.Windows;

public sealed partial class OverviewPage : Page
{
    private MainViewModel? _vm;

    public OverviewPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        _vm = e.Parameter as MainViewModel;
        DataContext = _vm;
    }

    private async void StartButton_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is not null) await _vm.StartCoreAsync();
    }

    private async void StopButton_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is not null) await _vm.StopCoreAsync();
    }

    private void CopyApi_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        var package = new DataPackage();
        package.SetText(_vm.ApiUrl);
        Clipboard.SetContent(package);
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
}
