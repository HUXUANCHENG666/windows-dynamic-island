namespace DynamicIsland.Core.Shelf;

public readonly record struct ShelfItem(
    string FullPath,
    string Name,
    long SizeBytes,
    bool IsDirectory,
    DateTime AddedUtc);

/// <summary>文件暂存托盘的纯内存存储：按路径大小写不敏感去重、限制上限并支持增删清空。</summary>
public sealed class ShelfStore
{
    public const int MaxItems = 24;
    readonly List<ShelfItem> _items = new();

    public IReadOnlyList<ShelfItem> Items => _items;
    public int Count => _items.Count;
    public bool IsEmpty => _items.Count == 0;

    public int AddRange(IEnumerable<ShelfItem> incoming)
    {
        int added = 0;
        foreach (var item in incoming)
        {
            if (string.IsNullOrWhiteSpace(item.FullPath))
                continue;
            int existing = _items.FindIndex(x => string.Equals(x.FullPath, item.FullPath, StringComparison.OrdinalIgnoreCase));
            if (existing >= 0)
            {
                _items.RemoveAt(existing);
                _items.Insert(0, item);
                continue;
            }
            _items.Insert(0, item);
            added++;
            while (_items.Count > MaxItems)
                _items.RemoveAt(_items.Count - 1);
        }
        return added;
    }

    public bool Remove(string fullPath)
    {
        int idx = _items.FindIndex(x => string.Equals(x.FullPath, fullPath, StringComparison.OrdinalIgnoreCase));
        if (idx < 0)
            return false;
        _items.RemoveAt(idx);
        return true;
    }

    public void Clear() => _items.Clear();

    public static string FormatSize(long bytes, bool isDirectory)
    {
        if (isDirectory)
            return "文件夹";
        if (bytes < 1024)
            return $"{Math.Max(0, bytes)} B";
        double kb = bytes / 1024.0;
        if (kb < 1024)
            return $"{kb:0.0} KB";
        double mb = kb / 1024.0;
        if (mb < 1024)
            return $"{mb:0.0} MB";
        return $"{mb / 1024.0:0.00} GB";
    }
}
