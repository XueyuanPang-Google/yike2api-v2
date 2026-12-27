using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;

namespace Yike2Api.Windows;

public sealed partial class AboutPage : Page
{
    public AboutPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        DataContext = e.Parameter as MainViewModel;
    }

    private async void OpenPrivacy_Click(object sender, RoutedEventArgs e)
    {
        PrivacyDialog.XamlRoot = XamlRoot;
        await PrivacyDialog.ShowAsync();
    }
}
