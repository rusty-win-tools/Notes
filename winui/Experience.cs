using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Book(ulong Id, string Name)
    {
        public override string ToString() => Name;
    }

    private readonly TextBox search = new() { PlaceholderText = "Search all words  (Ctrl+F)" };
    private readonly ComboBox scope = Choice("Show notes", "All notes", "Pinned", "Trash");
    private readonly ComboBox sort = Choice("Sort", "Edited", "Title", "Created");
    private readonly Button byBook = new() { Content = "All books", HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly HashSet<ulong> bookFilter = [];
    private readonly ComboBox byTag = Choice("Filter by tag");
    private readonly ListView notes = new() { IsItemClickEnabled = true };
    private readonly ListView books = new();
    private readonly TextBox notebookName = new() { Header = "Notebook name", MaxLength = 48, PlaceholderText = "New notebook" };
    private readonly TextBlock count = Caption("Opening library…");
    private readonly TextBlock summary = Caption("");
    private readonly ProgressBar capacity = new() { Maximum = 12 * 1024 * 1024 };
    private readonly Border empty = new() { VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock saveStatus = Caption("");
    private readonly TextBlock noteInfo = Caption("");
    private readonly Button outsideFilters = new() { Content = "Outside filters · Show all", Visibility = Visibility.Collapsed };
    private readonly TextBox subject = new() { PlaceholderText = "Untitled note", FontSize = 18, MaxLength = 160 };
    private readonly TextBox tags = new() { PlaceholderText = "Tags, separated by commas", MaxLength = 256 };
    private readonly ComboBox destination = Choice("Move to notebook");
    private readonly CheckBox pin = new() { Content = "Pinned" };
    private readonly TextBox body = new()
    {
        AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, PlaceholderText = "Write your note…",
        VerticalAlignment = VerticalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Top,
        FontSize = 16, Padding = new Thickness(14), IsSpellCheckEnabled = true
    };
    private readonly DispatcherTimer autosave = new() { Interval = TimeSpan.FromMilliseconds(350) };
    private readonly DispatcherTimer lookup = new() { Interval = TimeSpan.FromMilliseconds(250) };
    private readonly Grid editor = new() { RowSpacing = 10 };
    private readonly Border editorCard = new() { Style = StyleFor("Card"), Visibility = Visibility.Collapsed };
    private Button[] editCommands = [], trashCommands = [];
    private readonly SemaphoreSlim writes = new(1, 1);
    private TextBox? lastEditor;
    private ulong? current;
    private long revision, saved;
    private bool binding, switching, trashed;
    private string? lastError;
    private long firstEdit;
    private bool Dirty => revision != saved;
    private string Scope => scope.SelectedIndex switch { 1 => "pinned", 2 => "trash", _ => "all" };
    private string SortName => sort.SelectedIndex switch { 1 => "title", 2 => "created", _ => "recent" };
    private ulong? SelectedBook => bookFilter.Count == 1 ? bookFilter.Single() : null;
    private string? SelectedTag => byTag.SelectedIndex > 0 ? byTag.SelectedItem as string : null;

    private static ComboBox Choice(string name, params string[] options)
    {
        var combo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch, MinWidth = 0 };
        AutomationProperties.SetName(combo, name);
        foreach (string option in options) combo.Items.Add(option);
        if (options.Length != 0) combo.SelectedIndex = 0;
        return combo;
    }

    private static TextBlock Hint(string text)
    {
        var hint = Caption(text);
        hint.TextWrapping = TextWrapping.Wrap;
        hint.TextTrimming = TextTrimming.None;
        return hint;
    }

    private static Grid WithAction(FrameworkElement first, FrameworkElement last)
    {
        var grid = new Grid { ColumnSpacing = 8 };
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.Children.Add(first);
        Grid.SetColumn(last, 1);
        grid.Children.Add(last);
        return grid;
    }

    private static void StackRows(Grid grid, int stretch, params FrameworkElement[] controls)
    {
        for (int i = 0; i < controls.Length; i++)
        {
            grid.RowDefinitions.Add(new RowDefinition { Height = i == stretch ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
            Grid.SetRow(controls[i], i);
            grid.Children.Add(controls[i]);
        }
    }

    private void BuildPages()
    {
        AutomationProperties.SetName(search, "Search notes");
        AutomationProperties.SetName(notes, "Matching notes");
        AutomationProperties.SetName(books, "Notebooks");
        AutomationProperties.SetName(byBook, "Filter by one or more notebooks");
        AutomationProperties.SetName(subject, "Note title");
        AutomationProperties.SetName(tags, "Tags");
        AutomationProperties.SetName(body, "Note text");
        ToolTipService.SetToolTip(pin, "Pin or unpin (Ctrl+P)");
        ToolTipService.SetToolTip(destination, "Move to notebook");
        ToolTipService.SetToolTip(sort, "Sort notes by");
        ToolTipService.SetToolTip(tags, "Separate tags with commas");
        notes.ItemContainerStyle = books.ItemContainerStyle = StyleFor("ResultItem");
        ScrollViewer.SetVerticalScrollBarVisibility(body, ScrollBarVisibility.Auto);
        var reset = ActionButton("Reset", () => SwitchAsync(async () => { Reset(); await RefreshAsync(); }));
        reset.Style = StyleFor("SubtleButtonStyle");
        ToolTipService.SetToolTip(reset, "Reset search, filters and sort");
        count.VerticalAlignment = VerticalAlignment.Center;
        var sidebar = new Grid { RowSpacing = 8 };
        StackRows(sidebar, 4, search, RustyUi.Cells((scope, 1), (sort, 1)), RustyUi.Cells((byBook, 1), (byTag, 1)),
            WithAction(count, reset), notes);

        editCommands = [ActionButton("Save", SaveNoteAsync), ActionButton("Trash", () => ChangeStateAsync("trash"))];
        trashCommands = [ActionButton("Restore", () => ChangeStateAsync("restore"), true),
            ActionButton("Delete forever", () => ChangeStateAsync("purge"))];
        ToolTipService.SetToolTip(editCommands[0], "Save now or retry (Ctrl+S)");
        var more = new Button { Content = "More" };
        AutomationProperties.SetName(more, "More note actions");
        var menu = new MenuFlyout();
        void Menu(string label, Func<Task> action)
        {
            var item = new MenuFlyoutItem { Text = label };
            item.Click += async (_, _) => await GuardAsync(action);
            menu.Items.Add(item);
        }
        Menu("Undo typing", () => UndoAsync(false));
        Menu("Redo typing", () => UndoAsync(true));
        menu.Items.Add(new MenuFlyoutSeparator());
        Menu("Export note…", ExportAsync);
        Menu("Save separate library copy…", BackupAsync);
        menu.Items.Add(new MenuFlyoutSeparator());
        Menu("Discard unsaved edits", async () =>
        {
            if (current is not ulong id || !Dirty) return;
            await SwitchAsync(async () =>
            {
                if (await ConfirmAsync("Discard unsaved edits?", "Reopen the last saved note. Pending changes will be lost.", "Discard"))
                    await SelectAsync(id);
                else if (Dirty) autosave.Start();
            }, save: false);
        });
        more.Flyout = menu;
        outsideFilters.Click += async (_, _) => await GuardAsync(() => SwitchAsync(async () =>
        {
            Reset();
            await RefreshAsync(current);
        }));
        saveStatus.Margin = new Thickness(0, 8, 0, 0);
        StackRows(editor, 2, WithAction(subject, pin), RustyUi.Pair(destination, tags, 400, .8), body,
            RustyUi.Toolbar(noteInfo, outsideFilters), RustyUi.Toolbar([.. editCommands, .. trashCommands, more, saveStatus]));
        empty.Child = RustyUi.Empty("\uE8F1", "Opening library…", "Loading your local notes.");
        var library = Card(sidebar);
        editorCard.Child = editor;
        var sheet = new Grid { Children = { empty, editorCard } };
        library.Padding = new Thickness(12);
        const double split = 680;
        var page = new ScrollViewer { Content = RustyUi.Pair(library, sheet, split, .56) };
        page.SizeChanged += (_, e) =>
        {
            // Constrain the list and text box independently so each keeps its own scroll position.
            sheet.Height = Math.Max(392, e.NewSize.Height);
            library.Height = e.NewSize.Width < split ? 310 : sheet.Height;
        };
        AddPage("Notes", "\uE70B", page, () => SwitchAsync(() => RefreshAsync(current)),
            RustyUi.Toolbar(ActionButton("Details", StorageAsync), ActionButton("Import", () => ImportAsync()), ActionButton("New note", NewAsync, true)));
        AddPage("Notebooks", "\uE8F1", NotebookPage(), () => SwitchAsync(() => RefreshAsync(current)),
            commands: ActionButton("Details", StorageAsync));
        ReceivePathsAsync = paths => switching
            ? throw new InvalidOperationException("Finish opening or saving the current note before importing files.")
            : ImportAsync(paths);
        Root.AllowDrop = true;
        Root.DragOver += (_, e) =>
        {
            if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            e.Handled = true;
            e.AcceptedOperation = switching || hostDialog || hostCheckingClose ? DataPackageOperation.None : DataPackageOperation.Copy;
            e.DragUIOverride.Caption = "Review files as new notes";
        };
        Root.Drop += async (_, e) =>
        {
            if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            e.Handled = true;
            if (switching || hostDialog || hostCheckingClose) return;
            var deferral = e.GetDeferral();
            string[]? paths = null;
            try { await GuardAsync(async () => paths = (await e.DataView.GetStorageItemsAsync()).Select(f => f.Path).ToArray()); }
            finally { deferral.Complete(); }
            if (paths != null) await GuardAsync(() => ImportAsync(paths));
        };

        notes.ItemClick += async (_, e) =>
        {
            if (e.ClickedItem is ListViewItem { Tag: ulong id })
            {
                await GuardAsync(() => SwitchAsync(() => SelectAsync(id)));
                if (current == id && page.ActualWidth < split) sheet.StartBringIntoView();
            }
        };
        subject.TextChanging += (_, _) => Changed();
        tags.TextChanging += (_, _) => Changed();
        body.TextChanging += (_, _) => Changed();
        foreach (var box in new[] { subject, body, tags })
            box.GotFocus += (_, _) => lastEditor = box;
        body.BeforeTextChanging += (_, e) =>
        {
            if (binding) return;
            if (Encoding.UTF8.GetByteCount(e.NewText.ReplaceLineEndings("\n")) > 256 * 1024 ||
                e.NewText.Any(c => c < ' ' && c is not ('\r' or '\n' or '\t')))
            {
                e.Cancel = true;
                Notify("Use plain text up to 256 KiB per note. This edit was not applied.", InfoBarSeverity.Warning);
            }
        };
        destination.SelectionChanged += (_, _) => Changed();
        pin.Checked += (_, _) => Changed();
        pin.Unchecked += (_, _) => Changed();
        subject.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Enter) { body.Focus(FocusState.Keyboard); e.Handled = true; }
        };
        foreach (var combo in new[] { scope, sort, byTag }) combo.SelectionChanged += (_, _) => SearchSoon();
        byBook.Click += async (_, _) => await GuardAsync(() => SwitchAsync(FilterBooksAsync));
        search.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Escape) { e.Handled = true; search.Text = ""; }
        };
        search.TextChanging += (_, _) => SearchSoon();
        lookup.Tick += async (_, _) =>
        {
            if (switching) return;
            lookup.Stop();
            await GuardAsync(() => SwitchAsync(() => RefreshAsync()));
        };
        autosave.Tick += async (_, _) => { autosave.Stop(); await GuardAsync(SaveNoteAsync); };
        void Shortcut(VirtualKey key, Func<Task> action, bool shift = false)
        {
            var accelerator = new KeyboardAccelerator
            {
                Key = key, Modifiers = VirtualKeyModifiers.Control | (shift ? VirtualKeyModifiers.Shift : VirtualKeyModifiers.None)
            };
            accelerator.Invoked += async (_, e) =>
            {
                if (hostDialog || switching || hostCheckingClose) return;
                e.Handled = true;
                await GuardAsync(action);
            };
            Root.KeyboardAccelerators.Add(accelerator);
        }
        Shortcut(VirtualKey.S, SaveNoteAsync);
        Shortcut(VirtualKey.N, NewAsync);
        Shortcut(VirtualKey.N, () => SwitchAsync(async () =>
        {
            GoTo(1);
            await RefreshAsync(current);
            notebookName.Text = "";
            notebookName.Focus(FocusState.Keyboard);
        }), true);
        Shortcut(VirtualKey.F, () => { GoTo(0); search.Focus(FocusState.Keyboard); search.SelectAll(); return Task.CompletedTask; });
        Shortcut(VirtualKey.I, () => ImportAsync());
        Shortcut(VirtualKey.E, ExportAsync);
        Shortcut(VirtualKey.PageUp, () => StepAsync(-1));
        Shortcut(VirtualKey.PageDown, () => StepAsync(1));
        Shortcut(VirtualKey.P, () =>
        {
            if (current != null && !trashed && hostIndex == 0) pin.IsChecked = pin.IsChecked != true;
            return Task.CompletedTask;
        });
        CanClosePreviewAsync = async () =>
        {
            if (switching) return false;
            if (Dirty)
            {
                try { await SwitchAsync(() => Task.CompletedTask); }
                catch (PreviewException) { await StorageAsync(); }
            }
            return !Dirty;
        };
    }

    private FrameworkElement NotebookPage()
    {
        books.MaxHeight = 360;
        Task NameAsync(bool rename) => SwitchAsync(async () =>
        {
            ulong? id = rename ? (books.SelectedItem as Book)?.Id ?? throw new InvalidOperationException("Select a notebook to rename.") : null;
            var result = await CallAsync(new { op = "notebook", id, name = notebookName.Text });
            await RefreshAsync(current);
            books.SelectedItem = books.Items.OfType<Book>().FirstOrDefault(b => b.Id == result.GetProperty("id").GetUInt64());
            books.ScrollIntoView(books.SelectedItem);
        });
        var rename = new Button { Content = "Rename", IsEnabled = false };
        var open = new Button { Content = "Open notes", IsEnabled = false };
        var remove = new Button { Content = "Remove empty", IsEnabled = false };
        books.SelectionChanged += (_, _) =>
        {
            var selected = books.SelectedItem as Book;
            notebookName.Text = selected?.Name ?? "";
            open.IsEnabled = selected != null;
            rename.IsEnabled = remove.IsEnabled = selected is { Id: not 1 };
        };
        rename.Click += async (_, _) => await GuardAsync(() => NameAsync(true));
        open.Click += async (_, _) => await GuardAsync(() => SwitchAsync(async () =>
        {
            if (books.SelectedItem is not Book book) return;
            Reset();
            bookFilter.Add(book.Id);
            GoTo(0);
            await RefreshAsync();
        }));
        remove.Click += async (_, _) => await GuardAsync(() => SwitchAsync(async () =>
        {
            if (books.SelectedItem is not Book book) return;
            if (!await ConfirmAsync("Remove notebook?", $"Remove “{book.Name}”? Only empty notebooks can be removed.", "Remove")) return;
            await CallAsync(new { op = "removeNotebook", id = book.Id, confirmed = true });
            Reset();
            await RefreshAsync(current);
        }));
        var manage = Card(new StackPanel { Spacing = 10, Children =
        {
            Heading("Your library"), books, RustyUi.Toolbar(open, remove),
            Hint("Inbox is permanent. To remove another notebook, move its notes first, including any in Trash.")
        } });
        var name = Card(new StackPanel { Spacing = 10, Children =
        {
            notebookName, RustyUi.Toolbar(ActionButton("Create", () => NameAsync(false), true), rename),
            Hint("Select a notebook to rename it. Move notes with the picker below each note title.")
        } });
        summary.TextWrapping = TextWrapping.Wrap;
        AutomationProperties.SetName(capacity, "Note storage used");
        var copy = Card(new StackPanel { Spacing = 10, Children =
        {
            Heading("Back up all notebooks"), summary, capacity,
            Hint("Includes tags, pins and Trash. Copies are unencrypted and never replace an existing file."),
            ActionButton("Save separate copy", BackupAsync)
        } });
        return new ScrollViewer { Content = RustyUi.Pair(manage, new StackPanel { Spacing = 12, Children = { name, copy } }, 630) };
    }

    private Task BackupAsync() => SwitchAsync(SaveCopyAsync, save: false);

    private async Task SaveCopyAsync()
    {
        if (await ChooseCopyAsync("Notes backup", ".json") is not string path) return;
        await CallAsync(new { op = "backup", path, edit = Dirty ? Edit() : null });
        Notify("Saved a separate, unencrypted library copy. The live library was not changed.", InfoBarSeverity.Success);
    }

    private Task StorageAsync() => SwitchAsync(async () =>
    {
        var profile = await CallAsync(new { op = "profile" });
        bool ready = profile.GetProperty("ready").GetBoolean();
        var content = new StackPanel { Spacing = 9 };
        void Explain(string text) => content.Children.Add(new TextBlock
            { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true });
        if (lastError != null)
        {
            Explain(lastError);
            if (Dirty) Explain("Keep Notes open to retry. After saving a separate copy, use More → Discard unsaved edits to return to the last saved note.");
        }
        else if (ready) Explain(Dirty ? "This note has pending edits." : "No pending edits.");
        foreach (var (label, key) in new[] { ("Live library", "file"), ("Previous verified copy", "previous") })
        {
            var path = new TextBlock { Text = profile.GetProperty(key).ToString(), TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
            content.Children.Add(RustyUi.Inset(new StackPanel { Spacing = 4, Children = { Caption(label), path } }));
        }
        Explain("These files are not encrypted. A separate copy includes pending edits, all notebooks and Trash. Keep it outside the live folder.");
        var result = await PromptAsync(new ContentDialog
        {
            Title = "Library details", Content = new ScrollViewer { Content = content, MaxHeight = 350 },
            PrimaryButtonText = Dirty ? "Retry save" : ready ? "Reload library" : "Try again",
            SecondaryButtonText = ready ? "Save separate copy" : "", CloseButtonText = "Close"
        });
        if (result == ContentDialogResult.Secondary) await SaveCopyAsync();
        if (result != ContentDialogResult.Primary) return;
        if (Dirty) await SaveNoteAsync();
        else await RefreshAsync(current, reload: true);
    }, save: false);

    private void Reset()
    {
        binding = true;
        lookup.Stop();
        search.Text = "";
        scope.SelectedIndex = sort.SelectedIndex = 0;
        bookFilter.Clear();
        if (byTag.Items.Count > 0) byTag.SelectedIndex = 0;
        binding = false;
    }

    private async Task<ContentDialogResult> PromptAsync(ContentDialog prompt)
    {
        if (hostDialog || hostClosing) return ContentDialogResult.None;
        hostDialog = true;
        try { prompt.XamlRoot = Root.XamlRoot; prompt.RequestedTheme = Root.RequestedTheme; return await prompt.ShowAsync(); }
        finally { hostDialog = false; }
    }

    private async Task FilterBooksAsync()
    {
        var options = new StackPanel();
        foreach (Book book in books.Items.OfType<Book>())
            options.Children.Add(new CheckBox { Content = book.Name, Tag = book.Id, IsChecked = bookFilter.Contains(book.Id) });
        var answer = await PromptAsync(new ContentDialog
        {
            Title = "Include notebooks", PrimaryButtonText = "Apply", SecondaryButtonText = "All books",
            CloseButtonText = "Cancel", Content = new ScrollViewer { MaxHeight = 320, Content = options }
        });
        if (answer == ContentDialogResult.None) return;
        bookFilter.Clear();
        if (answer == ContentDialogResult.Primary)
            foreach (var box in options.Children.Cast<CheckBox>().Where(o => o.IsChecked == true))
                bookFilter.Add((ulong)box.Tag);
        await RefreshAsync(current);
    }

    private Task UndoAsync(bool redo)
    {
        var editor = lastEditor ?? body;
        if (switching || trashed || current == null) return Task.CompletedTask;
        editor.Focus(FocusState.Programmatic);
        if (redo) editor.Redo();
        else editor.Undo();
        return Task.CompletedTask;
    }

    private Task StepAsync(int step) => SwitchAsync(async () =>
    {
        int index = notes.SelectedIndex + step;
        if (hostIndex != 0 || index < 0 || index >= notes.Items.Count) return;
        var item = (ListViewItem)notes.Items[index];
        await SelectAsync((ulong)item.Tag);
        notes.ScrollIntoView(item);
    });

    private void SearchSoon()
    {
        if (binding) return;
        lookup.Stop();
        lookup.Start();
    }

    private void Changed()
    {
        if (binding || current == null || trashed) return;
        revision++;
        saveStatus.Text = "Pending edits";
        Title = "*Unsaved note — Rusty Notes";
        if (!autosave.IsEnabled) firstEdit = Environment.TickCount64;
        if (Environment.TickCount64 - firstEdit < 1500) autosave.Stop();
        autosave.Start();
    }

    private object Edit() => new
    {
        id = current, title = subject.Text, body = body.Text, tags = tags.Text,
        book = (destination.SelectedItem as Book)?.Id, pinned = pin.IsChecked == true
    };

    private static string Date(long milliseconds, string format = "g") => milliseconds is >= -62135596800000 and <= 253402300799999
        ? DateTimeOffset.FromUnixTimeMilliseconds(milliseconds).LocalDateTime.ToString(format) : "unknown";

    private void DescribeNote(long time)
    {
        int words = 0;
        bool inWord = false;
        foreach (char letter in body.Text)
        {
            bool previous = inWord;
            inWord = !char.IsWhiteSpace(letter);
            if (inWord && !previous) words++;
        }
        noteInfo.Text = $"{words:N0} {(words == 1 ? "word" : "words")}  ·  {(trashed ? "Trashed" : "Edited")} {Date(time)}";
    }

    private void ShowTags(JsonElement choices, string? tag)
    {
        byTag.Items.Clear();
        byTag.Items.Add("All tags");
        byTag.SelectedIndex = 0;
        foreach (var option in choices.EnumerateArray()) byTag.Items.Add(option.ToString());
        if (tag == null) return;
        if (!byTag.Items.Contains(tag)) byTag.Items.Add(tag);
        byTag.SelectedItem = tag;
    }

    // Move just the edited result; rebinding the editor here would reset its caret and undo history.
    private void UpdateResults(JsonElement result)
    {
        binding = true;
        try
        {
            ShowTags(result.GetProperty("tags"), SelectedTag);
            long time = result.GetProperty("time").GetInt64();
            DescribeNote(time);
            var position = result.GetProperty("position");
            bool shown = position.ValueKind == JsonValueKind.Number;
            var row = notes.Items.OfType<ListViewItem>().FirstOrDefault(item => Equals(item.Tag, current));
            if (row != null && (!shown || notes.Items.IndexOf(row) != position.GetInt32())) notes.Items.Remove(row);
            if (shown)
            {
                row ??= new ListViewItem { Tag = current, HorizontalContentAlignment = HorizontalAlignment.Stretch };
                row.Content = NoteLabel(subject.Text, body.Text, (destination.SelectedItem as Book)?.Name ?? "", pin.IsChecked == true, time);
                if (!notes.Items.Contains(row)) notes.Items.Insert(Math.Min(notes.Items.Count, position.GetInt32()), row);
                notes.SelectedItem = row;
            }
            count.Text = $"{result.GetProperty("count")} matching";
            outsideFilters.Visibility = ShowIf(!shown);
        }
        finally { binding = false; }
    }

    private async Task SaveNoteAsync()
    {
        await writes.WaitAsync();
        try
        {
            if (!Dirty) return;
            autosave.Stop();
            var saving = revision;
            saveStatus.Text = "Saving…";
            var view = new { query = search.Text, scope = Scope, sort = SortName, books = bookFilter, tag = SelectedTag };
            var result = await CallAsync(new { op = "save", edit = Edit(), view });
            saved = saving;
            lastError = null;
            saveStatus.Text = Dirty ? "Pending edits" : "Saved locally";
            if (!Dirty) Title = "Rusty Notes";
            if (!Dirty && !lookup.IsEnabled) UpdateResults(result);
        }
        catch (PreviewException error)
        {
            lastError = error.Message;
            throw;
        }
        finally
        {
            if (saveStatus.Text == "Saving…") saveStatus.Text = "Not saved • retry or export";
            writes.Release();
        }
    }

    private async Task SwitchAsync(Func<Task> action, bool save = true)
    {
        if (switching) return;
        switching = true;
        autosave.Stop();
        SetReadOnly(true);
        try
        {
            if (save) await SaveNoteAsync();
            else { await writes.WaitAsync(); writes.Release(); }
            await action();
        }
        finally
        {
            switching = false;
            SetReadOnly(trashed);
            if (!save && Dirty) autosave.Start();
            notes.SelectedItem = notes.Items.OfType<ListViewItem>().FirstOrDefault(item => Equals(item.Tag, current));
        }
    }

    private void SetReadOnly(bool value)
    {
        body.IsReadOnly = tags.IsReadOnly = subject.IsReadOnly = value;
        pin.IsEnabled = destination.IsEnabled = !value;
    }

    private static StackPanel NoteLabel(string title, string text, string book, bool pinned, long time)
    {
        var label = new StackPanel { Spacing = 3 };
        var heading = string.IsNullOrWhiteSpace(title) ? "Untitled note" : title.Trim();
        var name = RustyUi.Cell(heading);
        name.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        label.Children.Add(pinned ? WithAction(name, RustyUi.Badge("Pinned")) : name);
        int end = Math.Min(96, text.Length);
        if (end > 0 && char.IsHighSurrogate(text[end - 1])) end--;
        string line = text[..end].ReplaceLineEndings(" ").Trim();
        if (line.Length > 0) label.Children.Add(Caption(line));
        label.Children.Add(WithAction(Caption(book), RustyUi.Cell(Date(time, "d"), numeric: true, muted: true)));
        ToolTipService.SetToolTip(label, $"{heading}\n{book}  ·  {Date(time)}");
        return label;
    }

    private async Task RefreshAsync(ulong? preferred = null, bool reload = false)
    {
        var tag = SelectedTag;
        JsonElement result;
        try
        {
            result = await CallAsync(new { op = "list", query = search.Text, scope = Scope, sort = SortName, books = bookFilter, tag,
                reload, confirmed = reload });
            lastError = null;
        }
        catch (PreviewException error)
        {
            lastError = error.Message;
            if (current == null)
            {
                count.Text = "Library unavailable";
                empty.Child = RustyUi.Empty("\uE7BA", "Could not open the library", "Choose Details to check the files and try again.");
            }
            throw;
        }
        if (result.TryGetProperty("recovery", out var reason))
        {
            await SelectAsync(null);
            notes.Items.Clear();
            books.Items.Clear();
            lastError = reason.GetString();
            empty.Child = RustyUi.Empty("\uE7BA", "Recovery required", "Restore a previous copy in Details to use this library.");
            count.Text = "Recovery required";
            if (await ConfirmAsync("Restore previous copy?", $"{reason.GetString()}\nRestore {result.GetProperty("count")} notes? A damaged original will be archived first.", "Restore"))
            {
                await CallAsync(new { op = "recover", confirmed = true });
                await RefreshAsync();
            }
            return;
        }
        ulong? selected = null;
        binding = true;
        try
        {
            capacity.Value = result.GetProperty("bytes").GetInt32();
            summary.Text = $"{result.GetProperty("total")} notes including Trash  ·  {capacity.Value / 1024.0:N1} KiB of 12 MiB";
            AutomationProperties.SetName(capacity, summary.Text);
            notes.Items.Clear();
            foreach (var n in result.GetProperty("notes").EnumerateArray())
            {
                ulong id = n.GetProperty("id").GetUInt64();
                if (selected == null || preferred == id) selected = id;
                notes.Items.Add(new ListViewItem
                {
                    Tag = id, HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Content = NoteLabel(n.GetProperty("title").ToString(), n.GetProperty("snippet").ToString(),
                        n.GetProperty("book").ToString(), n.GetProperty("pinned").GetBoolean(), n.GetProperty("time").GetInt64())
                });
            }
            count.Text = $"{notes.Items.Count} matching";
            var previousBook = (destination.SelectedItem as Book)?.Id;
            books.Items.Clear();
            destination.Items.Clear();
            foreach (var json in result.GetProperty("books").EnumerateArray())
            {
                var b = new Book(json.GetProperty("id").GetUInt64(), json.GetProperty("name").ToString());
                books.Items.Add(b);
                destination.Items.Add(b);
                if (b.Id == previousBook) destination.SelectedItem = b;
            }
            var bookLabel = bookFilter.Count switch
            {
                0 => "All books",
                1 => books.Items.OfType<Book>().FirstOrDefault(b => b.Id == SelectedBook)?.Name ?? "Choose books",
                _ => $"{bookFilter.Count} books"
            };
            byBook.Content = RustyUi.Cell(bookLabel);
            ToolTipService.SetToolTip(byBook, bookLabel);
            AutomationProperties.SetName(byBook, $"Filter by notebook: {bookLabel}");
            ShowTags(result.GetProperty("tags"), tag);
        }
        finally { binding = false; }
        await SelectAsync(selected);
    }

    private async Task SelectAsync(ulong? id)
    {
        var n = id == null ? default : await CallAsync(new { op = "get", id });
        binding = true;
        try
        {
            current = id;
            saved = revision;
            Title = "Rusty Notes";
            editorCard.Visibility = ShowIf(id != null);
            empty.Visibility = id == null ? Visibility.Visible : Visibility.Collapsed;
            if (id == null)
            {
                empty.Child = !string.IsNullOrWhiteSpace(search.Text) || bookFilter.Count > 0 || SelectedTag != null
                    ? RustyUi.Empty("\uE721", "No matching notes", "Try another search or select Reset to clear the filters.")
                    : Scope switch
                    {
                        "trash" => RustyUi.Empty("\uE74D", "Trash is empty", "Notes moved to Trash stay here until you restore or permanently delete them."),
                        "pinned" => RustyUi.Empty("\uE718", "No pinned notes", "Choose All notes and pin a note with Ctrl+P, or create one here."),
                        _ => RustyUi.Empty("\uE70B", "Start your first note", "Choose New note (Ctrl+N) or drop text or Markdown files here to import them.")
                    };
                return;
            }
            subject.Text = n.GetProperty("title").ToString();
            tags.Text = n.GetProperty("tags").ToString();
            body.Text = n.GetProperty("body").ToString();
            destination.SelectedItem = destination.Items.OfType<Book>().First(b => b.Id == n.GetProperty("book").GetUInt64());
            pin.IsChecked = n.GetProperty("pinned").GetBoolean();
            trashed = n.GetProperty("trashed").ValueKind != JsonValueKind.Null;
            outsideFilters.Visibility = ShowIf(!notes.Items.OfType<ListViewItem>().Any(row => Equals(row.Tag, current)));
            DescribeNote(n.GetProperty(trashed ? "trashed" : "updated").GetInt64());
            ToolTipService.SetToolTip(noteInfo, $"Created {Date(n.GetProperty("created").GetInt64())}");
            saveStatus.Text = trashed ? "Read-only" : "Saved locally";
            foreach (var button in editCommands) button.Visibility = ShowIf(!trashed);
            foreach (var button in trashCommands) button.Visibility = ShowIf(trashed);
        }
        finally { binding = false; }
    }

    private Task NewAsync() => SwitchAsync(async () =>
    {
        var result = await CallAsync(new { op = "new", book = SelectedBook, tag = Scope == "trash" ? null : SelectedTag, scope = Scope });
        if (Scope == "trash" || hostIndex == 1) Reset();
        else
        {
            if (bookFilter.Count > 1) bookFilter.Clear();
            search.Text = "";
            lookup.Stop();
        }
        GoTo(0);
        await RefreshAsync(result.GetProperty("id").GetUInt64());
        subject.Focus(FocusState.Programmatic);
    });

    private Task ImportAsync(string[]? paths = null) => SwitchAsync(async () =>
    {
        if (paths == null)
        {
            var picker = new Microsoft.Windows.Storage.Pickers.FileOpenPicker(AppWindow.Id);
            foreach (string ext in new[] { ".txt", ".md", ".markdown", ".mkd", ".mdown" }) picker.FileTypeFilter.Add(ext);
            var files = await picker.PickMultipleFilesAsync();
            if (files == null || files.Count == 0) return;
            paths = files.Select(f => f.Path).ToArray();
        }
        if (paths.Length > 32 || !LocalInputPaths(paths))
            throw new InvalidOperationException("Choose up to 32 text or Markdown files on local drives.");
        var result = await CallAsync(new { op = "reviewImport", paths });
        var options = new StackPanel { Spacing = 5 };
        foreach (var row in result.GetProperty("rows").EnumerateArray())
        {
            int index = options.Children.Count;
            var item = new CheckBox
            {
                Tag = index, IsChecked = true, HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Content = new StackPanel { Children =
                {
                    RustyUi.Cells((RustyUi.Cell(row.GetProperty("title").ToString()), 2.4),
                        (RustyUi.Cell($"{row.GetProperty("bytes").GetInt32() / 1024.0:N1} KiB", numeric: true, muted: true), 1)),
                    Caption(row.GetProperty("sample").ToString())
                } }
            };
            ToolTipService.SetToolTip(item, paths[index]);
            options.Children.Add(item);
        }
        var target = Choice("Destination notebook");
        target.Header = "Notebook";
        foreach (var b in result.GetProperty("books").EnumerateArray())
        {
            var option = new Book(b.GetProperty("id").GetUInt64(), b.GetProperty("name").ToString());
            target.Items.Add(option);
            if (option.Id == (SelectedBook ?? 1)) target.SelectedItem = option;
        }
        var form = new StackPanel { Spacing = 8 };
        form.Children.Add(Hint("Create separate notes from these files. Originals are never changed."));
        form.Children.Add(new ScrollViewer { MaxHeight = 190, Content = options });
        var labels = new TextBox { Header = "Tags", Text = Scope == "trash" ? "" : SelectedTag ?? "", MaxLength = 256 };
        var pinned = new CheckBox { Content = "Pin imported notes", IsChecked = Scope == "pinned" };
        form.Children.Add(RustyUi.Pair(target, labels, 360));
        form.Children.Add(pinned);
        var prompt = new ContentDialog { Title = "Review import", PrimaryButtonText = "Import selected", CloseButtonText = "Cancel",
            Content = new ScrollViewer { Content = form, MaxHeight = 410 } };
        foreach (var option in options.Children.Cast<CheckBox>())
            option.Click += (_, _) => prompt.IsPrimaryButtonEnabled = options.Children.Cast<CheckBox>().Any(o => o.IsChecked == true);
        if (await PromptAsync(prompt) != ContentDialogResult.Primary)
        {
            await CallAsync(new { op = "cancelImport" });
            return;
        }
        var indices = options.Children.Cast<CheckBox>().Where(o => o.IsChecked == true).Select(o => (int)o.Tag).ToArray();
        var added = await CallAsync(new { op = "import", indices, book = ((Book)target.SelectedItem).Id,
            tag = labels.Text, scope = pinned.IsChecked == true ? "pinned" : "all", confirmed = true });
        Reset();
        bookFilter.Add(((Book)target.SelectedItem).Id);
        GoTo(0);
        await RefreshAsync(added.GetProperty("id").GetUInt64());
        Notify($"Imported {indices.Length} notes.", InfoBarSeverity.Success);
    });

    private Task ChangeStateAsync(string op) => SwitchAsync(async () =>
    {
        bool purge = op == "purge";
        if (purge && !await ConfirmAsync("Delete forever?", "This note cannot be restored from Trash. Earlier backups may retain it.", "Delete forever")) return;
        await CallAsync(new { op, id = current, confirmed = purge });
        await RefreshAsync();
    });

    // Ask for a path, not a StorageFile: Rust creates new copies without overwriting.
    private async Task<string?> ChooseCopyAsync(string name, string extension)
    {
        var picker = new Microsoft.Windows.Storage.Pickers.FileSavePicker(AppWindow.Id)
        {
            SuggestedFileName = name, DefaultFileExtension = extension
        };
        picker.FileTypeChoices.Add(extension.TrimStart('.').ToUpperInvariant(), new List<string> { extension });
        var path = (await picker.PickSaveFileAsync())?.Path;
        if (path != null && !LocalInputPaths([path])) throw new InvalidOperationException("Choose a local file.");
        return path;
    }

    private Task ExportAsync() => SwitchAsync(async () =>
    {
        if (current == null) throw new InvalidOperationException("Choose a note to export.");
        var type = Choice("File type", "Plain text (.txt)", "Markdown (.md)");
        var title = new CheckBox { Content = "Include the title above the body",
            IsChecked = body.Text.Length == 0 && !string.IsNullOrWhiteSpace(subject.Text) };
        var panel = new StackPanel { Spacing = 10, Children = { type, title, Hint("Exports do not include tags, pins or notebook metadata.") } };
        var prompt = new ContentDialog { Title = "Export note", Content = panel, PrimaryButtonText = "Choose file", CloseButtonText = "Cancel" };
        if (await PromptAsync(prompt) != ContentDialogResult.Primary) return;
        bool markdown = type.SelectedIndex == 1;
        string suggested = (await CallAsync(new { op = "suggest", title = subject.Text, markdown })).ToString();
        if (await ChooseCopyAsync(Path.GetFileNameWithoutExtension(suggested), markdown ? ".md" : ".txt") is not string path) return;
        await CallAsync(new { op = "export", path, id = current, edit = Dirty ? Edit() : null, markdown, heading = title.IsChecked == true });
        Notify("Exported a separate copy.", InfoBarSeverity.Success);
    }, save: false);

    partial void OnPreviewClosed()
    {
        autosave.Stop();
        lookup.Stop();
    }
}
