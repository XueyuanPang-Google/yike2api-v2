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
        _loading = false;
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
