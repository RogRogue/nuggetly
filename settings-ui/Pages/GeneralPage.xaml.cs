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
            state.SetText(
                (PageTitle, "nav_general", "General"),
                (TaskbarHeader, "section_taskbar", "Taskbar"),
                (BehaviorHeader, "section_behavior", "System"),
                (PositionTitle, "position", "Taskbar position"),
                (PositionDesc, "position_desc", "Choose which side of the taskbar hosts Nuggetly."),
                (TaskbarTargetTitle, "taskbar_target", "Taskbar target"),
                (TaskbarTargetDesc, "taskbar_target_desc", "Choose which monitors' taskbars host the widget."),
                (CompactTaskbarTitle, "compact_taskbar", "Small taskbar mode"),
                (CompactTaskbarDesc, "compact_taskbar_desc", "Automatically use a compact layout when the taskbar is in small mode."),
                (LanguageTitle, "language", "Language"),
                (LanguageDesc, "language_desc", "Select display language for Nuggetly."),
                (StartupTitle, "start_with_windows", "Start with Windows"),
                (StartupDesc, "startup_desc", "Launch Nuggetly in the background when you sign in."),
                (HideFullscreenTitle, "hide_fullscreen", "Hide in fullscreen"),
                (HideFullscreenDesc, "hide_fullscreen_desc", "Automatically hide the widget while a game or video is fullscreen."),
                (ResetTitle, "reset_settings", "Reset to defaults"),
                (ResetDesc, "reset_settings_desc", "Restores Nuggetly settings to factory defaults. The Start with Windows setting is not changed."));
            state.SetContent(
                (PosLeftItem, "pos_left", "Left"),
                (PosRightItem, "pos_right", "Right"),
                (TargetPrimaryItem, "target_primary", "Primary"),
                (TargetSecondaryItem, "target_secondary", "Secondary"),
                (TargetAllItem, "target_all", "All"),
                (CompactAutoItem, "compact_auto", "Automatic"),
                (CompactAlwaysItem, "compact_always", "Always"),
                (CompactNeverItem, "compact_never", "Off"),
                (LangAutoItem, "lang_auto", "Automatic"),
                (ResetBtn, "reset_btn", "Reset"));

            TaskbarStatusText.Text = state.TaskbarStatusText;

            StartupToggle.IsChecked = state.Startup;
            HideFullscreenToggle.IsChecked = state.HideFullscreen;

            PositionCombo.SelectedIndex = state.Position == "right" ? 1 : 0;
            TaskbarTargetCombo.SelectedIndex = state.TaskbarTarget switch
            {
                "secondary" => 1,
                "all" => 2,
                _ => 0,
            };
            CompactTaskbarCombo.SelectedIndex = state.CompactTaskbar switch
            {
                "always" => 1,
                "never" => 2,
                _ => 0,
            };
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

    private void StartupToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleStartup" });
    }

    private void HideFullscreenToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleHideFullscreen" });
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

    private void TaskbarTargetCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Guarded) return;
        if (TaskbarTargetCombo.SelectedItem is ComboBoxItem item && item.Tag is string target)
        {
            App.Ipc.SendAction(new { type = "setTaskbarTarget", target });
        }
    }

    private void CompactTaskbarCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Guarded) return;
        if (CompactTaskbarCombo.SelectedItem is ComboBoxItem item && item.Tag is string mode)
        {
            App.Ipc.SendAction(new { type = "setCompactTaskbar", mode });
        }
    }

    private async void ResetBtn_Click(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        var state = App.Store.Current;
        var isTr = state.Language == "tr" || state.S("nav_general", "General") == "Genel";
        var dialog = new Wpf.Ui.Controls.MessageBox
        {
            Title = state.S("reset_confirm_title", isTr ? "Ayarları sıfırla" : "Reset settings"),
            Content = new TextBlock
            {
                Text = state.S(
                    "reset_confirm_msg",
                    isTr
                        ? "Tüm Nuggetly ayarları varsayılan değerlere döndürülecek. Windows ile başlatma ayarı korunacak. Devam edilsin mi?"
                        : "All Nuggetly settings will be restored to defaults. Start with Windows will be preserved. Continue?"),
                TextWrapping = TextWrapping.Wrap,
                FontSize = 13.5,
                Opacity = 0.9,
            },
            PrimaryButtonText = state.S("reset_btn", isTr ? "Sıfırla" : "Reset"),
            PrimaryButtonAppearance = Wpf.Ui.Controls.ControlAppearance.Danger,
            CloseButtonText = isTr ? "Vazgeç" : "Cancel",
            Owner = Window.GetWindow(this),
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            MinWidth = 380,
            MaxWidth = 440,
        };
        var result = await dialog.ShowDialogAsync();
        if (result == Wpf.Ui.Controls.MessageBoxResult.Primary)
        {
            App.Ipc.SendAction(new { type = "resetSettings" });
        }
    }
}
