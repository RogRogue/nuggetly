using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using NuggetlySettings.Models;
using Wpf.Ui.Controls;

namespace NuggetlySettings.Pages;

public partial class MediaPage : Page
{
    private bool _localGuard;

    public MediaPage()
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
        _localGuard = true;
        try
        {
            PageTitle.Text = state.S("nav_media", "Media Sources");
            EnableFilterTitle.Text = state.S("enable_filtering", "Enable app filtering");
            EnableFilterDesc.Text = state.S("enable_filtering_desc", "Control which media apps Nuggetly tracks.");
            FilterModeTitle.Text = state.S("filter_mode", "Filter mode");
            FilterModeDesc.Text = state.S("filter_mode_desc", "Allow only selected apps or block selected apps.");
            ModeWhitelistItem.Content = state.S("whitelist_label", "Whitelist");
            ModeBlacklistItem.Content = state.S("blacklist_label", "Blacklist");

            FilterToggle.IsChecked = state.FilterEnabled;
            ModeCombo.SelectedIndex = state.FilterMode == "blacklist" ? 1 : 0;

            var enabled = state.FilterEnabled;
            FilterModeCard.IsEnabled = enabled;
            FilterModeCard.Opacity = enabled ? 1.0 : 0.5;
            AppsListCard.IsEnabled = enabled;
            AppsListCard.Opacity = enabled ? 1.0 : 0.5;

            var isWhitelist = state.FilterMode != "blacklist";
            AppsListTitle.Text = isWhitelist
                ? state.S("allowed_apps_title", "Allowed apps")
                : state.S("blocked_apps_title", "Blocked apps");
            AppsListDesc.Text = isWhitelist
                ? state.S("allowed_apps_desc", "Only these apps appear in Nuggetly.")
                : state.S("blocked_apps_desc", "These apps are ignored by Nuggetly.");
            ManualLabel.Text = state.S("add_manually_label", "Add manually");
            CustomAppInput.PlaceholderText = isWhitelist
                ? state.S("placeholder_spotify", "Spotify, Apple Music...")
                : state.S("placeholder_chrome", "Chrome, Edge...");
            AddAppBtn.Content = state.S("add_btn", "Add");
            NoActiveHint.Text = state.S("no_active_sessions", "No active media sessions.");
            EmptyListHint.Text = state.S("list_empty_hint", "No apps added yet.");

            var activeList = isWhitelist ? state.AllowedApps : state.BlockedApps;
            var activeTokens = new HashSet<string>(activeList.Select(a => a.Token), StringComparer.OrdinalIgnoreCase);

            // Populate quick-add chips for discovered apps not yet listed
            ActiveSessionsPanel.Children.Clear();
            var candidates = state.DiscoveredApps.Where(a => !activeTokens.Contains(a.Token)).ToList();
            if (candidates.Count == 0)
            {
                ActiveSessionsPanel.Visibility = Visibility.Collapsed;
                NoActiveHint.Visibility = Visibility.Visible;
            }
            else
            {
                NoActiveHint.Visibility = Visibility.Collapsed;
                ActiveSessionsPanel.Visibility = Visibility.Visible;
                foreach (var app in candidates)
                {
                    var btn = new Wpf.Ui.Controls.Button
                    {
                        Content = $"+ {app.Label}",
                        Tag = app.Token,
                        Margin = new Thickness(0, 0, 6, 6),
                        Padding = new Thickness(10, 5, 10, 5),
                        Appearance = ControlAppearance.Secondary,
                    };
                    btn.Click += ActiveSessionChip_Click;
                    ActiveSessionsPanel.Children.Add(btn);
                }
            }

            // Populate current list
            var removeLabel = state.S("remove_btn", "Remove");
            CurrentAppsList.ItemsSource = activeList
                .Select(a => new AppListRow(a.Token, a.Label, removeLabel))
                .ToList();
            EmptyListHint.Visibility = activeList.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        }
        finally
        {
            _localGuard = false;
        }
    }

    private bool Guarded => _localGuard || App.Store.IsApplyingState;

    private void FilterToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleFilterEnabled" });
    }

    private void ModeCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Guarded) return;
        if (ModeCombo.SelectedItem is ComboBoxItem item && item.Tag is string mode)
        {
            App.Ipc.SendAction(new { type = "setFilterMode", mode });
        }
    }

    private void ActiveSessionChip_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string token } && !string.IsNullOrWhiteSpace(token))
        {
            App.Ipc.SendAction(new { type = "addActiveApp", token });
        }
    }

    private void AddAppBtn_Click(object sender, RoutedEventArgs e)
    {
        SubmitCustomApp();
    }

    private void CustomAppInput_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            SubmitCustomApp();
        }
    }

    private void SubmitCustomApp()
    {
        var text = CustomAppInput.Text.Trim();
        if (string.IsNullOrEmpty(text))
        {
            return;
        }
        App.Ipc.SendAction(new { type = "addCustomApp", text });
        CustomAppInput.Text = string.Empty;
    }

    private void RemoveAppBtn_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: string token } && !string.IsNullOrWhiteSpace(token))
        {
            App.Ipc.SendAction(new { type = "removeFilterApp", token });
        }
    }

    private sealed record AppListRow(string Token, string Label, string RemoveLabel);
}
