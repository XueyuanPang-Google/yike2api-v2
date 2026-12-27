using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;

namespace Yike2Api.Windows;

public sealed partial class ModelsPage : Page
{
    private MainViewModel? _vm;

    public ModelsPage()
    {
        InitializeComponent();
    }

    protected override void OnNavigatedTo(NavigationEventArgs e)
    {
        _vm = e.Parameter as MainViewModel;
        DataContext = _vm;
    }

    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        _vm?.SetModelFilter(SearchBox.Text);
    }
}
