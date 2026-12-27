using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Graphics;

namespace Yike2Api.Windows;

public sealed partial class MainWindow : Window
{
    private readonly MainViewModel _vm = new();
    private readonly DispatcherTimer _timer = new();

    public MainWindow()
    {
        InitializeComponent();
        Title = "yike2api";
        try
        {
            AppWindow.Resize(new SizeInt32(1200, 800));
            SystemBackdrop = new MicaBackdrop();
        }
        catch
        {
        }
        _vm.PropertyChanged += (_, args) =>
        {
            if (args.PropertyName == nameof(MainViewModel.Theme)) ApplyTheme();
        };
        ApplyTheme();
        NavView.SelectedItem = NavView.MenuItems[0];
        _timer.Interval = TimeSpan.FromSeconds(2);
        _timer.Tick += async (_, _) => await _vm.RefreshAsync();
        _timer.Start();
        Closed += (_, _) => _timer.Stop();
    }

    private void ApplyTheme()
    {
        RootGrid.RequestedTheme = _vm.Theme switch
        {
            "Light" => ElementTheme.Light,
            "Dark" => ElementTheme.Dark,
            _ => ElementTheme.Default,
        };
    }

    private void NavView_SelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.SelectedItem is not NavigationViewItem item) return;
        switch (item.Tag as string)
        {
            case "overview": ContentFrame.Navigate(typeof(OverviewPage), _vm); break;
            case "accounts": ContentFrame.Navigate(typeof(AccountsPage), _vm); break;
            case "models": ContentFrame.Navigate(typeof(ModelsPage), _vm); break;
            case "settings": ContentFrame.Navigate(typeof(SettingsPage), _vm); break;
        }
    }
}
