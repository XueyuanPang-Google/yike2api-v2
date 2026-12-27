using Microsoft.UI.Xaml;

namespace Yike2Api.Windows;

public partial class App : Application
{
    public static Window? MainWindow { get; private set; }

    public App()
    {
        InitializeComponent();
        UnhandledException += (_, e) => LogError("UnhandledException", e.Exception, e.Message);
        AppDomain.CurrentDomain.UnhandledException += (_, e) => LogError("AppDomain.UnhandledException", e.ExceptionObject as Exception, "");
        TaskScheduler.UnobservedTaskException += (_, e) => LogError("UnobservedTaskException", e.Exception, "");
    }

    private static void LogError(string source, Exception? ex, string message)
    {
        try
        {
            var dir = Environment.GetEnvironmentVariable("YIKE2API_LOG_DIR");
            if (string.IsNullOrEmpty(dir)) dir = AppContext.BaseDirectory;
            Directory.CreateDirectory(dir);
            File.AppendAllText(Path.Combine(dir, "app-error.log"), $"[{DateTime.Now:O}] {source}: {message}\n{ex}\n\n");
        }
        catch
        {
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        try
        {
            MainWindow = new MainWindow();
            MainWindow.Activate();
        }
        catch (Exception ex)
        {
            LogError("OnLaunched", ex, ex.Message);
            throw;
        }
    }
}
