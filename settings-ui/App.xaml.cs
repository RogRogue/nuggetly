using System.Text;
using System.Windows;
using System.Windows.Threading;

namespace NuggetlySettings;

public partial class App : Application
{
    public static IpcBridge Ipc { get; } = new();
    public static SettingsStore Store { get; } = new();

    protected override void OnStartup(StartupEventArgs e)
    {
        DispatcherUnhandledException += OnDispatcherUnhandledException;

        base.OnStartup(e);
        Ipc.StartReading(
            onState: state => Dispatcher.BeginInvoke(() => Store.ApplyState(state)),
            onShow: () => Dispatcher.BeginInvoke(() =>
            {
                if (MainWindow is SettingsWindow win)
                {
                    win.BringToFront();
                }
            }),
            onQuit: () => Dispatcher.BeginInvoke(() =>
            {
                if (MainWindow is SettingsWindow win)
                {
                    win.AllowSilentClose = true;
                }
                Shutdown();
            }),
            onEof: () => Dispatcher.BeginInvoke(() =>
            {
                if (MainWindow is SettingsWindow win)
                {
                    win.AllowSilentClose = true;
                }
                Shutdown();
            }));
    }

    private void OnDispatcherUnhandledException(object sender, DispatcherUnhandledExceptionEventArgs e)
    {
        System.Diagnostics.Debug.WriteLine($"[NuggetlySettings] Unhandled UI exception: {e.Exception}");
        e.Handled = true;
    }
}
