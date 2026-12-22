using System.ComponentModel;
using System.Windows;
using System.Windows.Input;
using NuggetlySettings.Models;
using NuggetlySettings.Pages;
using Wpf.Ui;
using Wpf.Ui.Appearance;
using Wpf.Ui.Controls;

namespace NuggetlySettings;

public partial class SettingsWindow : FluentWindow
{
    private readonly SnackbarService _snackbarService = new();
    private bool? _appliedLightTheme;
    private bool _isNavigatingFromState;
    private string _updateAction = "checkForUpdates";

    public bool AllowSilentClose { get; set; }

    public SettingsWindow()
    {
        InitializeComponent();
        _snackbarService.SetSnackbarPresenter(SnackbarHost);
        App.Store.StateUpdated += OnStateUpdated;
    }

    private void SettingsWindow_Loaded(object sender, RoutedEventArgs e)
    {
        RootNavigation.Navigate(typeof(GeneralPage));
        App.Ipc.SendAction(new { type = "ready" });
    }

    private void SettingsWindow_Closing(object? sender, CancelEventArgs e)
    {
        App.Store.StateUpdated -= OnStateUpdated;
        if (!AllowSilentClose)
        {
            App.Ipc.SendAction(new { type = "close" });
        }
    }

    public void BringToFront()
    {
        if (WindowState == WindowState.Minimized)
        {
            WindowState = WindowState.Normal;
        }
        Show();
        Activate();
        Topmost = true;
        Topmost = false;
        Focus();
    }

    private void OnStateUpdated(SettingsState state)
    {
        if (_appliedLightTheme != state.IsLight)
        {
            _appliedLightTheme = state.IsLight;
            ApplicationThemeManager.Apply(
                state.IsLight ? ApplicationTheme.Light : ApplicationTheme.Dark,
                WindowBackdropType.Mica,
                updateAccent: true);
        }

        NavGeneral.Content = state.S("nav_general", "General");
        NavAppearance.Content = state.S("nav_appearance", "Appearance");
        NavMedia.Content = state.S("nav_media", "Media Sources");
        NavAbout.Content = state.S("nav_about", "About");
        NavRefresh.Content = state.S("refresh_position", "Refresh position");
        NavExit.Content = state.S("exit", "Exit");

        UpdateSidebarUpdateItem(state);

        var targetType = state.Tab switch
        {
            "appearance" => typeof(AppearancePage),
            "media" => typeof(MediaPage),
            "about" => typeof(AboutPage),
            _ => typeof(GeneralPage),
        };

        if (CurrentPageType() != targetType)
        {
            _isNavigatingFromState = true;
            try
            {
                RootNavigation.Navigate(targetType);
            }
            finally
            {
                _isNavigatingFromState = false;
            }
        }

        if (!string.IsNullOrWhiteSpace(state.Toast))
        {
            _snackbarService.Show(
                "Nuggetly",
                state.Toast,
                ControlAppearance.Secondary,
                new SymbolIcon(SymbolRegular.Info24),
                TimeSpan.FromSeconds(2.5));
        }
    }

    private void UpdateSidebarUpdateItem(SettingsState state)
    {
        var upd = state.Update;
        var isTr = state.Language == "tr" || state.S("nav_general", "General") == "Genel";
        _updateAction = "checkForUpdates";
        NavUpdate.IsEnabled = true;

        switch (upd.Kind)
        {
            case "available":
                NavUpdate.Content = isTr ? $"v{upd.Version} yükle" : $"Install v{upd.Version}";
                _updateAction = "installUpdate";
                break;
            case "checking":
                NavUpdate.Content = state.S("update_btn_checking", isTr ? "Denetleniyor..." : "Checking...");
                NavUpdate.IsEnabled = false;
                break;
            case "downloading":
                NavUpdate.Content = isTr ? $"İndiriliyor %{upd.Percent}" : $"Downloading {upd.Percent}%";
                NavUpdate.IsEnabled = false;
                break;
            case "installing":
                NavUpdate.Content = isTr ? "Yükleniyor..." : "Installing...";
                NavUpdate.IsEnabled = false;
                break;
            default:
                NavUpdate.Content = isTr ? "Güncellemeleri denetle" : "Check for updates";
                break;
        }
    }

    private Type? CurrentPageType()
    {
        return RootNavigation.SelectedItem?.TargetPageType;
    }

    private void RootNavigation_Navigated(NavigationView sender, NavigatedEventArgs args)
    {
        if (_isNavigatingFromState)
        {
            return;
        }

        var pageType = args.Page.GetType();
        var tab = pageType == typeof(AppearancePage)
            ? "appearance"
            : pageType == typeof(MediaPage)
                ? "media"
                : pageType == typeof(AboutPage)
                    ? "about"
                    : "general";

        if (App.Store.Current.Tab != tab)
        {
            App.Ipc.SendAction(new { type = "setTab", tab });
        }
    }

    private void NavUpdate_Click(object sender, RoutedEventArgs e)
    {
        e.Handled = true;
        if (!NavUpdate.IsEnabled)
        {
            return;
        }
        App.Ipc.SendAction(new { type = _updateAction });
    }

    private void NavRefresh_Click(object sender, RoutedEventArgs e)
    {
        e.Handled = true;
        App.Ipc.SendAction(new { type = "refresh" });
    }

    private void NavExit_Click(object sender, RoutedEventArgs e)
    {
        e.Handled = true;
        AllowSilentClose = true;
        App.Ipc.SendAction(new { type = "exit" });
        Close();
    }
}
