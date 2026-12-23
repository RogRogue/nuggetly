using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Threading;

namespace NuggetySettings.Controls;

public sealed class WidgetPreviewModel
{
    public string Label { get; set; } = "Live Preview";
    public string LyricsOnLabel { get; set; } = "Lyrics on";
    public string LyricsOffLabel { get; set; } = "Compact";
    public string SampleTitle { get; set; } = "W.D.Y.W.F.M?";
    public string SampleArtist { get; set; } = "The Neighbourhood";
    public string SampleLyric { get; set; } = "What do you want from me?";

    public bool IsLight { get; set; }
    public bool ShowLyrics { get; set; } = true;
    public bool ShowControls { get; set; } = true;
    public bool ShowVisualizer { get; set; }
    public bool ShowCover { get; set; } = true;
    public bool ShowProgressBar { get; set; } = true;
    public bool ReducedMotion { get; set; }
    public int BackgroundOpacity { get; set; }
    public string AccentSource { get; set; } = "cover";
    public string AccentColor { get; set; } = "#0078D7";
    public string? AccentHex { get; set; }
    public string Position { get; set; } = "left";
    public bool Compact { get; set; }
    public bool SingleLine { get; set; }
}

public partial class WidgetPreview : UserControl
{
    private const int VisualizerBarCount = 10;
    private readonly DispatcherTimer _visualizerTimer;
    private bool _previewLoaded;
    private bool _visualizerOn;
    private bool _visualizerCompact;
    private bool _visualizerReducedMotion;
    private Color _visualizerAccent = Colors.White;
    private double _visualizerPhase;

    public WidgetPreview()
    {
        _visualizerTimer = new DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(33),
        };
        _visualizerTimer.Tick += (_, _) =>
        {
            _visualizerPhase += 1.0 / 30.0;
            UpdateVisualizerBars();
        };
        InitializeComponent();
        for (int i = 0; i < VisualizerBarCount; i++)
        {
            VisualizerBars.Children.Add(new Border());
        }
        Loaded += (_, _) =>
        {
            _previewLoaded = true;
            UpdateVisualizerTimer();
        };
        Unloaded += (_, _) =>
        {
            _previewLoaded = false;
            UpdateVisualizerTimer();
        };
    }

    public void UpdatePreview(WidgetPreviewModel m)
    {
        HeaderText.Text = m.Label;
        BadgeText.Text = m.ShowLyrics ? m.LyricsOnLabel : m.LyricsOffLabel;
        AccentDot.Fill = Solid(ResolveAccent(m));

        bool light = m.IsLight;
        Color ink = light ? Color.FromRgb(20, 20, 20) : Colors.White;

        Wallpaper.Background = new LinearGradientBrush(
            light ? Color.FromRgb(0xCF, 0xE0, 0xF5) : Color.FromRgb(0x1B, 0x2A, 0x41),
            light ? Color.FromRgb(0xE8, 0xD5, 0xF0) : Color.FromRgb(0x3B, 0x23, 0x52),
            new Point(0, 0),
            new Point(1, 1));
        TaskbarStrip.Background = Solid(light ? Color.FromRgb(242, 242, 242) : Color.FromRgb(28, 28, 28));
        TaskbarStrip.BorderBrush = Solid(light ? Color.FromArgb(20, 0, 0, 0) : Color.FromArgb(34, 255, 255, 255));

        double rest = Math.Clamp(m.BackgroundOpacity, 0, 100) / 100.0;
        Widget.Background = Solid(light
            ? Color.FromArgb(Alpha(0.14 * rest), 0, 0, 0)
            : Color.FromArgb(Alpha(0.22 * rest), 255, 255, 255));
        Widget.BorderBrush = Solid(light
            ? Color.FromArgb(Alpha(0.10 * rest), 0, 0, 0)
            : Color.FromArgb(Alpha(0.14 * rest), 255, 255, 255));
        Glint.Background = Solid(light
            ? Color.FromArgb(Alpha(0.52 * rest), 255, 255, 255)
            : Color.FromArgb(Alpha(0.22 * rest), 255, 255, 255));

        bool compact = m.Compact;
        bool singleLine = compact && m.SingleLine;
        bool visualizer = m.ShowVisualizer;
        bool controls = m.ShowControls && !visualizer;
        bool trailing = controls || visualizer;
        bool cover = m.ShowCover;
        bool lyricsMode = m.ShowLyrics;

        double padding = compact ? 8 : 12;
        double coverSize = compact ? 22 : 32;
        double coverLeft = compact ? 4 : 7;
        double coverRadius = compact ? 3 : 4;
        double buttonSize = compact ? 20 : 28;
        double iconSize = compact ? 9.5 : 11.5;

        double baseWidth;
        if (compact)
        {
            if (singleLine)
            {
                baseWidth = trailing ? 212 : 148;
            }
            else if (lyricsMode)
            {
                baseWidth = trailing ? 296 : 220;
            }
            else
            {
                baseWidth = trailing ? 240 : 174;
            }
        }
        else if (lyricsMode)
        {
            baseWidth = trailing ? 374 : 286;
        }
        else
        {
            baseWidth = trailing ? 316 : 228;
        }
        if (!cover)
        {
            baseWidth -= compact ? 22 : 37;
        }

        Widget.Width = baseWidth;
        Widget.Height = compact ? 32 : 40;
        Widget.CornerRadius = new CornerRadius(compact ? 4 : 6);
        Widget.HorizontalAlignment = m.Position == "right"
            ? HorizontalAlignment.Right
            : HorizontalAlignment.Left;
        Widget.Margin = m.Position == "right"
            ? new Thickness(0, 0, padding, 0)
            : new Thickness(padding, 0, 0, 0);

        double barHeight = compact ? 1.5 : 2.0;
        ProgressTrack.Height = barHeight;
        ProgressFill.Height = barHeight;
        ProgressLayer.Visibility = m.ShowProgressBar ? Visibility.Visible : Visibility.Collapsed;
        if (m.ShowProgressBar)
        {
            double radius = compact ? 4 : 6;
            double innerW = Math.Max(0, baseWidth - 2);
            double innerH = Math.Max(0, Widget.Height - 2);
            ProgressLayer.Clip = new RectangleGeometry(
                new Rect(0, 0, innerW, innerH),
                Math.Max(0, radius - 1),
                Math.Max(0, radius - 1));
            ProgressTrack.Background = Solid(light
                ? Color.FromArgb(Alpha(0.16), 0, 0, 0)
                : Color.FromArgb(Alpha(0.18), 255, 255, 255));
            ProgressFill.Background = Solid(ResolveAccent(m));
            ProgressFill.Width = innerW * 0.36;
        }

        Cover.Visibility = cover ? Visibility.Visible : Visibility.Collapsed;
        Cover.Width = coverSize;
        Cover.Height = coverSize;
        Cover.CornerRadius = new CornerRadius(coverRadius);
        Cover.Margin = new Thickness(coverLeft, 0, 0, 0);
        Cover.BorderBrush = Solid(light
            ? Color.FromArgb(31, 0, 0, 0)
            : Color.FromArgb(46, 255, 255, 255));
        Cover.Effect = cover
            ? new DropShadowEffect
            {
                BlurRadius = 4,
                ShadowDepth = 1,
                Direction = 270,
                Opacity = light ? 0.16 : 0.30,
                Color = Colors.Black,
            }
            : null;

        double textLeft = cover ? (compact ? 4 : 10) : (compact ? 8 : 12);
        double textRight = trailing ? 8 : (compact ? 8 : 12);
        TextStack.Margin = new Thickness(textLeft, 0, textRight, 0);

        double lineHeight = compact ? 12 : 16;
        TitleText.FontSize = compact ? 10.5 : 12;
        TitleText.Height = lineHeight;
        TitleText.LineHeight = lineHeight;
        BottomText.Height = compact ? 12 : 15.5;
        BottomText.LineHeight = compact ? 12 : 15.5;
        BottomText.FontSize = compact ? 9.5 : (lyricsMode ? 11.5 : 11);

        string title = m.SampleTitle;
        string artist = m.SampleArtist;

        bool showSecondary = (singleLine || lyricsMode) && !string.IsNullOrWhiteSpace(artist);
        TitleRun.Text = title;
        TitleRun.Foreground = Solid(Ink(ink, 0.96));
        TitleSecondaryRun.Text = showSecondary ? " · " + artist : string.Empty;
        TitleSecondaryRun.Foreground = Solid(Ink(ink, 0.60));

        if (singleLine)
        {
            BottomText.Visibility = Visibility.Collapsed;
        }
        else
        {
            BottomText.Visibility = Visibility.Visible;
            if (lyricsMode)
            {
                BottomText.Text = m.SampleLyric;
                BottomText.Foreground = Solid(Ink(ink, 0.92));
            }
            else
            {
                BottomText.Text = artist;
                BottomText.Foreground = Solid(Ink(ink, 0.65));
            }
        }

        ControlsPanel.Visibility = controls ? Visibility.Visible : Visibility.Collapsed;
        ControlsPanel.Margin = new Thickness(0, 0, compact ? 4 : 5, 0);
        PrevBtn.Width = buttonSize;
        PrevBtn.Height = buttonSize;
        PlayBtn.Width = buttonSize;
        PlayBtn.Height = buttonSize;
        NextBtn.Width = buttonSize;
        NextBtn.Height = buttonSize;

        Brush iconBrush = Solid(Ink(ink, 0.95));
        PrevIcon.FontSize = iconSize;
        PrevIcon.Foreground = iconBrush;
        PlayIcon.FontSize = iconSize;
        PlayIcon.Foreground = iconBrush;
        NextIcon.FontSize = iconSize;
        NextIcon.Foreground = iconBrush;

        _visualizerOn = visualizer;
        _visualizerCompact = compact;
        _visualizerReducedMotion = m.ReducedMotion;
        _visualizerAccent = ResolveAccent(m);
        VisualizerPanel.Visibility = visualizer ? Visibility.Visible : Visibility.Collapsed;
        VisualizerPanel.Margin = new Thickness(0, 0, compact ? 4 : 5, 0);
        VisualizerPanel.Width = compact ? 64 : 88;
        VisualizerBars.Height = compact ? 15 : 22;
        UpdateVisualizerBars();
        UpdateVisualizerTimer();
    }

    private void UpdateVisualizerTimer()
    {
        bool run = _previewLoaded && _visualizerOn && !_visualizerReducedMotion;
        if (_visualizerTimer.IsEnabled != run)
        {
            _visualizerTimer.IsEnabled = run;
        }
    }

    private void UpdateVisualizerBars()
    {
        if (VisualizerBars.Children.Count != VisualizerBarCount)
        {
            return;
        }

        double[] levels = new double[VisualizerBarCount];
        if (_visualizerReducedMotion)
        {
            double[] staticLevels = { 0.16, 0.30, 0.48, 0.66, 0.82, 0.82, 0.66, 0.48, 0.30, 0.16 };
            Array.Copy(staticLevels, levels, VisualizerBarCount);
        }
        else
        {
            double mid = (VisualizerBarCount - 1) * 0.5;
            double half = VisualizerBarCount * 0.5;
            for (int i = 0; i < VisualizerBarCount; i++)
            {
                double p = i;
                double wave = 0.42
                    + 0.22 * Math.Sin(_visualizerPhase * 2.1 + p * 0.55)
                    + 0.14 * Math.Sin(_visualizerPhase * 3.7 - p * 0.92)
                    + 0.08 * Math.Sin(_visualizerPhase * 5.3 + p * 1.31);
                double center = 1.0 - Math.Min(1.0, Math.Abs(p - mid) / half);
                levels[i] = Math.Clamp(wave * (0.55 + 0.45 * center), 0.08, 0.92);
            }
        }

        double peak = 0;
        foreach (double level in levels)
        {
            peak = Math.Max(peak, level);
        }
        double maxHeight = _visualizerCompact ? 14 : 22;
        double minHeight = _visualizerCompact ? 2 : 2.5;
        double barWidth = _visualizerCompact ? 2.5 : 4.0;
        double gapHalf = _visualizerCompact ? 0.75 : 1.0;
        Brush brush = Solid(Ink(_visualizerAccent, peak < 0.02 ? 0.42 : 0.95));

        for (int i = 0; i < VisualizerBarCount; i++)
        {
            if (VisualizerBars.Children[i] is not Border bar)
            {
                continue;
            }
            bar.Width = barWidth;
            bar.Height = minHeight + (maxHeight - minHeight) * Math.Clamp(levels[i], 0.0, 1.0);
            bar.Margin = new Thickness(gapHalf, 0, gapHalf, 0);
            bar.CornerRadius = new CornerRadius(barWidth / 2.0);
            bar.Background = brush;
        }
    }

    private static Color ResolveAccent(WidgetPreviewModel m)
    {
        if (m.AccentSource == "custom" && TryParseHex(m.AccentColor, out Color custom))
        {
            return custom;
        }
        if (TryParseHex(m.AccentHex, out Color resolved))
        {
            return resolved;
        }
        if (m.AccentSource == "windows")
        {
            return Color.FromRgb(0x00, 0x78, 0xD7);
        }
        return m.IsLight ? Color.FromRgb(0x20, 0x20, 0x20) : Color.FromRgb(0xF2, 0xF2, 0xF2);
    }

    private static bool TryParseHex(string? hex, out Color color)
    {
        color = default;
        if (string.IsNullOrWhiteSpace(hex))
        {
            return false;
        }
        string s = hex.Trim();
        if (s.StartsWith('#'))
        {
            s = s[1..];
        }
        if (s.Length != 6
            || !byte.TryParse(s.AsSpan(0, 2), NumberStyles.HexNumber, CultureInfo.InvariantCulture, out byte r)
            || !byte.TryParse(s.AsSpan(2, 2), NumberStyles.HexNumber, CultureInfo.InvariantCulture, out byte g)
            || !byte.TryParse(s.AsSpan(4, 2), NumberStyles.HexNumber, CultureInfo.InvariantCulture, out byte b))
        {
            return false;
        }
        color = Color.FromRgb(r, g, b);
        return true;
    }

    private static byte Alpha(double value) =>
        (byte)Math.Round(Math.Clamp(value, 0.0, 1.0) * 255.0);

    private static Color Ink(Color ink, double alpha) =>
        Color.FromArgb(Alpha(alpha), ink.R, ink.G, ink.B);

    private static SolidColorBrush Solid(Color color)
    {
        var brush = new SolidColorBrush(color);
        brush.Freeze();
        return brush;
    }
}
