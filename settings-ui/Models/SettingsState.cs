using System.Text.Json.Serialization;

namespace NuggetlySettings.Models;

public sealed class SettingsState
{
    [JsonPropertyName("tab")]
    public string Tab { get; set; } = "general";

    [JsonPropertyName("isLight")]
    public bool IsLight { get; set; }

    [JsonPropertyName("version")]
    public string Version { get; set; } = "1.2.0";

    [JsonPropertyName("showLyrics")]
    public bool ShowLyrics { get; set; } = true;

    [JsonPropertyName("showControls")]
    public bool ShowControls { get; set; } = true;

    [JsonPropertyName("position")]
    public string Position { get; set; } = "left";

    [JsonPropertyName("language")]
    public string Language { get; set; } = "auto";

    [JsonPropertyName("startup")]
    public bool Startup { get; set; }

    [JsonPropertyName("filterEnabled")]
    public bool FilterEnabled { get; set; }

    [JsonPropertyName("filterMode")]
    public string FilterMode { get; set; } = "whitelist";

    [JsonPropertyName("discoveredApps")]
    public List<AppItem> DiscoveredApps { get; set; } = [];

    [JsonPropertyName("allowedApps")]
    public List<AppItem> AllowedApps { get; set; } = [];

    [JsonPropertyName("blockedApps")]
    public List<AppItem> BlockedApps { get; set; } = [];

    [JsonPropertyName("trackTitle")]
    public string TrackTitle { get; set; } = string.Empty;

    [JsonPropertyName("trackArtist")]
    public string TrackArtist { get; set; } = string.Empty;

    [JsonPropertyName("trackActive")]
    public bool TrackActive { get; set; }

    [JsonPropertyName("update")]
    public UpdateState Update { get; set; } = new();

    [JsonPropertyName("toast")]
    public string? Toast { get; set; }

    [JsonPropertyName("strings")]
    public Dictionary<string, string> Strings { get; set; } = new();

    public string S(string key, string fallback = "")
    {
        return Strings.TryGetValue(key, out var val) && !string.IsNullOrEmpty(val) ? val : fallback;
    }
}

public sealed class AppItem
{
    [JsonPropertyName("token")]
    public string Token { get; set; } = string.Empty;

    [JsonPropertyName("label")]
    public string Label { get; set; } = string.Empty;
}

public sealed class UpdateState
{
    [JsonPropertyName("kind")]
    public string Kind { get; set; } = "idle";

    [JsonPropertyName("lastChecked")]
    public string? LastChecked { get; set; }

    [JsonPropertyName("version")]
    public string? Version { get; set; }

    [JsonPropertyName("percent")]
    public int Percent { get; set; }

    [JsonPropertyName("message")]
    public string? Message { get; set; }
}
