using System.Text.Json.Serialization;

namespace NuggetySettings.Models;

public sealed class SettingsState
{
    [JsonPropertyName("tab")]
    public string Tab { get; set; } = "general";

    [JsonPropertyName("isLight")]
    public bool IsLight { get; set; }

    [JsonPropertyName("version")]
    public string Version { get; set; } = string.Empty;

    [JsonPropertyName("showLyrics")]
    public bool ShowLyrics { get; set; } = true;

    [JsonPropertyName("showControls")]
    public bool ShowControls { get; set; } = true;

    [JsonPropertyName("showVisualizer")]
    public bool ShowVisualizer { get; set; }

    [JsonPropertyName("showCover")]
    public bool ShowCover { get; set; } = true;

    [JsonPropertyName("showProgressBar")]
    public bool ShowProgressBar { get; set; }

    [JsonPropertyName("reducedMotion")]
    public bool ReducedMotion { get; set; }

    [JsonPropertyName("backgroundOpacity")]
    public int BackgroundOpacity { get; set; }

    [JsonPropertyName("accentSource")]
    public string AccentSource { get; set; } = "cover";

    [JsonPropertyName("accentColor")]
    public string AccentColor { get; set; } = "#0078D7";

    [JsonPropertyName("accentHex")]
    public string? AccentHex { get; set; }

    [JsonPropertyName("position")]
    public string Position { get; set; } = "left";

    [JsonPropertyName("taskbarTarget")]
    public string TaskbarTarget { get; set; } = "primary";

    [JsonPropertyName("compactTaskbar")]
    public string CompactTaskbar { get; set; } = "auto";

    [JsonPropertyName("compactSingleLine")]
    public bool CompactSingleLine { get; set; }

    [JsonPropertyName("hideFullscreen")]
    public bool HideFullscreen { get; set; } = true;

    [JsonPropertyName("taskbarStatus")]
    public TaskbarStatusState TaskbarStatus { get; set; } = new();

    [JsonPropertyName("taskbarStatusText")]
    public string TaskbarStatusText { get; set; } = string.Empty;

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

public sealed class TaskbarStatusState
{
    [JsonPropertyName("trayHeightDip")]
    public int TrayHeightDip { get; set; }

    [JsonPropertyName("smallDetected")]
    public bool SmallDetected { get; set; }

    [JsonPropertyName("compactActive")]
    public bool CompactActive { get; set; }

    [JsonPropertyName("widgetCount")]
    public int WidgetCount { get; set; }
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

    [JsonPropertyName("releaseNotes")]
    public string? ReleaseNotes { get; set; }

    [JsonPropertyName("htmlUrl")]
    public string? HtmlUrl { get; set; }
}
