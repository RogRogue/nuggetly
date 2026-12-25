using System.IO;
using System.Text;
using System.Text.Json;
using NuggetySettings.Models;

namespace NuggetySettings;

public sealed class SettingsStore
{
    public SettingsState Current { get; private set; } = new();
    public bool IsApplyingState { get; private set; }

    public event Action<SettingsState>? StateUpdated;

    public void ApplyState(SettingsState state)
    {
        if ((state.Strings is null || state.Strings.Count == 0) && Current.Strings.Count > 0)
        {
            state.Strings = Current.Strings;
        }
        Current = state;
        IsApplyingState = true;
        try
        {
            StateUpdated?.Invoke(state);
        }
        finally
        {
            IsApplyingState = false;
        }
    }
}

public sealed class IpcBridge
{
    private readonly object _writeLock = new();
    private readonly StreamWriter _writer = new(Console.OpenStandardOutput(), new UTF8Encoding(false)) { AutoFlush = true };
    private bool _started;

    public void StartReading(
        Action<SettingsState> onState,
        Action onShow,
        Action onQuit,
        Action onEof)
    {
        if (_started)
        {
            return;
        }
        _started = true;

        _ = Task.Run(async () =>
        {
            try
            {
                using var reader = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
                while (true)
                {
                    var line = await reader.ReadLineAsync().ConfigureAwait(false);
                    if (line is null)
                    {
                        onEof();
                        break;
                    }

                    if (string.IsNullOrWhiteSpace(line))
                    {
                        continue;
                    }

                    using var doc = JsonDocument.Parse(line);
                    if (!doc.RootElement.TryGetProperty("type", out var typeProp))
                    {
                        continue;
                    }

                    var msgType = typeProp.GetString();
                    switch (msgType)
                    {
                        case "state":
                            var state = JsonSerializer.Deserialize<SettingsState>(line);
                            if (state is not null)
                            {
                                onState(state);
                            }
                            break;
                        case "show":
                            onShow();
                            break;
                        case "quit":
                            onQuit();
                            return;
                    }
                }
            }
            catch
            {
                onEof();
            }
        });
    }

    public void SendAction(object payload)
    {
        var json = JsonSerializer.Serialize(payload);
        lock (_writeLock)
        {
            try
            {
                _writer.WriteLine(json);
            }
            catch
            {
                // Parent pipe closed; ignore during shutdown.
            }
        }
    }
}
