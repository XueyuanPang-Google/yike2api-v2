using System.Net.Http;
using System.Net.Http.Json;
using System.Text;
using System.Text.Json;

namespace Yike2Api.Windows.Services;

public sealed class CoreClient
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNameCaseInsensitive = true,
    };

    private readonly HttpClient _http;

    public CoreClient(string baseUrl)
    {
        _http = new HttpClient { BaseAddress = new Uri(baseUrl), Timeout = TimeSpan.FromSeconds(30) };
    }

    public string BaseUrl => _http.BaseAddress?.ToString().TrimEnd('/') ?? "";

    private async Task<T?> GetAsync<T>(string path, CancellationToken ct = default)
    {
        using var response = await _http.GetAsync(path, ct);
        if (!response.IsSuccessStatusCode) throw new InvalidOperationException(await ReadErrorAsync(response, ct));
        return await response.Content.ReadFromJsonAsync<T>(JsonOptions, ct);
    }

    private async Task<T?> PostAsync<T>(string path, object? body = null, CancellationToken ct = default)
    {
        var json = body is null ? "{}" : JsonSerializer.Serialize(body);
        using var content = new StringContent(json, Encoding.UTF8, "application/json");
        using var response = await _http.PostAsync(path, content, ct);
        if (!response.IsSuccessStatusCode) throw new InvalidOperationException(await ReadErrorAsync(response, ct));
        return await response.Content.ReadFromJsonAsync<T>(JsonOptions, ct);
    }

    private static async Task<string> ReadErrorAsync(HttpResponseMessage response, CancellationToken ct)
    {
        var raw = await response.Content.ReadAsStringAsync(ct);
        if (!string.IsNullOrWhiteSpace(raw))
        {
            try
            {
                using var doc = JsonDocument.Parse(raw);
                var root = doc.RootElement;
                if (root.TryGetProperty("error", out var error))
                {
                    if (error.ValueKind == JsonValueKind.String) return error.GetString() ?? raw;
                    if (error.ValueKind == JsonValueKind.Object && error.TryGetProperty("message", out var em) && em.GetString() is string emText && !string.IsNullOrWhiteSpace(emText)) return emText;
                }
                if (root.TryGetProperty("message", out var msg) && msg.GetString() is string msgText && !string.IsNullOrWhiteSpace(msgText)) return msgText;
            }
            catch
            {
            }
            return raw.Length > 200 ? raw[..200] : raw;
        }
        return $"HTTP {(int)response.StatusCode}";
    }

    public Task<StatusResponse?> GetStatusAsync(CancellationToken ct = default) =>
        GetAsync<StatusResponse>("/health", ct);

    public async Task<List<ModelView>> GetModelsAsync(bool refresh = false, CancellationToken ct = default)
    {
        var path = refresh ? "/api/models?refresh=true" : "/api/models";
        var response = await GetAsync<ModelsResponse>(path, ct);
        return response?.Data.Select(m => new ModelView { Id = m.Id }).ToList() ?? [];
    }

    public Task<LoginView?> StartLoginAsync(CancellationToken ct = default) =>
        PostAsync<LoginView>("/api/login", null, ct);

    public Task<LoginView?> GetLoginAsync(string id, CancellationToken ct = default) =>
        GetAsync<LoginView>($"/api/login/{Uri.EscapeDataString(id)}", ct);

    public async Task CancelLoginAsync(string id, CancellationToken ct = default)
    {
        using var response = await _http.DeleteAsync($"/api/login/{Uri.EscapeDataString(id)}", ct);
    }

    public async Task DeleteAccountAsync(string id, CancellationToken ct = default)
    {
        using var response = await _http.DeleteAsync($"/api/accounts/{Uri.EscapeDataString(id)}", ct);
        if (!response.IsSuccessStatusCode) throw new InvalidOperationException(await ReadErrorAsync(response, ct));
    }

    public async Task<string> ImportTokenAsync(string token, CancellationToken ct = default)
    {
        using var content = new StringContent(JsonSerializer.Serialize(new { token }), Encoding.UTF8, "application/json");
        using var response = await _http.PostAsync("/api/token", content, ct);
        if (!response.IsSuccessStatusCode) throw new InvalidOperationException(await ReadErrorAsync(response, ct));
        return "账号已导入";
    }

    public Task<JsonElement> LogoutAsync(CancellationToken ct = default) =>
        PostAsync<JsonElement>("/api/logout", null, ct);

    public Task<JsonElement> VerifyAsync(CancellationToken ct = default) =>
        PostAsync<JsonElement>("/api/verify", null, ct);
}
