using System.ComponentModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Windows.ApplicationModel.DataTransfer;

namespace Yike2Api.Windows;

public sealed partial class ModelsPage : Page
{
    private readonly DispatcherTimer _copiedTimer = new() { Interval = TimeSpan.FromSeconds(2.5) };
    private MainViewModel? _vm;
    private bool _loading;

    public ModelsPage()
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
        if (_vm is not null) _vm.PropertyChanged += Vm_PropertyChanged;
        _loading = true;
        ModelSearchBox.Text = _vm?.ModelFilter ?? "";
        _loading = false;
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        if (_vm is not null) _vm.PropertyChanged -= Vm_PropertyChanged;
        base.OnNavigatedFrom(e);
    }

    private void Vm_PropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName != nameof(MainViewModel.ModelFilter) || _loading || ModelSearchBox is null) return;
        var text = _vm?.ModelFilter ?? "";
        if (ModelSearchBox.Text == text) return;
        _loading = true;
        ModelSearchBox.Text = text;
        _loading = false;
    }

    private void ModelSearchBox_TextChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args)
    {
        if (_loading) return;
        _vm?.SetModelFilter(sender.Text);
    }

    private async void SyncModels_Click(object sender, RoutedEventArgs e)
    {
        if (_vm is null) return;
        SyncModelsButton.IsEnabled = false;
        SyncBar.IsOpen = true;
        SyncBar.Title = "正在同步模型…";
        SyncBar.Message = "正在向希沃上游刷新模型列表，请稍候。";
        try
        {
            var message = await _vm.SyncModelsAsync(true);
            SyncBar.Title = "模型同步";
            SyncBar.Message = message;
        }
        finally
        {
            SyncModelsButton.IsEnabled = _vm.IsRunning;
        }
    }

    private void ModelsGrid_ItemClick(object sender, ItemClickEventArgs e)
    {
        if (e.ClickedItem is not ModelView model) return;
        var package = new DataPackage();
        package.SetText(model.Id);
        Clipboard.SetContent(package);
        CopiedBar.Message = model.Id;
        CopiedBar.IsOpen = true;
        _copiedTimer.Stop();
        _copiedTimer.Start();
    }
}
