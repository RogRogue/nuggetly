using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using NuggetySettings.Models;

namespace NuggetySettings.Pages;

public partial class AboutPage : Page
{
    private const string RepoUrl = "https://github.com/raizelkisuke/nuggety";
    private const string IssuesUrl = "https://github.com/raizelkisuke/nuggety/issues";
    private string _updateAction = "checkForUpdates";
    private string? _releaseHtmlUrl;

    public AboutPage()
    {
        InitializeComponent();
        Loaded += (_, _) =>
        {
            App.Store.StateUpdated += ApplyState;
            ApplyState(App.Store.Current);
        };
        Unloaded += (_, _) => App.Store.StateUpdated -= ApplyState;
    }

    private void ApplyState(SettingsState state)
    {
        var isTr = state.Language == "tr" || state.S("nav_general", "General") == "Genel";

        state.SetText(
            (PageTitle, "nav_about", "About"),
            (AboutSubtitle, "about_subtitle", "Lightweight Windows 11 taskbar media widget"),
            (UpdatesHeader, "section_updates", "Updates"),
            (ReleaseNotesHeader, "update_release_notes", "Release notes"),
            (OpenLogsTitle, "open_logs_title", "Open logs folder"),
            (OpenLogsDesc, "open_logs_desc", "View diagnostic log files for troubleshooting"));
        ViewReleaseBtn.Content = state.S("update_view_on_github", "View on GitHub");
        VersionBadge.Text = string.IsNullOrWhiteSpace(state.Version) ? string.Empty : $"v{state.Version}";

        if (state.TrackActive && !string.IsNullOrWhiteSpace(state.TrackTitle))
        {
            NowPlayingText.Text = string.IsNullOrWhiteSpace(state.TrackArtist)
                ? state.TrackTitle
                : $"{state.TrackTitle} · {state.TrackArtist}";
            NowPlayingRow.Visibility = Visibility.Visible;
        }
        else
        {
            NowPlayingRow.Visibility = Visibility.Collapsed;
        }

        LinksHeader.Text = isTr ? "Bağlantılar" : "Links";
        GitHubTitle.Text = isTr ? "GitHub Deposu" : "GitHub Repository";
        GitHubDesc.Text = isTr ? "Kaynak kod, sürümler ve değişiklik notları" : "Source code, releases, and changelog";
        IssueTitle.Text = isTr ? "Sorun Bildir" : "Report an Issue";
        IssueDesc.Text = isTr ? "GitHub üzerinden hata bildir veya öneri paylaş" : "Share a bug report or feature request on GitHub";

        ApplyUpdateState(state);
    }

    private void ApplyUpdateState(SettingsState state)
    {
        var upd = state.Update;
        var last = upd.LastChecked;
        UpdateProgress.Visibility = Visibility.Collapsed;
        ReleaseNotesCard.Visibility = Visibility.Collapsed;
        _releaseHtmlUrl = null;
        UpdateBtn.IsEnabled = true;
        _updateAction = "checkForUpdates";

        switch (upd.Kind)
        {
            case "checking":
                UpdateTitle.Text = state.S("update_title_checking", "Checking for updates...");
                UpdateDesc.Text = state.S("update_desc_checking", "Contacting GitHub Releases...");
                UpdateBtn.Content = state.S("update_btn_checking", "Checking...");
                UpdateBtn.IsEnabled = false;
                break;

            case "upToDate":
                UpdateTitle.Text = state.S("update_title_uptodate", "You are up to date");
                UpdateDesc.Text = string.IsNullOrWhiteSpace(last)
                    ? state.S("update_desc_uptodate", "Latest version is installed.")
                    : $"{state.S("update_desc_uptodate", "Latest version is installed.")} · {last}";
                UpdateBtn.Content = state.S("update_btn_check", "Check");
                break;

            case "available":
                UpdateTitle.Text = state.S("update_title_available", "Update available");
                UpdateDesc.Text = $"v{upd.Version} · {state.S("update_desc_available", "Ready to download and install.")}";
                UpdateBtn.Content = state.S("update_btn_install", "Install");
                _updateAction = "installUpdate";
                if (!string.IsNullOrWhiteSpace(upd.ReleaseNotes))
                {
                    ReleaseNotesText.Text = upd.ReleaseNotes;
                    _releaseHtmlUrl = string.IsNullOrWhiteSpace(upd.HtmlUrl) ? RepoUrl : upd.HtmlUrl;
                    ViewReleaseBtn.Visibility = Visibility.Visible;
                    ReleaseNotesCard.Visibility = Visibility.Visible;
                }
                break;

            case "downloading":
                UpdateTitle.Text = state.S("update_title_downloading", "Downloading update...");
                UpdateDesc.Text = $"v{upd.Version} · {upd.Percent}%";
                UpdateProgress.Value = Math.Clamp(upd.Percent, 0, 100);
                UpdateProgress.Visibility = Visibility.Visible;
                UpdateBtn.Content = $"{upd.Percent}%";
                UpdateBtn.IsEnabled = false;
                break;

            case "installing":
                UpdateTitle.Text = state.S("update_title_installing", "Installing update...");
                UpdateDesc.Text = state.S("update_desc_installing", "Restarting Nuggety...");
                UpdateBtn.Content = state.S("update_btn_install", "Install");
                UpdateBtn.IsEnabled = false;
                break;

            case "error":
                UpdateTitle.Text = state.S("update_title_error", "Update check failed");
                UpdateDesc.Text = upd.Message ?? state.S("toast_update_error", "Could not check for updates.");
                UpdateBtn.Content = state.S("update_btn_check", "Check");
                break;

            default:
                UpdateTitle.Text = state.S("update_title_idle", "Check for updates");
                UpdateDesc.Text = string.IsNullOrWhiteSpace(last)
                    ? state.S("update_desc_daily", "Checks automatically once a day.")
                    : $"{state.S("update_desc_daily", "Checks automatically once a day.")} · {last}";
                UpdateBtn.Content = state.S("update_btn_check", "Check");
                break;
        }
    }

    private void UpdateBtn_Click(object sender, RoutedEventArgs e)
    {
        App.Ipc.SendAction(new { type = _updateAction });
    }

    private void ViewReleaseBtn_Click(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrWhiteSpace(_releaseHtmlUrl))
        {
            OpenUrl(_releaseHtmlUrl);
        }
    }

    private void GitHubCard_Click(object sender, RoutedEventArgs e)
    {
        OpenUrl(RepoUrl);
    }

    private void IssueCard_Click(object sender, RoutedEventArgs e)
    {
        OpenUrl(IssuesUrl);
    }

    private void OpenLogsCard_Click(object sender, RoutedEventArgs e)
    {
        App.Ipc.SendAction(new { type = "openLogsFolder" });
    }

    private static void OpenUrl(string url)
    {
        try
        {
            Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
        }
        catch
        {
            // Ignore shell launch errors gracefully.
        }
    }
}
