using System.Diagnostics;
using System.Net.Http;

namespace Yike2Api.Windows.Services;

public sealed class CoreProcess
{
    private readonly object _logLock = new();
    private Process? _process;
    private bool _owned;

    public string AppDataDir { get; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "yike2api");

    public string DataDir => Path.Combine(AppDataDir, "data");
    public string LogPath => Path.Combine(AppDataDir, "core.log");
    public string ExePath => Path.Combine(AppContext.BaseDirectory, "core", "yike2api.exe");
    public int Port { get; set; } = 8789;
    public string BaseUrl => $"http://127.0.0.1:{Port}";
    public bool Owned => _owned;
    public bool HasExited => _process is null || _process.HasExited;

    public async Task<bool> IsHealthyAsync(CancellationToken ct = default)
    {
        try
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromSeconds(1.5) };
            using var response = await http.GetAsync(BaseUrl + "/health", ct);
            return response.IsSuccessStatusCode;
        }
        catch
        {
            return false;
        }
    }

    public async Task StartAsync(CancellationToken ct = default)
    {
        if (await IsHealthyAsync(ct))
        {
            _owned = false;
            return;
        }
        if (!File.Exists(ExePath))
        {
            throw new FileNotFoundException("找不到核心程序 yike2api.exe", ExePath);
        }
        Directory.CreateDirectory(AppDataDir);
        Directory.CreateDirectory(DataDir);
        var info = new ProcessStartInfo
        {
            FileName = ExePath,
            Arguments = "serve",
            WorkingDirectory = Path.GetDirectoryName(ExePath) ?? AppContext.BaseDirectory,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };
        info.Environment["YIKE_DATA_DIR"] = DataDir;
        info.Environment["PORT"] = Port.ToString();
        info.Environment["HOST"] = "127.0.0.1";
        var process = new Process { StartInfo = info, EnableRaisingEvents = true };
        process.OutputDataReceived += (_, e) => AppendLog(e.Data);
        process.ErrorDataReceived += (_, e) => AppendLog(e.Data);
        process.Exited += (_, _) => AppendLog("[core] 进程已退出");
        process.Start();
        process.BeginOutputReadLine();
        process.BeginErrorReadLine();
        _process = process;
        _owned = true;
        AppendLog($"[ui] 核心已启动 pid={process.Id} port={Port}");
        for (var i = 0; i < 25; i++)
        {
            ct.ThrowIfCancellationRequested();
            await Task.Delay(200, ct);
            if (process.HasExited)
            {
                throw new InvalidOperationException("核心进程启动后立即退出，请查看日志");
            }
            if (await IsHealthyAsync(ct))
            {
                return;
            }
        }
        throw new TimeoutException("等待核心 /health 超时");
    }

    public async Task StopAsync()
    {
        if (_process is not null && !_process.HasExited)
        {
            try
            {
                _process.Kill(entireProcessTree: true);
                await _process.WaitForExitAsync();
            }
            catch
            {
                // already gone
            }
        }
        _process = null;
        _owned = false;
        AppendLog("[ui] 核心已停止");
    }

    public string ReadLogTail(int lines = 80)
    {
        try
        {
            if (!File.Exists(LogPath))
            {
                return "";
            }
            using var stream = new FileStream(LogPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            using var reader = new StreamReader(stream);
            var all = reader.ReadToEnd();
            var split = all.Split('\n', StringSplitOptions.RemoveEmptyEntries);
            return string.Join(Environment.NewLine, split.TakeLast(lines));
        }
        catch
        {
            return "";
        }
    }

    private void AppendLog(string? line)
    {
        if (string.IsNullOrWhiteSpace(line))
        {
            return;
        }
        try
        {
            lock (_logLock)
            {
                File.AppendAllText(LogPath, $"{DateTime.Now:HH:mm:ss} {line}{Environment.NewLine}");
            }
        }
        catch
        {
            // logging must never crash the app
        }
    }
}
