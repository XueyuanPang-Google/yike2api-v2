using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Animation;
using Windows.Graphics;
using Windows.UI;

namespace Yike2Api.Windows;

public sealed partial class MainWindow : Window
{
    private readonly MainViewModel _vm = new();
    private readonly DispatcherTimer _timer = new();
    private bool _searching;

    public MainWindow()
    {
        InitializeComponent();
        Title = "yike2api";
        ConfigureSettingsItem();
        try
        {
            // The CI runner's desktop is 1024x768, so the smoke test asks for a window that fits on screen.
            var smoke = Environment.GetEnvironmentVariable("YIKE2API_SMOKE") == "1";
            AppWindow.Resize(smoke ? new SizeInt32(1000, 700) : new SizeInt32(1280, 840));
            ExtendsContentIntoTitleBar = true;
            SetTitleBar(titleBar);
            AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Tall;
            var iconPath = Path.Combine(AppContext.BaseDirectory, "Assets", "logo.ico");
            if (File.Exists(iconPath)) AppWindow.SetIcon(iconPath);
        }
        catch
        {
        }
        _vm.PropertyChanged += (_, args) =>
        {
            if (args.PropertyName == nameof(MainViewModel.Theme)) ApplyTheme();
            else if (args.PropertyName == nameof(MainViewModel.NavigationStyle)) ApplyNavigationStyle();
        };
        _vm.NavigateRequested += tag => DispatcherQueue.TryEnqueue(() => NavigateToTag(tag));
        ApplyTheme();
        ApplyNavigationStyle();
        NavigationViewControl.SelectedItem = NavigationViewControl.MenuItems[0];
        _timer.Interval = TimeSpan.FromSeconds(2);
        _timer.Tick += async (_, _) => await _vm.RefreshAsync();
        _timer.Start();
        Closed += (_, _) => _timer.Stop();
    }

    private void RootGrid_Loaded(object sender, RoutedEventArgs e)
    {
        ApplyCaptionButtonColors();
    }

    private void ApplyTheme()
    {
        RootGrid.RequestedTheme = _vm.Theme switch
        {
            "Light" => ElementTheme.Light,
            "Dark" => ElementTheme.Dark,
            _ => ElementTheme.Default,
        };
        DispatcherQueue.TryEnqueue(ApplyCaptionButtonColors);
    }

    private void ApplyCaptionButtonColors()
    {
        try
        {
            var bar = AppWindow.TitleBar;
            var dark = RootGrid.ActualTheme == ElementTheme.Dark;
            var foreground = dark ? Colors.White : Colors.Black;
            var hover = dark ? Color.FromArgb(0x18, 255, 255, 255) : Color.FromArgb(0x18, 0, 0, 0);
            var pressed = dark ? Color.FromArgb(0x28, 255, 255, 255) : Color.FromArgb(0x28, 0, 0, 0);
            bar.ButtonForegroundColor = foreground;
            bar.ButtonHoverForegroundColor = foreground;
            bar.ButtonPressedForegroundColor = foreground;
            bar.ButtonBackgroundColor = Colors.Transparent;
            bar.ButtonHoverBackgroundColor = hover;
            bar.ButtonPressedBackgroundColor = pressed;
            bar.ButtonInactiveForegroundColor = dark ? Color.FromArgb(0x80, 255, 255, 255) : Color.FromArgb(0x80, 0, 0, 0);
            bar.ButtonInactiveBackgroundColor = Colors.Transparent;
        }
        catch
        {
        }
    }

    private void ApplyNavigationStyle()
    {
        NavigationViewControl.PaneDisplayMode = _vm.NavigationStyle == "Top"
            ? NavigationViewPaneDisplayMode.Top
            : NavigationViewPaneDisplayMode.Auto;
        titleBar.IsPaneToggleButtonVisible = NavigationViewControl.PaneDisplayMode != NavigationViewPaneDisplayMode.Top;
    }

    private void OnPaneDisplayModeChanged(NavigationView sender, NavigationViewDisplayModeChangedEventArgs args)
    {
        titleBar.IsPaneToggleButtonVisible = sender.PaneDisplayMode != NavigationViewPaneDisplayMode.Top;
    }

    private void ConfigureSettingsItem()
    {
        if (NavigationViewControl.SettingsItem is NavigationViewItem item)
        {
            item.Content = "设置";
            AutomationProperties.SetName(item, "设置");
            item.Icon = new FontIcon { Glyph = "\uE713" };
            AutomationProperties.SetAutomationId(item, "NavSettings");
        }
    }

    private void OnNavigationViewControlLoaded(object sender, RoutedEventArgs e)
    {
        ConfigureSettingsItem();
    }

    private void OnNavigationViewSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        string tag;
        if (args.IsSettingsSelected) tag = "settings";
        else if (args.SelectedItemContainer?.Tag is string itemTag) tag = itemTag;
        else return;

        if (tag == "models" && !_searching) _vm.SetModelFilter("");
        Navigate(tag);
    }

    private void Navigate(string tag)
    {
        Type? pageType = tag switch
        {
            "overview" => typeof(OverviewPage),
            "accounts" => typeof(AccountsPage),
            "models" => typeof(ModelsPage),
            "keys" => typeof(KeysPage),
            "about" => typeof(AboutPage),
            "settings" => typeof(SettingsPage),
            _ => null,
        };
        if (pageType is null || rootFrame.CurrentSourcePageType == pageType) return;
        rootFrame.Navigate(pageType, _vm, new EntranceNavigationTransitionInfo());
    }

    private void NavigateToTag(string tag)
    {
        if (tag == "settings")
        {
            _searching = true;
            NavigationViewControl.SelectedItem = NavigationViewControl.SettingsItem;
            _searching = false;
            Navigate("settings");
            return;
        }
        SelectNavigationItem(tag);
        Navigate(tag);
    }

    private void SelectNavigationItem(string tag)
    {
        foreach (var item in NavigationViewControl.MenuItems)
        {
            if (item is NavigationViewItem nvi && nvi.Tag as string == tag)
            {
                _searching = true;
                NavigationViewControl.SelectedItem = nvi;
                _searching = false;
                return;
            }
        }
    }

    private void OnSearchQuerySubmitted(AutoSuggestBox sender, AutoSuggestBoxQuerySubmittedEventArgs args)
    {
        var query = args.QueryText.Trim();
        if (query.Length == 0) return;
        _vm.SetModelFilter(query);
        SelectNavigationItem("models");
    }

    private void CtrlF_Invoked(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        controlsSearchBox.Focus(FocusState.Programmatic);
        args.Handled = true;
    }

    private void TitleBar_PaneToggleRequested(TitleBar sender, object args)
    {
        NavigationViewControl.IsPaneOpen = !NavigationViewControl.IsPaneOpen;
    }

    private void TitleBar_BackRequested(TitleBar sender, object args)
    {
        if (rootFrame.CanGoBack) rootFrame.GoBack();
    }
}
