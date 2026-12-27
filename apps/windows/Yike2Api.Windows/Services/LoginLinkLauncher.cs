using System.Diagnostics;
using Windows.ApplicationModel.DataTransfer;

namespace Yike2Api.Windows.Services;

public static class LoginLinkLauncher
{
    public static string Open(string url)
    {
        var wechat = FindWeChatExe();
        if (wechat is not null)
        {
            Process.Start(new ProcessStartInfo(wechat, $"\"{url}\"") { UseShellExecute = true });
            return "wechat";
        }
        Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
        return "browser";
    }

    public static string? FindWeChatExe()
    {
        var pf = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
        var pf86 = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86);
        string?[] candidates =
        {
            Path.Combine(pf, "Tencent", "WeChat", "WeChat.exe"),
            Path.Combine(pf86, "Tencent", "WeChat", "WeChat.exe"),
            Path.Combine(pf, "Tencent", "Weixin", "Weixin.exe"),
            Path.Combine(pf86, "Tencent", "Weixin", "Weixin.exe"),
        };
        return candidates.FirstOrDefault(path => !string.IsNullOrEmpty(path) && File.Exists(path));
    }

    public static void CopyText(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
    }
}
