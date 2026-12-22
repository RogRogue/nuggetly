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
            TaskbarHeader.Text = state.S("section_taskbar", "Taskbar");
            BehaviorHeader.Text = state.S("section_behavior", "System");

            PositionTitle.Text = state.S("position", "Taskbar position");
            PositionDesc.Text = state.S("position_desc", "Choose which side of the taskbar hosts Nuggetly.");
            PosLeftItem.Content = state.S("pos_left", "Left");
            PosRightItem.Content = state.S("pos_right", "Right");
            TaskbarTargetTitle.Text = state.S("taskbar_target", "Taskbar target");
            TaskbarTargetDesc.Text = state.S("taskbar_target_desc", "Choose which monitors' taskbars host the widget.");
            TargetPrimaryItem.Content = state.S("target_primary", "Primary");
            TargetSecondaryItem.Content = state.S("target_secondary", "Secondary");
            TargetAllItem.Content = state.S("target_all", "All");
            CompactTaskbarTitle.Text = state.S("compact_taskbar", "Small taskbar mode");
            CompactTaskbarDesc.Text = state.S("compact_taskbar_desc", "Automatically use a compact layout when the taskbar is in small mode.");
            CompactAutoItem.Content = state.S("compact_auto", "Automatic");
            CompactAlwaysItem.Content = state.S("compact_always", "Always");
            CompactNeverItem.Content = state.S("compact_never", "Off");
            TaskbarStatusText.Text = state.TaskbarStatusText;

            LanguageTitle.Text = state.S("language", "Language");
            LanguageDesc.Text = state.S("language_desc", "Select display language for Nuggetly.");
            LangAutoItem.Content = state.S("lang_auto", "Automatic");
            StartupTitle.Text = state.S("start_with_windows", "Start with Windows");
            StartupDesc.Text = state.S("startup_desc", "Launch Nuggetly in the background when you sign in.");
            HideFullscreenTitle.Text = state.S("hide_fullscreen", "Hide in fullscreen");
            HideFullscreenDesc.Text = state.S("hide_fullscreen_desc", "Automatically hide the widget while a game or video is fullscreen.");

            ResetTitle.Text = state.S("reset_settings", "Reset to defaults");
            ResetDesc.Text = state.S("reset_settings_desc", "Restores Nuggetly settings to factory defaults. The Start with Windows setting is not changed.");
            ResetBtn.Content = state.S("reset_btn", "Reset");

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
