using System.Text.Json.Serialization;

namespace Yike2Api.Windows;

public sealed class AccountView
{
    public string Id { get; init; } = "";
    public string Title { get; init; } = "";
    public string Subtitle { get; init; } = "";
    public string Status { get; init; } = "";
    public string Initial => string.IsNullOrEmpty(Title) ? "?" : Title[..1].ToUpperInvariant();
    public string StatusLabel => Status switch
    {
        "ok" => "正常",
        "limited" => "限流",
        "invalid" => "已失效",
        "disabled" => "已停用",
        _ => string.IsNullOrEmpty(Status) ? "未知" : Status,
    };
    public string CardSubtitle => $"{StatusLabel} · {Subtitle}";
}

public sealed class ModelView
{
    public string Id { get; init; } = "";
    public string Title => string.IsNullOrEmpty(Id) ? "" : Id;
}

public sealed class ApiKeyView
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string Key { get; set; } = "";
    public bool Enabled { get; set; } = true;

    [JsonIgnore]
    public string MaskedKey => string.IsNullOrEmpty(Key) ? "" : Key.Length <= 14 ? Key : $"{Key[..10]}…{Key[^4..]}";

    [JsonIgnore]
    public string StatusLabel => Enabled ? "已启用" : "已停用";
}

public sealed class KeysFile
{
    public bool Enabled { get; set; } = true;
    public List<ApiKeyView> Keys { get; set; } = [];
}

public sealed class AccountDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("uid")] public string Uid { get; set; } = "";
    [JsonPropertyName("nickName")] public string NickName { get; set; } = "";
    [JsonPropertyName("unitName")] public string UnitName { get; set; } = "";
    [JsonPropertyName("status")] public string Status { get; set; } = "";
    [JsonPropertyName("enabled")] public bool Enabled { get; set; }
    [JsonPropertyName("tokenTail")] public string TokenTail { get; set; } = "";
}

public sealed class AccountsResponse
{
    [JsonPropertyName("accounts")] public List<AccountDto> Accounts { get; set; } = [];
}

public sealed class StatusResponse
{
    [JsonPropertyName("status")] public string Status { get; set; } = "";
    [JsonPropertyName("loggedIn")] public bool LoggedIn { get; set; }
    [JsonPropertyName("accountCount")] public int AccountCount { get; set; }
    [JsonPropertyName("version")] public string Version { get; set; } = "";
    [JsonPropertyName("baseUrl")] public string BaseUrl { get; set; } = "";
    [JsonPropertyName("upstream")] public string Upstream { get; set; } = "";
    [JsonPropertyName("apiKeyConfigured")] public bool ApiKeyConfigured { get; set; }
    [JsonPropertyName("accounts")] public List<AccountDto> Accounts { get; set; } = [];
}

public sealed class LoginView
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("status")] public string Status { get; set; } = "";
    [JsonPropertyName("message")] public string Message { get; set; } = "";
    [JsonPropertyName("qrData")] public string QrData { get; set; } = "";
    [JsonPropertyName("qrDataUrl")] public string QrDataUrl { get; set; } = "";
    [JsonPropertyName("expiresAt")] public long ExpiresAt { get; set; }
    [JsonPropertyName("error")] public string Error { get; set; } = "";
}

public sealed class ModelsResponse
{
    [JsonPropertyName("data")] public List<ModelDto> Data { get; set; } = [];
}

public sealed class ModelDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("owned_by")] public string OwnedBy { get; set; } = "";
}
