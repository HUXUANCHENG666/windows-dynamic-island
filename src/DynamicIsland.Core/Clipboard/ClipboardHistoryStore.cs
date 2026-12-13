namespace DynamicIsland.Core.Clipboard;

public readonly record struct ClipboardEntry(int Id, string Text, string Preview, DateTime CapturedUtc);

/// <summary>纯内存剪贴板历史抽屉（不落盘、不写日志），保留最近 20 条去重文本。</summary>
public sealed class ClipboardHistoryStore
{
    public const int MaxEntries = 20;
    public const int MaxEntryChars = 8000;

    readonly List<ClipboardEntry> _entries = new();
    int _nextId = 1;
    string? _suppressed;

    public IReadOnlyList<ClipboardEntry> Entries => _entries;
    public int Count => _entries.Count;

    /// <summary>内部点击回填时抑制下一次相同文本的重复记录。</summary>
    public void SuppressNext(string text) => _suppressed = text;

    public bool Record(string? raw, DateTime nowUtc)
    {
        if (string.IsNullOrWhiteSpace(raw))
            return false;
        string trimmed = raw.Trim();
        if (trimmed.Length == 0 || trimmed.Length > MaxEntryChars)
            return false;
        if (_suppressed != null && string.Equals(_suppressed, trimmed, StringComparison.Ordinal))
        {
            _suppressed = null;
            return false;
        }
        _suppressed = null;

        int existing = _entries.FindIndex(e => string.Equals(e.Text, trimmed, StringComparison.Ordinal));
        if (existing >= 0)
        {
            var old = _entries[existing];
            _entries.RemoveAt(existing);
            _entries.Insert(0, old with { CapturedUtc = nowUtc });
            return true;
        }

        string preview = BuildPreview(trimmed);
        _entries.Insert(0, new ClipboardEntry(_nextId++, trimmed, preview, nowUtc));
        while (_entries.Count > MaxEntries)
            _entries.RemoveAt(_entries.Count - 1);
        return true;
    }

    public bool Remove(int id)
    {
        int idx = _entries.FindIndex(e => e.Id == id);
        if (idx < 0)
            return false;
        _entries.RemoveAt(idx);
        return true;
    }

    public void Clear() => _entries.Clear();

    public static string BuildPreview(string text)
    {
        string single = text.Replace("\r\n", " ").Replace('\n', ' ').Replace('\r', ' ').Replace('\t', ' ');
        while (single.Contains("  ", StringComparison.Ordinal))
            single = single.Replace("  ", " ", StringComparison.Ordinal);
        single = single.Trim();
        return single.Length > 72 ? single[..72] + "…" : single;
    }
}
