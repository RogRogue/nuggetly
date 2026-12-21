using System.Windows;
using System.Windows.Controls;
using NuggetlySettings.Models;

namespace NuggetlySettings.Pages;

public partial class GeneralPage : Page
{
    private bool _localGuard;

    public GeneralPage()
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
            PageTitle.Text = state.S("nav_general", "General");
            AppearanceHeader.Text = state.S("section_appearance", "Appearance");
            BehaviorHeader.Text = state.S("section_behavior", "System");

            LyricsTitle.Text = state.S("show_lyrics", "Show lyrics");
            LyricsDesc.Text = state.S("lyrics_desc", "Display synchronized lyrics inside the taskbar widget.");
            ControlsTitle.Text = state.S("show_controls", "Show media controls");
            ControlsDesc.Text = state.S("controls_desc", "Show previous, play/pause, and next buttons on the taskbar.");
            PositionTitle.Text = state.S("position", "Taskbar position");
            PositionDesc.Text = state.S("position_desc", "Choose which side of the taskbar hosts Nuggetly.");
            PosLeftItem.Content = state.S("pos_left", "Left");
            PosRightItem.Content = state.S("pos_right", "Right");

            LanguageTitle.Text = state.S("language", "Language");
            LanguageDesc.Text = state.S("language_desc", "Select display language for Nuggetly.");
            LangAutoItem.Content = state.S("lang_auto", "Automatic");
            StartupTitle.Text = state.S("start_with_windows", "Start with Windows");
            StartupDesc.Text = state.S("startup_desc", "Launch Nuggetly in the background when you sign in.");

            LyricsToggle.IsChecked = state.ShowLyrics;
            ControlsToggle.IsChecked = state.ShowControls;
            StartupToggle.IsChecked = state.Startup;

            PositionCombo.SelectedIndex = state.Position == "right" ? 1 : 0;
            LanguageCombo.SelectedIndex = state.Language switch
            {
                "tr" => 1,
                "en" => 2,
                _ => 0,
            };
        }
        finally
        {
            _localGuard = false;
        }
    }

    private bool Guarded => _localGuard || App.Store.IsApplyingState;

    private void LyricsToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleLyrics" });
    }

    private void ControlsToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleControls" });
    }

    private void StartupToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleStartup" });
    }

    private void PositionCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Guarded) return;
        if (PositionCombo.SelectedItem is ComboBoxItem item && item.Tag is string pos)
        {
            App.Ipc.SendAction(new { type = "setPosition", position = pos });
        }
    }

    private void LanguageCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Guarded) return;
        if (LanguageCombo.SelectedItem is ComboBoxItem item && item.Tag is string lang)
        {
            App.Ipc.SendAction(new { type = "setLanguage", language = lang });
        }
    }
}
