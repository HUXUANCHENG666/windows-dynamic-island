using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;
using DynamicIsland.Core.Translation;
using DynamicIsland.ViewModels;

namespace DynamicIsland.Shell;

/// <summary>
/// 设置窗口的 ViewModel：集中管理翻译接口草稿、脏状态校验、隐身应用名单与实时偏好读写，
/// 让 SettingsWindow.xaml.cs 仅负责 WPF 视觉同步与窗口交互。
/// </summary>
internal sealed class SettingsViewModel : ObservableObject
{
    readonly ISettingsController _host;
    readonly Dictionary<TranslateApiKind, TranslateApiOptions> _apiDrafts = new();

    TranslateApiKind _draftKind;
    bool _apiDirty;
    string _apiStatus = "接口配置已保存。切换或编辑后请点击保存。";
    string _footerStatus = "偏好更改立即生效 · 接口配置需单独保存";
    string _hideStatus = "";

    public ISettingsController Host => _host;
    public AppSettings Settings => _host.Settings;
    public string SuggestedProcess { get; }
    public bool HasSuggestedProcess => SuggestedProcess.Length > 0;
    public string SuggestedButtonLabel => HasSuggestedProcess ? $"添加 {SuggestedProcess}" : "无先前应用";

    public TranslateApiKind DraftKind
    {
        get => _draftKind;
        private set => SetProperty(ref _draftKind, value);
    }

    public bool IsApiDirty
    {
        get => _apiDirty;
        private set
        {
            if (SetProperty(ref _apiDirty, value))
            {
                FooterStatus = value
                    ? "接口有未保存更改 · 其他偏好已即时生效"
                    : "偏好更改立即生效 · 接口配置需单独保存";
            }
        }
    }

    public string ApiStatus
    {
        get => _apiStatus;
        private set => SetProperty(ref _apiStatus, value);
    }

    public string FooterStatus
    {
        get => _footerStatus;
        private set => SetProperty(ref _footerStatus, value);
    }

    public string HideStatus
    {
        get => _hideStatus;
        set => SetProperty(ref _hideStatus, value);
    }

    public TranslateApiOptions CurrentDraft => _apiDrafts[_draftKind];
    public string ProviderHint => TranslateProviderSettings.Description(_draftKind);

    public SettingsViewModel(ISettingsController host)
    {
        _host = host;
        var suggested = HidePolicy.NormalizeProcess(host.SuggestedProcess);
        SuggestedProcess = HideListEditor.CanList(suggested) ? suggested : "";
        ReloadApi();
    }

    public void ReloadApi()
    {
        foreach (var provider in Enum.GetValues<TranslateApiKind>())
            _apiDrafts[provider] = TranslateProviderSettings.Read(_host.Settings, provider);
        DraftKind = TranslateApiPolicy.Parse(_host.Settings.TranslateApi);
        IsApiDirty = false;
        ApiStatus = "接口配置已保存。切换或编辑后请点击保存。";
    }

    public void CacheDraft(string baseUrl, string model, string apiKey, string region)
    {
        _apiDrafts[_draftKind] = new(_draftKind, baseUrl, model, apiKey, region);
    }

    public void SwitchProvider(TranslateApiKind next, string baseUrl, string model, string apiKey, string region)
    {
        CacheDraft(baseUrl, model, apiKey, region);
        DraftKind = next;
        MarkApiDirty();
    }

    public void MarkApiDirty()
    {
        IsApiDirty = true;
        ApiStatus = "接口有未保存更改；切换分类不会丢失。";
    }

    public bool TrySaveApi(string baseUrl, string model, string apiKey, string region)
    {
        CacheDraft(baseUrl, model, apiKey, region);
        var api = _apiDrafts[_draftKind];
        string error = SettingsPagePolicy.ValidateApi(api.Kind, api.BaseUrl, api.Model, api.ApiKey);
        if (error.Length > 0)
        {
            ApiStatus = error;
            return false;
        }

        _host.Api(api, _apiDrafts.Values.ToArray());
        ReloadApi();
        return true;
    }

    public bool TryAddHideProcess(string raw)
    {
        var list = _host.Settings.HideProcesses ??= [];
        var outcome = HideListEditor.Add(list, raw);
        HideStatus = outcome switch
        {
            HideListOutcome.Added => $"已加入 {HidePolicy.NormalizeProcess(raw)}。成为本屏前台应用时岛会收成小点。",
            HideListOutcome.AlreadyListed => "此应用已在名单中。",
            _ => "请填写有效进程名（例如 chrome），不能添加灵动岛自己。"
        };
        if (outcome != HideListOutcome.Added)
            return false;

        _host.SaveHideList();
        return true;
    }

    public bool TryRemoveHideProcess(string normalizedName)
    {
        var listed = _host.Settings.HideProcesses ?? [];
        if (HideListEditor.Remove(listed, normalizedName) != HideListOutcome.Removed)
            return false;
        _host.SaveHideList();
        HideStatus = $"已移除 {normalizedName}。";
        return true;
    }

    public IReadOnlyList<string> GetHideList() => (_host.Settings.HideProcesses ?? []).ToArray();

    public bool TryGetRunningCandidates(out IReadOnlyList<string> candidates)
    {
        try
        {
            candidates = HideListEditor.Candidates(_host.RunningProcesses(), _host.Settings.HideProcesses ?? []);
            return true;
        }
        catch
        {
            candidates = Array.Empty<string>();
            HideStatus = "运行列表暂不可用；仍可手动添加。";
            return false;
        }
    }
}
