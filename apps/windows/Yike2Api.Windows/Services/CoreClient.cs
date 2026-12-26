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
        response.EnsureSuccessStatusCode();
        return await response.Content.ReadFromJsonAsync<T>(JsonOptions, ct);
    }

    private async Task<T?> PostAsync<T>(string path, object? body = null, CancellationToken ct = default)
    {
        var json = body is null ? "{}" : JsonSerializer.Serialize(body);
        using var content = new StringContent(json, Encoding.UTF8, "application/json");
        using var response = await _http.PostAsync(path, content, ct);
        response.EnsureSuccessStatusCode();
        return await response.Content.ReadFromJsonAsync<T>(JsonOptions, ct);
    }

    public Task<StatusResponse?> GetStatusAsync(CancellationToken ct = default) =>
        GetAsync<StatusResponse>("/health", ct);

    public Task<AccountsResponse?> GetAccountsAsync(CancellationToken ct = default) =>
        GetAsync<AccountsResponse>("/api/accounts", ct);

    public async Task<List<ModelView>> GetModelsAsync(CancellationToken ct = default)
    {
        var response = await GetAsync<ModelsResponse>("/api/models", ct);
        return response?.Data.Select(m => new ModelView { Id = m.Id }).ToList() ?? [];
    }

    public Task<LoginView?> StartLoginAsync(CancellationToken ct = default) =>
        PostAsync<LoginView>("/api/login", null, ct);

    public Task<LoginView?> GetLoginAsync(string id, CancellationToken ct = default) =>
        GetAsync<LoginView>($"/api/login/{Uri.EscapeDataString(id)}", ct);

    public async Task CancelLoginAsync(string id, CancellationToken ct = default)
    {
        using var response = await _http.DeleteAsync($"/api/login/{Uri.EscapeDataString(id)}", ct);
        response.EnsureSuccessStatusCode();
    }

    public async Task DeleteAccountAsync(string id, CancellationToken ct = default)
    {
        using var response = await _http.DeleteAsync($"/api/accounts/{Uri.EscapeDataString(id)}", ct);
        response.EnsureSuccessStatusCode();
    }

    public Task LogoutAsync(CancellationToken ct = default) =>
        PostAsync<JsonElement>("/api/logout", null, ct);

    public Task VerifyAsync(CancellationToken ct = default) =>
        PostAsync<JsonElement>("/api/verify", null, ct);
}
