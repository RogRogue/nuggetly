using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;
using NuggetySettings.Controls;
using NuggetySettings.Models;

namespace NuggetySettings.Pages;

public partial class AppearancePage : Page
{
    private bool _localGuard;
    private readonly DispatcherTimer _opacityDebounce;
    private readonly WidgetPreviewModel _previewModel = new();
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
            state.SetText(
                (PageTitle, "nav_appearance", "Appearance"),
                (ContentHeader, "section_content", "Content & Layout"),
                (StyleHeader, "section_style", "Style & Color"),
                (LyricsTitle, "show_lyrics", "Show lyrics"),
                (LyricsDesc, "lyrics_desc", "Display synchronized lyrics inside the taskbar widget."),
                (ControlsTitle, "show_controls", "Show media controls"),
                (ControlsDesc, "controls_desc", "Show previous, play/pause, and next buttons on the taskbar."),
                (ShowVisualizerTitle, "show_visualizer", "Show visualizer"),
                (ShowVisualizerDesc, "show_visualizer_desc", "Display a live audio visualizer instead of playback controls at rest; controls appear on hover."),
                (CompactSingleLineTitle, "compact_single_line", "Single line in small mode"),
                (CompactSingleLineDesc, "compact_single_line_desc", "Show the track title and artist together on a single line in compact layout."),
                (ShowCoverTitle, "show_cover", "Show cover art"),
                (ShowCoverDesc, "show_cover_desc", "Display album art inside the taskbar widget."),
                (ShowProgressBarTitle, "show_progress_bar", "Show progress bar"),
                (ShowProgressBarDesc, "show_progress_bar_desc", "Display a thin playback progress bar along the bottom edge of the widget."),
                (ReducedMotionTitle, "reduced_motion", "Reduce motion"),
                (ReducedMotionDesc, "reduced_motion_desc", "Turn off opening animations and transition effects. Independent of the Windows animation setting."),
                (OpacityTitle, "background_opacity", "Background opacity"),
                (OpacityDesc, "background_opacity_desc", "Intensity of the resting background capsule on the taskbar widget."),
                (AccentColorTitle, "accent_color", "Accent color"),
                (AccentColorDesc, "accent_color_desc", "Choose the accent color for hover borders, volume bar, and flyout."),
                (AccentPresetsLabel, "accent_presets", "Preset colors"));
            state.SetContent(
                (AccentCoverItem, "accent_from_cover", "From cover"),
                (AccentWindowsItem, "accent_windows", "Windows"),
                (AccentCustomItem, "accent_custom", "Custom"));

            _previewModel.Label = state.S("preview_label", "Live Preview");
            _previewModel.LyricsOnLabel = state.S("preview_lyrics_on", "Lyrics on");
            _previewModel.LyricsOffLabel = state.S("preview_lyrics_off", "Compact");
            _previewModel.SampleTitle = state.S("preview_sample_title", "W.D.Y.W.F.M?");
            _previewModel.SampleArtist = state.S("preview_sample_artist", "The Neighbourhood");
            _previewModel.SampleLyric = state.S("preview_sample_lyric", "What do you want from me?");
            _previewModel.IsLight = state.IsLight;
            _previewModel.ShowLyrics = state.ShowLyrics;
            _previewModel.ShowControls = state.ShowControls;
            _previewModel.ShowVisualizer = state.ShowVisualizer;
            _previewModel.ReducedMotion = state.ReducedMotion;
            _previewModel.ShowCover = state.ShowCover;
            _previewModel.ShowProgressBar = state.ShowProgressBar;
            _previewModel.BackgroundOpacity = Math.Clamp(state.BackgroundOpacity, 0, 100);
            _previewModel.AccentSource = state.AccentSource;
            _previewModel.AccentColor = state.AccentColor;
            _previewModel.AccentHex = state.AccentHex;
            _previewModel.Position = state.Position;
            _previewModel.Compact = state.CompactTaskbar == "always"
                || (state.CompactTaskbar == "auto" && state.TaskbarStatus.CompactActive);
            _previewModel.SingleLine = state.CompactSingleLine;

            LyricsToggle.IsChecked = state.ShowLyrics;
            ControlsToggle.IsChecked = state.ShowControls;
            ControlsToggle.IsEnabled = !state.ShowVisualizer;
            ControlsCard.Opacity = state.ShowVisualizer ? 0.55 : 1.0;
            ShowVisualizerToggle.IsChecked = state.ShowVisualizer;
            bool smallActive = state.TaskbarStatus.CompactActive || state.CompactTaskbar == "always";
            CompactSingleLineToggle.IsChecked = state.CompactSingleLine;
            CompactSingleLineToggle.IsEnabled = smallActive;
            CompactSingleLineCard.Opacity = smallActive ? 1.0 : 0.55;
            ShowCoverToggle.IsChecked = state.ShowCover;
            ShowProgressBarToggle.IsChecked = state.ShowProgressBar;
            ReducedMotionToggle.IsChecked = state.ReducedMotion;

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
            RefreshPreview();
        }
        finally
        {
            _localGuard = false;
        }
    }

    private bool Guarded => _localGuard || App.Store.IsApplyingState;

    private void RefreshPreview()
    {
        Preview.UpdatePreview(_previewModel);
    }

    private void LyricsToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        _previewModel.ShowLyrics = LyricsToggle.IsChecked == true;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleLyrics" });
    }

    private void ControlsToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        _previewModel.ShowControls = ControlsToggle.IsChecked == true;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleControls" });
    }

    private void ShowVisualizerToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        bool on = ShowVisualizerToggle.IsChecked == true;
        _previewModel.ShowVisualizer = on;
        ControlsToggle.IsEnabled = !on;
        ControlsCard.Opacity = on ? 0.55 : 1.0;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleVisualizer" });
    }

    private void CompactSingleLineToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        _previewModel.SingleLine = CompactSingleLineToggle.IsChecked == true;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleCompactSingleLine" });
    }

    private void ShowCoverToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        _previewModel.ShowCover = ShowCoverToggle.IsChecked == true;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleShowCover" });
    }

    private void ShowProgressBarToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        _previewModel.ShowProgressBar = ShowProgressBarToggle.IsChecked == true;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleShowProgressBar" });
    }

    private void ReducedMotionToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        _previewModel.ReducedMotion = ReducedMotionToggle.IsChecked == true;
        RefreshPreview();
        App.Ipc.SendAction(new { type = "toggleReducedMotion" });
    }

    private void OpacitySlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        int val = Math.Clamp((int)Math.Round(OpacitySlider.Value), 0, 100);
        if (OpacityValueText is not null)
        {
            OpacityValueText.Text = $"%{val}";
        }
        if (Preview is not null)
        {
            _previewModel.BackgroundOpacity = val;
            RefreshPreview();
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
            _previewModel.AccentSource = source;
            RefreshPreview();
            App.Ipc.SendAction(new { type = "setAccentSource", source });
        }
    }

    private void AccentSwatch_Click(object sender, RoutedEventArgs e)
    {
        if (Guarded) return;
        if (sender is Button btn && btn.Tag is string hex)
        {
            _previewModel.AccentColor = hex;
            RefreshPreview();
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
