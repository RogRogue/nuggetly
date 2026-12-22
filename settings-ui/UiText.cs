using System.Windows.Controls;
using NuggetlySettings.Models;

namespace NuggetlySettings;

/// <summary>
/// Applies localized strings from the pushed settings state to XAML elements in bulk.
/// </summary>
internal static class UiText
{
    public static void SetText(
        this SettingsState state,
        params (TextBlock Target, string Key, string Fallback)[] items)
    {
        foreach (var (target, key, fallback) in items)
        {
            target.Text = state.S(key, fallback);
        }
    }

    public static void SetContent(
        this SettingsState state,
        params (ContentControl Target, string Key, string Fallback)[] items)
    {
        foreach (var (target, key, fallback) in items)
        {
            target.Content = state.S(key, fallback);
        }
    }
}
