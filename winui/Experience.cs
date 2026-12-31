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
    private readonly Grid deskButtons = new() { ColumnSpacing = 8 };
    private readonly TextBox savedSearch = new() { PlaceholderText = "Find a utility by name, path or context", MaxLength = 512 };
    private readonly TextBox discoverSearch = new() { PlaceholderText = "Filter this scan", MaxLength = 512 };
    private readonly CheckBox allSaved = new() { Content = "All saved" };
    private readonly ListView saved = new();
    private readonly ListView discovered = new();
    private readonly StackPanel inspector = new() { Spacing = 12 };
    private readonly TextBlock savedStatus = Caption("Opening local utility library…");
    private readonly TextBlock scanStatus = Caption("No scan yet");
    private readonly TextBlock iconStatus = Caption("");
    private readonly DispatcherTimer findTimer = new() { Interval = TimeSpan.FromMilliseconds(180) };
    private NotificationIcon? notification;
    private Button? hideButton;
    private uint enginePid;
    private int listTicket, scanTicket, trayActions;
    private bool updatingTools, openingTool;

    private static string Value(JsonElement data, string field) => data.GetProperty(field).ToString();
    private static string Membership(JsonElement tool) => string.Join("  ·  ",
        tool.GetProperty("desks").EnumerateArray().Select((value, index) => value.GetBoolean() ? index switch
        {
            0 => "Work", 1 => "Gaming", _ => "Presentation"
        } : null).Where(value => value != null));

    private static TextBlock Note(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    private static StackPanel ToolBar(params FrameworkElement[] items)
    {
        var panel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var item in items) panel.Children.Add(item);
        return panel;
    }

    private static Grid TrayPage(FrameworkElement top, FrameworkElement body)
    {
        var grid = new Grid { RowSpacing = 14 };
        grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new());
        grid.Children.Add(top);
        Grid.SetRow(body, 1);
        grid.Children.Add(body);
        return grid;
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
        foreach (string _ in desks) deskButtons.ColumnDefinitions.Add(new());
        var top = new StackPanel
        {
            Spacing = 10,
            Children = {
                deskButtons, Caption("Ctrl+1 / 2 / 3 switches contexts without opening apps. Drop one trusted .exe to review."),
                Row(new FontIcon { Glyph = "\uE721", FontSize = 16 }, savedSearch, allSaved), savedStatus
            }
        };
        var library = new Grid { ColumnSpacing = 14 };
        library.ColumnDefinitions.Add(new());
        library.ColumnDefinitions.Add(new());
        library.Children.Add(saved);
        var scroll = new ScrollViewer { Content = Card(inspector) };
        Grid.SetColumn(scroll, 1);
        library.Children.Add(scroll);
        hideButton = ActionButton("Hide to tray", HideOrRetryAsync);
        AddPage("Quick access", "\uE74C", TrayPage(top, library), () => LoadSavedAsync(),
            ToolBar(hideButton, ActionButton("Add .exe…", PickToolAsync, true)));

        var discovery = new StackPanel
        {
            Spacing = 10,
            Children = {
                Card(Note("Scan now checks visible app paths, familiar process names and common install locations once. No window titles or other tray icons are read. Nothing is saved until you review and add a tool.")),
                discoverSearch, scanStatus
            }
        };
        AddPage("Find tools", "\uE721", TrayPage(discovery, discovered), () => CandidatesAsync(false), ToolBar(
            ActionButton("Forget results", async () =>
            {
                await CallAsync(new { op = "forgetScan" });
                discoverSearch.Text = "";
                await CandidatesAsync(false);
            }),
            ActionButton("Scan now", RequestScanAsync, true)));

        var settings = new StackPanel
        {
            Spacing = 14,
            Children = {
                Card(new StackPanel { Spacing = 10, Children = {
                    Heading("Notification area"), iconStatus,
                    Note("Click the Rusty Tray icon to search, or right-click it to switch contexts, show a utility or exit. Windows may place it in the overflow menu. Closing this window exits Tray."),
                    ActionButton("Retry icon", () => { InstallIcon(); return Task.CompletedTask; })
                }}),
                Card(new StackPanel { Spacing = 10, Children = {
                    Heading("Privacy and launch safety"),
                    Note("Names, paths, contexts and the active context are stored unencrypted in a separate preview profile. No background scanning or automatic startup. Show matches full executable paths. Launch always asks before starting a local .exe with no arguments or elevation request.")
                }})
            }
        };
        AddPage("Tray icon", "\uE713", new ScrollViewer { Content = settings });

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
        iconStatus.Text = available ? "Registered · right-click the icon for quick access." : "Windows could not register the icon. The window stays visible.";
        if (hideButton != null) hideButton.Content = available ? "Hide to tray" : "Retry icon";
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
        var menu = new List<NotificationIcon.Choice> { new("Search Tray…", "search"), new("", "-") };
        deskButtons.Children.Clear();
        foreach (var desk in data.GetProperty("contexts").EnumerateArray())
        {
            string name = Value(desk, "name");
            var button = ActionButton($"{name}    {Value(desk, "count")}", () => SwitchAsync(name), name == active);
            button.HorizontalAlignment = HorizontalAlignment.Stretch;
            button.Height = 44;
            Grid.SetColumn(button, deskButtons.Children.Count);
            deskButtons.Children.Add(button);
            menu.Add(new(name, "switch", name, name == active));
        }
        var quick = data.GetProperty("menu");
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
                var labels = new StackPanel { Spacing = 3, Margin = new Thickness(0, 9, 0, 9) };
                labels.Children.Add(Label(name));
                labels.Children.Add(Caption(Membership(tool)));
                var row = new ListViewItem
                {
                    Tag = tool, HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Content = Row(new FontIcon { Glyph = "\uECAA", FontSize = 18 }, labels,
                        ActionButton("Show", () => ShowOrLaunchAsync(path, true)))
                };
                AutomationProperties.SetName(row, $"{name}, {Membership(tool)}");
                saved.Items.Add(row);
            }
            if (saved.Items.Count != 0)
            {
                saved.SelectedIndex = index;
                saved.ScrollIntoView(saved.SelectedItem);
            }
            savedStatus.Text = $"{saved.Items.Count} shown   ·   {Value(data, "count")} saved   ·   {active} menu";
        }
        finally { updatingTools = false; }
        ShowSelectedTool();
    }

    private void ShowSelectedTool()
    {
        inspector.Children.Clear();
        if (SelectedTool is not JsonElement tool)
        {
            inspector.Children.Add(Heading("No matching utilities"));
            inspector.Children.Add(Note("Clear your search, switch to All saved or add a trusted executable. Find tools can suggest utilities on demand."));
            inspector.Children.Add(ActionButton("Find tools", () => { GoTo(1); return Task.CompletedTask; }));
            return;
        }
        string path = Value(tool, "path");
        var title = Heading(Value(tool, "name"));
        title.TextWrapping = TextWrapping.Wrap;
        inspector.Children.Add(title);
        inspector.Children.Add(Caption(Membership(tool)));
        inspector.Children.Add(Note(path));
        inspector.Children.Add(ToolBar(ActionButton("Show", () => ShowOrLaunchAsync(path, true), true),
            ActionButton("Launch…", () => ShowOrLaunchAsync(path, false))));
        inspector.Children.Add(Note("Show tries to bring an existing window forward. Launch can start another instance."));
        inspector.Children.Add(ToolBar(ActionButton("Edit", () => EditToolAsync(tool, true)),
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
        var error = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var assigned = tool.GetProperty("desks").EnumerateArray().Select(item => item.GetBoolean()).ToArray();
        var options = desks.Select((desk, i) => new CheckBox { Content = desk, IsChecked = assigned[i] }).ToArray();
        var fields = new StackPanel
        {
            Spacing = 8, Children = {
                name, Caption("Executable"), path, ActionButton("Choose another .exe…", async () =>
                {
                    if (await OpenFileAsync(".exe") is string replacement) path.Text = replacement;
                }),
                Heading("Contexts"), options[0], options[1], options[2], error
            }
        };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = editing ? "Edit utility" : "Add utility", CloseButtonText = "Cancel", PrimaryButtonText = "Save",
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
            catch (PreviewException ex) { args.Cancel = true; error.Text = ex.Message; }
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

    private async Task CandidatesAsync(bool scan)
    {
        int ticket = ++scanTicket;
        if (scan) scanStatus.Text = "Checking local utilities…";
        var result = await TrayActionAsync(new { op = scan ? "scan" : "candidates", requested = scan, query = discoverSearch.Text });
        if (ticket != scanTicket) return;
        discovered.Items.Clear();
        foreach (var resultRow in result.GetProperty("items").EnumerateArray())
        {
            var tool = resultRow.GetProperty("tool");
            bool existing = resultRow.GetProperty("saved").GetBoolean();
            var text = new StackPanel { Spacing = 4, Margin = new Thickness(0, 8, 0, 8) };
            text.Children.Add(Label($"{Value(tool, "name")}   ·   {Value(resultRow, "source")}"));
            text.Children.Add(Note(Value(tool, "path")));
            text.Children.Add(Caption(Membership(tool)));
            discovered.Items.Add(new ListViewItem
            {
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Content = Row(new FontIcon { Glyph = "\uECAA" }, text, ActionButton(existing ? "Edit saved" : "Review…", () => EditToolAsync(tool, existing)))
            });
        }
        scanStatus.Text = result.GetProperty("scanned").GetBoolean()
            ? $"{discovered.Items.Count} matches · evidence at scan time, not necessarily a tray icon"
            : "No scan yet. Choose Scan now to begin.";
        var warnings = result.GetProperty("warnings").EnumerateArray().Select(w => w.ToString()).ToArray();
        if (warnings.Length != 0) Notify(string.Join("  ", warnings), InfoBarSeverity.Warning);
    }

    partial void OnPreviewClosed()
    {
        findTimer.Stop();
        notification?.Dispose();
    }
}
