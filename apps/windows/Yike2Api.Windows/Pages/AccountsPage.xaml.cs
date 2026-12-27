using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;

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
    }

    private async void DeleteButton_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        if ((sender as FrameworkElement)?.Tag is string id)
        {
            await _vm.DeleteAccountAsync(id);
        }
    }
}
