using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;
using NuggetlySettings.Models;

namespace NuggetlySettings.Pages;

public partial class AppearancePage : Page
{
    private bool _localGuard;
    private readonly DispatcherTimer _opacityDebounce;
    private int _pendingOpacity;

    public AppearancePage()
    {
        _opacityDebounce = new DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(70),
        };
        _opacityDebounce.Tick += (_, _) =>
        {
            _opacityDebounce.Stop();
            App.Ipc.SendAction(new { type = "setBackgroundOpacity", value = _pendingOpacity });
        };
        InitializeComponent();
        Loaded += (_, _) =>
        {
            App.Store.StateUpdated += ApplyState;
            ApplyState(App.Store.Current);
        };
        Unloaded += (_, _) =>
        {
            _opacityDebounce.Stop();
            App.Store.StateUpdated -= ApplyState;
        };
    }

    private void ApplyState(SettingsState state)
    {
        _localGuard = true;
        try
        {
            PageTitle.Text = state.S("nav_appearance", "Appearance");
            ContentHeader.Text = state.S("section_content", "Content & Layout");
            StyleHeader.Text = state.S("section_style", "Style & Color");

            LyricsTitle.Text = state.S("show_lyrics", "Show lyrics");
            LyricsDesc.Text = state.S("lyrics_desc", "Display synchronized lyrics inside the taskbar widget.");
            ControlsTitle.Text = state.S("show_controls", "Show media controls");
            ControlsDesc.Text = state.S("controls_desc", "Show previous, play/pause, and next buttons on the taskbar.");
            CompactSingleLineTitle.Text = state.S("compact_single_line", "Single line in small mode");
            CompactSingleLineDesc.Text = state.S("compact_single_line_desc", "Show the track title and artist together on a single line in compact layout.");
            ShowCoverTitle.Text = state.S("show_cover", "Show cover art");
            ShowCoverDesc.Text = state.S("show_cover_desc", "Display album art inside the taskbar widget.");

            OpacityTitle.Text = state.S("background_opacity", "Background opacity");
            OpacityDesc.Text = state.S("background_opacity_desc", "Intensity of the resting background capsule on the taskbar widget.");
            AccentColorTitle.Text = state.S("accent_color", "Accent color");
            AccentColorDesc.Text = state.S("accent_color_desc", "Choose the accent color for hover borders, volume bar, and flyout.");
            AccentCoverItem.Content = state.S("accent_from_cover", "From cover");
            AccentWindowsItem.Content = state.S("accent_windows", "Windows");
            AccentCustomItem.Content = state.S("accent_custom", "Custom");
            AccentPresetsLabel.Text = state.S("accent_presets", "Preset colors");

            LyricsToggle.IsChecked = state.ShowLyrics;
            ControlsToggle.IsChecked = state.ShowControls;
            bool smallActive = state.TaskbarStatus.CompactActive || state.CompactTaskbar == "always";
            CompactSingleLineToggle.IsChecked = state.CompactSingleLine;
            CompactSingleLineToggle.IsEnabled = smallActive;
            CompactSingleLineCard.Opacity = smallActive ? 1.0 : 0.55;
            ShowCoverToggle.IsChecked = state.ShowCover;

            int opacity = Math.Clamp(state.BackgroundOpacity, 0, 100);
            OpacitySlider.Value = opacity;
            OpacityValueText.Text = $"%{opacity}";

            AccentSourceCombo.SelectedIndex = state.AccentSource switch
            {
                "windows" => 1,
                "custom" => 2,
                _ => 0,
            };
            AccentSwatchesCard.Visibility = state.AccentSource == "custom"
                ? Visibility.Visible
                : Visibility.Collapsed;
            HighlightActiveSwatch(state.AccentColor, state.IsLight);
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

    private void CompactSingleLineToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleCompactSingleLine" });
    }

    private void ShowCoverToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (!Guarded) App.Ipc.SendAction(new { type = "toggleShowCover" });
    }

    private void OpacitySlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        int val = Math.Clamp((int)Math.Round(OpacitySlider.Value), 0, 100);
        if (OpacityValueText is not null)
        {
            OpacityValueText.Text = $"%{val}";
        }
        if (Guarded || _opacityDebounce is null) return;
        _pendingOpacity = val;
        _opacityDebounce.Stop();
        _opacityDebounce.Start();
    }

    private void AccentSourceCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Guarded) return;
        if (AccentSourceCombo.SelectedItem is ComboBoxItem item && item.Tag is string source)
        {
            App.Ipc.SendAction(new { type = "setAccentSource", source });
        }
    }

    private void AccentSwatch_Click(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        if (sender is Button btn && btn.Tag is string hex)
        {
            App.Ipc.SendAction(new { type = "setAccentColor", color = hex });
        }
    }

    private void HighlightActiveSwatch(string activeHex, bool isLight)
    {
        var ringBrush = new SolidColorBrush(isLight ? Color.FromRgb(0x18, 0x18, 0x18) : Colors.White);
        var idleBrush = new SolidColorBrush(Color.FromArgb(0x40, 0x80, 0x80, 0x80));
        foreach (var child in AccentSwatchesPanel.Children)
        {
            if (child is Button btn && btn.Tag is string hex)
            {
                bool selected = string.Equals(hex, activeHex, StringComparison.OrdinalIgnoreCase);
                btn.BorderBrush = selected ? ringBrush : idleBrush;
                btn.BorderThickness = selected ? new Thickness(3) : new Thickness(1);
            }
        }
    }
}
