using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly string[] desks = ["Work", "Gaming", "Presentation"];
    private readonly Dictionary<string, (Button Button, TextBlock Count)> deskButtons = [];
    private readonly TextBox savedSearch = new() { PlaceholderText = "Find a utility by name, path or context", MaxLength = 512 };
    private readonly TextBox discoverSearch = new() { PlaceholderText = "Filter this scan", MaxLength = 512 };
    private readonly CheckBox allSaved = new() { Content = "All saved" };
    private readonly ListView saved = new();
    private readonly ListView discovered = new();
    private readonly Border quickBody = new(), scanBody = new();
    private Grid? quickSplit;
    private readonly StackPanel inspector = new() { Spacing = 12 };
    private readonly ScrollViewer toolDetails = new();
    private readonly TextBlock savedStatus = Hint("Opening local utility library…");
    private readonly TextBlock scanStatus = Hint("No scan yet");
    private readonly TextBlock iconStatus = Hint("");
    private readonly TextBlock menuStatus = Hint("");
    private readonly ProgressRing scanProgress = new() { Width = 18, Height = 18, IsActive = false, Visibility = Visibility.Collapsed };
    private readonly DispatcherTimer findTimer = new() { Interval = TimeSpan.FromMilliseconds(180) };
    private NotificationIcon? notification;
    private Button? hideButton, forgetButton, iconButton;
    private uint enginePid;
    private int listTicket, scanTicket, trayActions;
    private bool updatingTools, openingTool;

    private static string Value(JsonElement data, string field) => data.GetProperty(field).ToString();
    private IEnumerable<string> Contexts(JsonElement tool) =>
        desks.Where((_, index) => tool.GetProperty("desks")[index].GetBoolean());

    private string Membership(JsonElement tool) => string.Join("  ·  ", Contexts(tool));

    private static TextBlock Note(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    private static TextBlock Hint(string text)
    {
        var hint = Caption(text);
        hint.TextWrapping = TextWrapping.Wrap;
        return hint;
    }

    private static ScrollViewer TrayPage(FrameworkElement top, FrameworkElement body, Action<double, double> fit)
    {
        var page = new ScrollViewer { Content = new StackPanel { Spacing = 12, Children = { top, body } } };
        void Resize() => fit(page.ActualWidth, Math.Max(220, page.ActualHeight - top.ActualHeight - 12));
        page.SizeChanged += (_, _) => Resize();
        top.SizeChanged += (_, _) => Resize();
        Resize();
        return page;
    }

    private ScrollViewer QuickAccess()
    {
        for (int i = 0; i < desks.Length; i++)
        {
            string name = desks[i];
            var button = ActionButton(name, () => SwitchAsync(name));
            var title = RustyUi.Cell(name);
            title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            var count = RustyUi.Cell("", numeric: true);
            count.FontSize = 18;
            var shortcut = RustyUi.Cell($"Ctrl+{i + 1}");
            shortcut.FontSize = 12;
            button.Content = RustyUi.Cells((new StackPanel { Spacing = 2, Children = { title, shortcut } }, 3), (count, 1));
            button.HorizontalAlignment = button.HorizontalContentAlignment = HorizontalAlignment.Stretch;
            button.Padding = new Thickness(14, 8, 14, 8);
            ToolTipService.SetToolTip(button, $"Switch to {name} without opening apps (Ctrl+{i + 1})");
            deskButtons.Add(name, (button, count));
        }
        ToolTipService.SetToolTip(allSaved, "Search across all contexts without changing the tray menu");
        ToolTipService.SetToolTip(savedSearch, "Ctrl+F to search. Enter shows the first result.");
        var top = new StackPanel
        {
            Spacing = 10, Children = {
                RustyUi.Tiles(deskButtons.Values.Select(item => item.Button), 176, 3),
                Row(new FontIcon { Glyph = "\uE721", FontSize = 16 }, savedSearch, allSaved),
                savedStatus
            }
        };
        var list = Card(saved);
        list.Padding = new Thickness(5);
        toolDetails.Content = inspector;
        var detail = Card(toolDetails);
        const double breakpoint = 670;
        quickSplit = RustyUi.Pair(list, detail, breakpoint, 1.12);
        quickBody.Child = quickSplit;
        return TrayPage(top, quickBody, (width, height) =>
        {
            list.Height = width >= breakpoint ? height : Math.Clamp(height * .48, 165, 300);
            detail.Height = width >= breakpoint ? height : double.NaN;
        });
    }

    private ScrollViewer FindTools()
    {
        discovered.Header = ScanLine(null);
        scanBody.Child = discovered;
        var top = new StackPanel
        {
            Spacing = 10, Children = {
                Hint("Scan once for visible app paths, familiar process names and common install locations. No window titles or other tray icons are read. Nothing is saved until you review a utility."),
                discoverSearch, RustyUi.Toolbar(scanProgress, scanStatus)
            }
        };
        return TrayPage(top, scanBody, (_, height) => discovered.Height = height);
    }

    private ScrollViewer TraySettings()
    {
        iconButton = ActionButton("Retry icon", HideOrRetryAsync);
        var area = Card(new StackPanel
        {
            Spacing = 10, Children = {
                Heading("Notification area"), iconStatus, menuStatus,
                Note("Windows may place the icon in the overflow menu. Hiding this window keeps Tray running; closing it exits Tray."),
                iconButton
            }
        });
        var safety = Card(new StackPanel
        {
            Spacing = 10, Children = {
                Heading("Privacy and launch safety"),
                Note("Names, paths, context assignments and the active context are stored unencrypted in a separate local profile. Tray does not scan in the background or start automatically."),
                Hint("Show matches the full executable path. Launch asks before starting a local .exe without arguments or an elevation request.")
            }
        });
        static Grid Gesture(string gesture, string action) =>
            RustyUi.Cells((RustyUi.Cell(gesture, muted: true), 1), (Note(action), 3));
        var shortcuts = new StackPanel
        {
            Spacing = 10, Children = {
                Heading("Using the icon"),
                Gesture("Click", "Open Quick access and focus search."),
                Gesture("Right-click", "Switch context, show a utility or exit Tray."),
                Gesture("Ctrl+H", "Hide to the notification area from any page.")
            }
        };
        return new ScrollViewer
        {
            Content = new StackPanel { Spacing = 12, Children = { RustyUi.Pair(area, safety, 660), Card(shortcuts) } }
        };
    }

    private void BuildPages()
    {
        CanClosePreviewAsync = () => Task.FromResult(trayActions == 0 && !openingTool);
        ReceivePathsAsync = ReviewUtilityAsync;
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!hostDialog && args.DataView.Contains(StandardDataFormats.StorageItems)) args.AcceptedOperation = DataPackageOperation.Copy;
        };
        Root.Drop += async (_, args) =>
        {
            if (hostDialog || !args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var deferral = args.GetDeferral();
            try { await GuardAsync(async () => await ReviewUtilityAsync((await args.DataView.GetStorageItemsAsync()).Select(i => i.Path).ToArray())); }
            finally { deferral.Complete(); }
        };
        AutomationProperties.SetName(savedSearch, "Search saved tools");
        AutomationProperties.SetName(discoverSearch, "Search scan results");
        AutomationProperties.SetName(saved, "Saved utilities");
        AutomationProperties.SetName(discovered, "Discovered utilities");
        hideButton = ActionButton("Hide to tray", HideOrRetryAsync);
        var add = ActionButton("Add .exe…", PickToolAsync, true);
        ToolTipService.SetToolTip(add, "Choose a trusted executable (Ctrl+N) or drop one here");
        AddPage("Quick access", "\uE74C", QuickAccess(), () => LoadSavedAsync(), RustyUi.Toolbar(hideButton, add));
        forgetButton = ActionButton("Forget results", async () =>
        {
            await CallAsync(new { op = "forgetScan" });
            discoverSearch.Text = "";
            findTimer.Stop();
            await CandidatesAsync(false);
        });
        forgetButton.Visibility = Visibility.Collapsed;
        var scan = ActionButton("Scan now", RequestScanAsync, true);
        ToolTipService.SetToolTip(scan, "Review and run a one-time scan (F5)");
        AddPage("Find tools", "\uE721", FindTools(), () => CandidatesAsync(false), RustyUi.Toolbar(forgetButton, scan));
        AddPage("Tray icon", "\uE713", TraySettings());

        // These three keys are context switches in Tray, not page selectors.
        foreach (var key in Root.KeyboardAccelerators.Where(k => k.Modifiers == VirtualKeyModifiers.Control &&
            k.Key is >= VirtualKey.Number1 and <= VirtualKey.Number3).ToArray()) Root.KeyboardAccelerators.Remove(key);
        for (int i = 0; i < desks.Length; i++)
        {
            string desk = desks[i];
            AddAccelerator(VirtualKey.Number1 + i, VirtualKeyModifiers.Control, async () => await GuardAsync(() => SwitchAsync(desk)));
        }
        AddAccelerator(VirtualKey.F5, VirtualKeyModifiers.None, async () => { if (hostIndex == 1) await GuardAsync(RequestScanAsync); });
        discoverSearch.KeyDown += (_, args) =>
        {
            if (args.Key == VirtualKey.Escape) { discoverSearch.Text = ""; args.Handled = true; }
        };
        notification = new NotificationIcon(Hwnd, choice =>
        {
            DispatcherQueue.TryEnqueue(async () => await GuardAsync(() => TrayChoiceAsync(choice)));
        });
        InstallIcon();
        saved.SelectionChanged += (_, _) => { if (!updatingTools) ShowSelectedTool(); };
        saved.DoubleTapped += async (_, _) =>
        {
            if (SelectedTool is JsonElement tool) await GuardAsync(() => ShowOrLaunchAsync(Value(tool, "path"), true));
        };
        allSaved.Click += async (_, _) => await GuardAsync(() => LoadSavedAsync());
        void QueueFilter()
        {
            if (updatingTools) return;
            findTimer.Stop();
            findTimer.Start();
        }
        savedSearch.TextChanged += (_, _) => QueueFilter();
        discoverSearch.TextChanged += (_, _) => QueueFilter();
        findTimer.Tick += async (_, _) =>
        {
            findTimer.Stop();
            if (hostIndex == 0) await GuardAsync(() => LoadSavedAsync());
            if (hostIndex == 1) await GuardAsync(() => CandidatesAsync(false));
        };
        savedSearch.KeyDown += async (_, args) =>
        {
            if (args.Key == VirtualKey.Escape) { savedSearch.Text = ""; args.Handled = true; }
            if (args.Key != VirtualKey.Enter) return;
            args.Handled = true;
            findTimer.Stop();
            await GuardAsync(async () =>
            {
                await LoadSavedAsync();
                if (saved.Items.Count > 0 && saved.Items[0] is ListViewItem { Tag: JsonElement tool })
                    await ShowOrLaunchAsync(Value(tool, "path"), true);
            });
        };
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            if (hostIndex == 1) discoverSearch.Focus(FocusState.Keyboard);
            else { GoTo(0); savedSearch.Focus(FocusState.Keyboard); }
        });
        AddAccelerator(VirtualKey.H, VirtualKeyModifiers.Control, async () => await GuardAsync(HideOrRetryAsync));
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, async () => await GuardAsync(PickToolAsync));
    }

    private JsonElement? SelectedTool => saved.SelectedItem is ListViewItem { Tag: JsonElement tool } ? tool : null;

    private async Task<JsonElement> TrayActionAsync(object command)
    {
        trayActions++;
        try { return await CallAsync(command); }
        finally { trayActions--; }
    }

    private void InstallIcon()
    {
        bool available = notification?.Install() == true;
        iconStatus.Text = available ? "Registered with Windows" : "Windows could not register the icon. The window stays visible.";
        if (hideButton != null) hideButton.Content = available ? "Hide to tray" : "Retry icon";
        if (iconButton != null) iconButton.Content = available ? "Hide to tray" : "Retry icon";
        if (!available) AppWindow.Show();
    }

    private Task HideOrRetryAsync()
    {
        if (notification?.Available == true) AppWindow.Hide();
        else InstallIcon();
        return Task.CompletedTask;
    }

    private async Task TrayChoiceAsync(NotificationIcon.Choice choice)
    {
        if (hostClosing) return;
        AppWindow.Show();
        Activate();
        if (choice.Action == "unavailable")
        {
            InstallIcon();
            if (notification?.Available != true) Notify(iconStatus.Text, InfoBarSeverity.Warning);
            return;
        }
        if (hostDialog) return;
        switch (choice.Action)
        {
            case "exit": Close(); break;
            case "show": await ShowOrLaunchAsync(choice.Value, true); break;
            case "switch": await SwitchAsync(choice.Value); break;
            case "search":
                savedSearch.Text = "";
                allSaved.IsChecked = false;
                GoTo(0);
                savedSearch.Focus(FocusState.Keyboard);
                break;
        }
    }

    private async Task SwitchAsync(string context)
    {
        await TrayActionAsync(new { op = "switch", desk = context });
        savedSearch.Text = "";
        allSaved.IsChecked = false;
        GoTo(0);
        savedSearch.Focus(FocusState.Keyboard);
    }

    private async Task LoadSavedAsync(string? prefer = null)
    {
        int ticket = ++listTicket;
        var data = await CallAsync(new { op = "list", query = savedSearch.Text, all = allSaved.IsChecked == true });
        if (ticket != listTicket) return;
        enginePid = data.GetProperty("pid").GetUInt32();
        string active = Value(data, "active");
        int total = data.GetProperty("count").GetInt32();
        var menu = new List<NotificationIcon.Choice> { new("Search Tray…", "search"), new("", "-") };
        foreach (var desk in data.GetProperty("contexts").EnumerateArray())
        {
            string name = Value(desk, "name");
            var (button, count) = deskButtons[name];
            count.Text = $"{desk.GetProperty("count").GetInt32():N0}";
            if (name == active) button.Style = StyleFor("AccentButtonStyle");
            else button.ClearValue(FrameworkElement.StyleProperty);
            AutomationProperties.SetName(button, $"{name}, {count.Text} saved");
            AutomationProperties.SetItemStatus(button, name == active ? "Active context" : "");
            menu.Add(new(name, "switch", name, name == active));
        }
        var quick = data.GetProperty("menu");
        menuStatus.Text = $"{active} menu  ·  {quick.GetArrayLength():N0} of {total:N0} saved utilities";
        if (quick.GetArrayLength() > 0) menu.Add(new("", "-"));
        foreach (var tool in quick.EnumerateArray()) menu.Add(new($"Show {Value(tool, "name")}…", "show", Value(tool, "path")));
        menu.Add(new("", "-"));
        menu.Add(new("Exit Tray", "exit"));
        notification?.Update($"Rusty Tray · {active} · {quick.GetArrayLength()} saved\nClick to search · Right-click for tools", menu);
        prefer ??= SelectedTool is JsonElement old ? Value(old, "path") : "";
        updatingTools = true;
        try
        {
            saved.Items.Clear();
            int index = 0;
            foreach (var tool in data.GetProperty("items").EnumerateArray())
            {
                string name = Value(tool, "name");
                string path = Value(tool, "path");
                if (string.Equals(path, prefer, StringComparison.OrdinalIgnoreCase)) index = saved.Items.Count;
                var title = RustyUi.Cell(name);
                title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
                var labels = new StackPanel { Spacing = 3, Children = { title, RustyUi.Cell(Membership(tool), muted: true) } };
                var show = ActionButton("Show", () => ShowOrLaunchAsync(path, true));
                AutomationProperties.SetName(show, $"Show {name}");
                ToolTipService.SetToolTip(show, $"Show a window matching {path}");
                var row = new ListViewItem
                {
                    Tag = tool, Style = StyleFor("ResultItem"),
                    Content = Row(new FontIcon { Glyph = "\uECAA", FontSize = 16 }, labels, show)
                };
                AutomationProperties.SetName(row, $"{name}, {Membership(tool)}");
                ToolTipService.SetToolTip(row, path);
                saved.Items.Add(row);
            }
            if (saved.Items.Count != 0)
            {
                if (quickBody.Child != quickSplit) quickBody.Child = quickSplit;
                saved.SelectedIndex = index;
                saved.ScrollIntoView(saved.SelectedItem);
            }
            else quickBody.Child = EmptySaved(total, active);
            savedStatus.Text = $"{saved.Items.Count:N0} shown  ·  {total:N0} saved  ·  {active} tray menu";
        }
        finally { updatingTools = false; }
        ShowSelectedTool();
    }

    private StackPanel EmptySaved(int total, string active)
    {
        bool searching = !string.IsNullOrWhiteSpace(savedSearch.Text);
        var empty = new StackPanel { Spacing = 10 };
        empty.Children.Add(total == 0
            ? RustyUi.Empty("\uECAA", "Save a utility", "Choose Add .exe or drop one trusted executable here. Review its full path and choose which contexts it belongs to.")
            : searching
                ? RustyUi.Empty("\uE721", "No matching utilities", "Try a different name, path or context, or show all saved utilities.")
                : RustyUi.Empty("\uE74C", $"No utilities in {active}", $"Show all saved utilities and edit their contexts to include {active}."));
        var commands = RustyUi.Toolbar();
        if (total > 0) commands.Children.Add(ActionButton("Show all saved", async () =>
        {
            allSaved.IsChecked = true;
            savedSearch.Text = "";
            findTimer.Stop();
            savedSearch.Focus(FocusState.Keyboard);
            await LoadSavedAsync();
        }));
        commands.Children.Add(ActionButton("Find tools", () => { GoTo(1); return Task.CompletedTask; }));
        empty.Children.Add(commands);
        return empty;
    }

    private void ShowSelectedTool()
    {
        inspector.Children.Clear();
        if (SelectedTool is not JsonElement tool)
        {
            if (saved.Items.Count > 0)
                inspector.Children.Add(RustyUi.Empty("\uECAA", "Choose a utility", "Select a saved utility to check its path or edit its contexts."));
            return;
        }
        if (toolDetails.VerticalOffset > 0) toolDetails.ChangeView(null, 0, null, true);
        string path = Value(tool, "path");
        var title = Heading(Value(tool, "name"));
        title.TextWrapping = TextWrapping.Wrap;
        title.IsTextSelectionEnabled = true;
        inspector.Children.Add(title);
        inspector.Children.Add(RustyUi.Toolbar(Contexts(tool).Select(RustyUi.Badge).ToArray()));
        inspector.Children.Add(RustyUi.Inset(new StackPanel
        {
            Spacing = 4, Children = { Caption("Executable"), Note(path) }
        }));
        inspector.Children.Add(RustyUi.Toolbar(ActionButton("Show", () => ShowOrLaunchAsync(path, true), true),
            ActionButton("Launch…", () => ShowOrLaunchAsync(path, false))));
        inspector.Children.Add(Hint("Show looks for an existing window. If it can’t find one, Tray asks before starting the app. Launch can start another instance."));
        inspector.Children.Add(RustyUi.Toolbar(ActionButton("Edit utility…", () => EditToolAsync(tool, true)),
            ActionButton("Remove", async () =>
            {
                if (!await ConfirmAsync("Remove utility?", $"Remove {Value(tool, "name")} from all contexts? The executable stays on disk.", "Remove")) return;
                await TrayActionAsync(new { op = "remove", path });
                await LoadSavedAsync();
            })));
    }

    private async Task ShowOrLaunchAsync(string path, bool show)
    {
        if (hostDialog || openingTool || hostCheckingClose) return;
        openingTool = true;
        try { await OpenToolAsync(path, show); }
        finally { openingTool = false; }
    }

    private async Task OpenToolAsync(string path, bool show)
    {
        if (show && enginePid != 0) NotificationIcon.AllowSetForegroundWindow(enginePid);
        var result = await CallAsync(new { op = show ? "show" : "preview", path });
        if (result.TryGetProperty("message", out var message))
        {
            Notify(message.ToString());
            return;
        }
        string fullPath = Value(result, "path");
        string detail = show ? "No accessible window matched this path. A background instance may already be running.\n\n" : "";
        detail += $"Start this executable without arguments? Only run files you trust.\n\n{fullPath}";
        if (!await ConfirmAsync($"Start {Value(result, "name")}?", detail, "Launch"))
        {
            await CallAsync(new { op = "cancel" });
            return;
        }
        var response = await CallAsync(new { op = "launch", path = fullPath, ticket = result.GetProperty("ticket"), confirmed = true });
        Notify(response.ToString(), InfoBarSeverity.Success);
    }

    private async Task PickToolAsync()
    {
        var path = await OpenFileAsync(".exe");
        if (path != null) await ReviewUtilityAsync([path]);
    }

    private async Task ReviewUtilityAsync(string[] paths)
    {
        if (hostDialog || openingTool) return;
        var draft = await TrayActionAsync(new { op = "draft", paths });
        await EditToolAsync(draft.GetProperty("tool"), draft.GetProperty("saved").GetBoolean());
    }

    private async Task EditToolAsync(JsonElement tool, bool editing)
    {
        if (hostDialog || hostClosing) return;
        string original = Value(tool, "path");
        var name = new TextBox { Header = "Display name", Text = Value(tool, "name"), MaxLength = 112 };
        var path = Note(original);
        var error = new InfoBar { Severity = InfoBarSeverity.Error, IsOpen = false, IsClosable = false };
        var assigned = tool.GetProperty("desks").EnumerateArray().Select(item => item.GetBoolean()).ToArray();
        var options = desks.Select((desk, i) => new CheckBox { Content = desk, IsChecked = assigned[i], MinWidth = 0 }).ToArray();
        var choose = ActionButton("Choose another .exe…", async () =>
        {
            if (await OpenFileAsync(".exe") is string replacement) path.Text = replacement;
        });
        var fields = new StackPanel
        {
            Spacing = 10, Children = {
                name,
                RustyUi.Inset(new StackPanel { Spacing = 8, Children = { Caption("Executable"), path, choose } }),
                Heading("Contexts"), RustyUi.Toolbar(options),
                Hint("Choose at least one context. Saving won’t start this utility."), error
            }
        };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme,
            Title = editing ? "Edit utility" : "Add utility", CloseButtonText = "Cancel", PrimaryButtonText = "Save",
            Content = new ScrollViewer { MaxHeight = Math.Max(220, Root.ActualHeight - 230), Content = fields }
        };
        bool committed = false;
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                await CallAsync(new { op = "save", previous = editing ? original : null, name = name.Text, path = path.Text,
                    desks = options.Select(option => option.IsChecked == true).ToArray() });
                committed = true;
            }
            catch (PreviewException ex)
            {
                args.Cancel = true;
                error.Message = ex.Message;
                error.IsOpen = true;
                error.StartBringIntoView();
            }
            finally { deferral.Complete(); }
        };
        hostDialog = true;
        try { await dialog.ShowAsync(); }
        finally { hostDialog = false; }
        if (!committed) return;
        savedSearch.Text = "";
        allSaved.IsChecked = true;
        await LoadSavedAsync(path.Text);
        if (hostIndex == 1) await CandidatesAsync(false);
        Notify("Utility saved locally.", InfoBarSeverity.Success);
    }

    private async Task RequestScanAsync()
    {
        if (trayActions == 0 && await ConfirmAsync("Look for utilities once?",
            "Check visible app paths, familiar process names and common install locations. Results stay in memory until cleared or closed. No utilities are launched.", "Scan once"))
            await CandidatesAsync(true);
    }

    private FrameworkElement ScanLine(JsonElement? candidate)
    {
        static Grid Columns(FrameworkElement utility, FrameworkElement source, FrameworkElement contexts, FrameworkElement review)
        {
            var cells = RustyUi.Cells((utility, 3.1), (source, 1), (contexts, 1.7));
            cells.ColumnDefinitions.Add(new() { Width = new GridLength(104) });
            Grid.SetColumn(review, 3);
            cells.Children.Add(review);
            return cells;
        }

        if (candidate is not JsonElement result)
        {
            var header = RustyUi.Inset(Columns(RustyUi.Cell("Utility and path", muted: true), RustyUi.Cell("Source", muted: true),
                RustyUi.Cell("Contexts", muted: true), new Grid()));
            header.Padding = new Thickness(12, 8, 14, 8);
            return header;
        }
        var tool = result.GetProperty("tool");
        bool existing = result.GetProperty("saved").GetBoolean();
        string name = Value(tool, "name"), path = Value(tool, "path"), evidence = Value(result, "source");
        var title = RustyUi.Cell(name);
        title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        var address = Hint(path);
        address.IsTextSelectionEnabled = true;
        var app = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center, Children = { title, address } };
        var contexts = new StackPanel
        {
            Spacing = 3, VerticalAlignment = VerticalAlignment.Center,
            Children = { Hint(existing ? "Saved" : "Suggested"), new TextBlock { Text = Membership(tool), TextWrapping = TextWrapping.Wrap } }
        };
        string action = existing ? "Edit saved" : "Review…";
        var review = ActionButton(action, () => EditToolAsync(tool, existing));
        review.HorizontalAlignment = HorizontalAlignment.Right;
        AutomationProperties.SetName(review, $"{action} {name}");
        var row = new ListViewItem
        {
            Style = StyleFor("ResultItem"), Content = Columns(app, RustyUi.Cell(evidence), contexts, review)
        };
        AutomationProperties.SetName(row, $"{name}, {path}, found via {evidence}, {(existing ? "saved" : "suggested")} for {Membership(tool)}");
        return row;
    }

    private FrameworkElement EmptyScan(bool scanned)
    {
        if (!scanned) return RustyUi.Empty("\uE721", "Look for utilities",
            "Choose Scan now or press F5 to review a one-time scan. Results stay in memory until forgotten or Tray closes.");
        if (string.IsNullOrWhiteSpace(discoverSearch.Text)) return RustyUi.Empty("\uECAA", "No utilities found",
            "Open Quick access to choose a trusted .exe directly, or run another scan later.");
        return new StackPanel
        {
            Spacing = 10, Children = {
                RustyUi.Empty("\uE721", "No matching utilities", "Try a different name, path or context in these scan results."),
                ActionButton("Clear filter", () =>
                {
                    discoverSearch.Text = "";
                    discoverSearch.Focus(FocusState.Keyboard);
                    return Task.CompletedTask;
                })
            }
        };
    }

    private async Task CandidatesAsync(bool scan)
    {
        int ticket = ++scanTicket;
        if (scan)
        {
            scanStatus.Text = "Checking local utilities…";
            scanProgress.Visibility = Visibility.Visible;
            scanProgress.IsActive = true;
        }
        JsonElement result;
        try
        {
            result = await TrayActionAsync(new { op = scan ? "scan" : "candidates", requested = scan, query = discoverSearch.Text });
        }
        catch
        {
            if (ticket == scanTicket) scanStatus.Text = "Couldn’t refresh scan results.";
            throw;
        }
        finally
        {
            if (scan)
            {
                scanProgress.IsActive = false;
                scanProgress.Visibility = Visibility.Collapsed;
            }
        }
        if (ticket != scanTicket) return;
        discovered.Items.Clear();
        bool scanned = result.GetProperty("scanned").GetBoolean();
        foreach (var row in result.GetProperty("items").EnumerateArray()) discovered.Items.Add(ScanLine(row));
        if (discovered.Items.Count == 0) scanBody.Child = EmptyScan(scanned);
        else if (scanBody.Child != discovered) scanBody.Child = discovered;
        if (forgetButton != null) forgetButton.Visibility = ShowIf(scanned);
        scanStatus.Text = scanned
            ? $"{discovered.Items.Count:N0} shown  ·  Source describes the last scan, not whether the app has a tray icon."
            : "No scan yet";
        var warnings = result.GetProperty("warnings").EnumerateArray().Select(w => w.ToString()).ToArray();
        if (warnings.Length != 0) Notify(string.Join("  ", warnings), InfoBarSeverity.Warning);
    }

    partial void OnPreviewClosed()
    {
        findTimer.Stop();
        notification?.Dispose();
    }
}
