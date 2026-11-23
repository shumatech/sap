// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Help generated from the bindings (DESIGN.md §3.2, §3.12), so it never drifts from them: the
//! help bar's items and the help overlay's rows.

use super::action::{Action, KeyContext};
use super::chord::{Key, KeyChord, LabelStyle, Mods};
use super::{Binding, Keymap};

/// One help-bar item: `↑↓ move`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpItem {
    /// The keys, short (empty for a hint such as "type to narrow").
    pub keys: String,
    /// What they do.
    pub label: &'static str,
    /// Higher stays longer when the bar is too narrow.
    pub priority: u8,
}

/// A help-bar item before its keys are filled in.
struct Spec {
    actions: &'static [Action],
    label: &'static str,
    priority: u8,
}

const fn item(actions: &'static [Action], label: &'static str, priority: u8) -> Spec {
    Spec {
        actions,
        label,
        priority,
    }
}

/// The help item every bar ends with, and keeps.
const HELP: Spec = item(&[Action::Help], "help", u8::MAX);

/// The help bars (DESIGN.md §3.5–§3.7), most important first.
const GLOBAL: &[Spec] = &[
    item(&[Action::PlayPause], "play/pause", 9),
    item(&[Action::Previous, Action::Next], "prev/next", 8),
    item(&[Action::SeekBack, Action::SeekForward], "seek", 7),
    item(&[Action::VolumeDown, Action::VolumeUp], "volume", 6),
    item(&[Action::CycleRepeat], "repeat", 4),
    // `?` and 1–4 go full screen too, so it's the first to give way.
    item(&[Action::ToggleDisplay], "full screen", 3),
    item(&[Action::Quit], "quit", 5),
    HELP,
];

const LIST: &[Spec] = &[
    item(&[Action::Up, Action::Down], "move", 9),
    item(&[Action::QuickFind], "find", 4),
    HELP,
];

// A mode's bar leaves out what needs no telling (`↑↓` in a list, `←→` between panes) and what
// the help overlay has room for. What's left is ranked by how much you'd miss it: the mode's own
// verbs and what changes the whole list first, conveniences last.

const LIBRARY: &[Spec] = &[
    item(&[Action::Activate], "play", 9),
    item(&[Action::Append], "append", 8),
    item(&[Action::Prepend], "prepend", 5),
    item(&[Action::PlayNext], "play next", 6),
    item(&[Action::SwitchFocus], "filter", 7),
    item(&[Action::QuickFind], "find", 4),
    // The artists pane only.
    item(&[Action::ToggleArtists], "artists", 3),
    item(&[Action::SaveFilter], "save", 3),
    item(&[Action::EditTags], "edit", 2),
    // The tracks pane only.
    item(&[Action::FileInfo], "info", 1),
    item(&[Action::Reveal], "reveal", 1),
    item(&[Action::CycleView], "view", 2),
    HELP,
];

const QUEUE: &[Spec] = &[
    item(&[Action::Activate], "play", 9),
    item(&[Action::Delete], "remove", 8),
    item(&[Action::ClearQueue], "clear", 7),
    item(&[Action::Undo], "undo", 6),
    item(&[Action::ExtendUp, Action::ExtendDown], "select", 5),
    item(&[Action::MoveUp, Action::MoveDown], "move", 4),
    item(&[Action::PlayNext], "play next", 1),
    item(&[Action::Sort], "sort", 2),
    item(&[Action::SaveQueue], "save", 3),
    item(&[Action::Reveal], "reveal", 1),
    item(&[Action::FileInfo], "info", 1),
    HELP,
];

const PLAYLISTS: &[Spec] = &[
    item(&[Action::Activate], "play", 9),
    item(&[Action::Append], "append", 8),
    item(&[Action::Prepend], "prepend", 2),
    item(&[Action::PlayNext], "play next", 3),
    item(&[Action::FocusRight], "preview", 6),
    item(&[Action::OpenFile], "open", 7),
    item(&[Action::Rename], "rename", 4),
    item(&[Action::Delete], "remove", 5),
    HELP,
];

const PLAYLIST_PREVIEW: &[Spec] = &[
    item(&[Action::Activate], "play from here", 9),
    item(&[Action::Delete], "delete", 8),
    // A filter playlist's only.
    item(&[Action::EditLine], "edit", 7),
    // Only with something to undo.
    item(&[Action::Undo], "undo", 7),
    item(&[Action::FocusLeft], "playlists", 6),
    HELP,
];

const SETTINGS: &[Spec] = &[
    item(&[Action::PreviousValue, Action::NextValue], "change", 9),
    item(&[Action::Activate], "choose", 8),
    item(&[Action::ResetSetting], "default", 6),
    item(&[Action::Undo], "undo", 7),
    item(&[Action::QuickFind], "find", 4),
    HELP,
];

const SETTINGS_CHOOSER: &[Spec] = &[
    item(&[Action::Activate], "keep", 9),
    item(&[Action::Back], "cancel", 8),
];

const SOURCES: &[Spec] = &[
    item(&[Action::Activate], "browse", 7),
    item(&[Action::AddSource], "add", 9),
    item(&[Action::Rescan], "rescan", 8),
    item(&[Action::RescanAll], "rescan all", 5),
    item(&[Action::FullRescan], "full rescan", 1),
    item(&[Action::CancelScan], "cancel scan", 4),
    item(&[Action::MoveUp, Action::MoveDown], "priority", 3),
    item(&[Action::Rename], "rename", 2),
    item(&[Action::Delete], "remove", 6),
    HELP,
];

const PICKER: &[Spec] = &[
    item(&[Action::Up, Action::Down], "move", 9),
    item(&[Action::ParentDir, Action::EnterDir], "folders", 8),
    item(&[Action::Activate], "select", 7),
    item(&[Action::Back], "cancel", 6),
    item(&[Action::GoToPath], "path", 4),
    item(&[Action::QuickFind], "find", 5),
    item(&[Action::HomeDir], "home", 3),
    item(&[Action::ToggleHidden], "hidden", 2),
    HELP,
];

const TEXT_INPUT: &[Spec] = &[
    item(&[Action::ClearLine], "clear", 3),
    item(&[Action::DeleteWord], "delete word", 2),
];

const PROMPT: &[Spec] = &[
    item(&[Action::Submit], "accept", 9),
    item(&[Action::Back], "cancel", 8),
    item(&[Action::ClearLine], "clear", 3),
];

const PATH_PROMPT: &[Spec] = &[
    item(&[Action::Submit], "go", 9),
    item(&[Action::Complete], "complete", 8),
    item(&[Action::Back], "cancel", 7),
    item(&[Action::ClearLine], "clear", 3),
];

const FILTER: &[Spec] = &[
    item(&[Action::Submit], "back to panes", 9),
    item(&[Action::Back], "clear", 8),
    item(&[Action::Up, Action::Down], "history", 5),
    item(&[Action::ClearLine], "clear line", 3),
];

const QUICK_FIND_INPUT: &[Spec] = &[
    item(&[], "type to narrow", 9),
    item(&[Action::Up, Action::Down], "move", 8),
    item(&[Action::Submit], "keep filter", 7),
    item(&[Action::Back], "clear", 6),
];

const HELP_OVERLAY: &[Spec] = &[
    item(&[Action::Up, Action::Down], "choose", 9),
    item(&[Action::Submit], "run", 8),
    item(&[Action::Back], "close", 7),
];

const ERRORS: &[Spec] = &[
    item(&[Action::Up, Action::Down], "scroll", 9),
    item(&[Action::Back], "close", 8),
];

const FILE_INFO: &[Spec] = &[
    item(&[Action::Up, Action::Down], "scroll", 9),
    item(&[Action::Back], "close", 8),
];

const SAVE_PLAYLIST: &[Spec] = &[
    item(&[Action::Submit], "save", 9),
    item(&[Action::Up, Action::Down], "pick existing", 8),
    item(&[Action::Back], "cancel", 7),
];

const TAG_FORM: &[Spec] = &[
    item(&[Action::Submit], "save", 9),
    item(&[Action::Back], "cancel", 8),
    item(&[Action::RevertField], "original", 7),
    item(&[Action::RunCommand], "run", 6),
    item(&[Action::Up, Action::Down], "move", 5),
];

const RENAME_ARTIST: &[Spec] = &[
    item(&[Action::Submit], "rename", 9),
    item(&[Action::Back], "cancel", 8),
    item(&[Action::RunCommand], "run", 6),
    item(&[Action::ClearLine], "clear", 3),
];

const CONFIRM: &[Spec] = &[
    item(&[Action::Confirm], "confirm", 9),
    item(&[Action::Cancel], "cancel", 8),
];

const UPDATE_PLAYLIST: &[Spec] = &[
    item(&[Action::Replace], "replace", 9),
    item(&[Action::Append], "append", 8),
    item(&[Action::Cancel], "cancel", 7),
];

const STOP_EDITING: &[Spec] = &[
    item(&[Action::Discard], "discard", 9),
    item(&[Action::Cancel], "keep editing", 8),
];

const SORT_MENU: &[Spec] = &[
    item(&[], "⇧ descending", 5),
    item(&[Action::Cancel], "cancel", 9),
];

/// The help bar for each context.
const fn specs(context: KeyContext) -> &'static [Spec] {
    match context {
        KeyContext::Global => GLOBAL,
        KeyContext::List => LIST,
        KeyContext::Library
        | KeyContext::LibraryArtists
        | KeyContext::LibraryAlbums
        | KeyContext::LibraryTracks => LIBRARY,
        KeyContext::Queue => QUEUE,
        KeyContext::Playlists => PLAYLISTS,
        KeyContext::PlaylistPreview => PLAYLIST_PREVIEW,
        KeyContext::Sources => SOURCES,
        KeyContext::Settings => SETTINGS,
        KeyContext::SettingsChooser => SETTINGS_CHOOSER,
        KeyContext::Picker => PICKER,
        KeyContext::TextInput => TEXT_INPUT,
        KeyContext::Prompt => PROMPT,
        KeyContext::PathPrompt => PATH_PROMPT,
        KeyContext::Filter => FILTER,
        KeyContext::QuickFindInput => QUICK_FIND_INPUT,
        KeyContext::HelpOverlay => HELP_OVERLAY,
        KeyContext::SavePlaylist => SAVE_PLAYLIST,
        KeyContext::Confirm => CONFIRM,
        KeyContext::UpdatePlaylist => UPDATE_PLAYLIST,
        KeyContext::StopEditing => STOP_EDITING,
        KeyContext::SortMenu => SORT_MENU,
        KeyContext::Errors => ERRORS,
        KeyContext::FileInfo => FILE_INFO,
        KeyContext::TagForm => TAG_FORM,
        KeyContext::RenameArtist => RENAME_ARTIST,
    }
}

/// How many items `context`'s help bar can have.
#[cfg(test)]
pub(super) fn spec_count(context: KeyContext) -> usize {
    specs(context).len()
}

/// The help overlay's rows for one context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpGroup {
    /// The context.
    pub context: KeyContext,
    /// Its rows, in binding order.
    pub rows: Vec<HelpRow>,
}

/// One help-overlay row: every key for an action, and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpRow {
    /// The keys, long, separated by spaces (`Alt-↑ K`).
    pub keys: String,
    /// What it does.
    pub about: &'static str,
    /// What `⏎` on the row runs.
    pub action: Action,
}

impl KeyContext {
    /// The context's title in help.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::List => "Lists",
            Self::Library => "Library",
            Self::LibraryArtists => "Artists",
            Self::LibraryAlbums => "Albums",
            Self::LibraryTracks => "Tracks",
            Self::Queue => "Queue",
            Self::Playlists => "Playlists",
            Self::PlaylistPreview => "Playlist preview",
            Self::Sources => "Sources",
            Self::Settings => "Settings",
            Self::SettingsChooser => "Choosing a value",
            Self::Picker => "File picker",
            Self::TextInput => "Text fields",
            Self::Filter => "Filter",
            Self::QuickFindInput => "Quick-find",
            Self::Prompt => "Prompt",
            Self::PathPrompt => "Go to path",
            Self::HelpOverlay => "Help",
            Self::SavePlaylist => "Save playlist",
            Self::Confirm => "Confirm",
            Self::SortMenu => "Sort",
            Self::UpdatePlaylist => "Update playlist",
            Self::StopEditing => "Stop editing",
            Self::Errors => "Errors",
            Self::FileInfo => "File info",
            Self::TagForm => "Editing tags",
            Self::RenameArtist => "Renaming an artist",
        }
    }
}

impl Keymap {
    /// The help bar for `context`, in display order. An item whose actions have no keys there is
    /// left out.
    #[must_use]
    pub fn help_bar(&self, context: KeyContext, style: LabelStyle) -> Vec<HelpItem> {
        specs(context)
            .iter()
            .filter_map(|spec| {
                let keys: Vec<KeyChord> = spec
                    .actions
                    .iter()
                    .filter_map(|&action| self.first_key(context, action))
                    .collect();
                if keys.len() < spec.actions.len() {
                    return None;
                }
                Some(HelpItem {
                    keys: join_short(&keys, style),
                    label: spec.label,
                    priority: spec.priority,
                })
            })
            .collect()
    }

    /// The help overlay for `context`: its own rows, then each parent's, ending with Global. Keys
    /// a nearer context takes over, and printable keys in a text field, aren't listed.
    #[must_use]
    pub fn help_overlay(&self, context: KeyContext, style: LabelStyle) -> Vec<HelpGroup> {
        let mut seen: Vec<&Vec<KeyChord>> = Vec::new();
        let mut groups = Vec::new();
        for current in context.chain() {
            let mut rows = Vec::new();
            for binding in self.bindings.iter().filter(|b| b.context == current) {
                let keys: Vec<&Vec<KeyChord>> = binding
                    .keys
                    .iter()
                    .filter(|keys| !seen.contains(keys))
                    .filter(|keys| !(context.is_text() && keys[0].is_printable()))
                    .collect();
                if let Some(row) = row(binding, &keys, style) {
                    rows.push(row);
                }
                seen.extend(keys);
            }
            if !rows.is_empty() {
                groups.push(HelpGroup {
                    context: current,
                    rows,
                });
            }
        }
        groups
    }

    /// The first single-key binding for `action` that works in `context`.
    fn first_key(&self, context: KeyContext, action: Action) -> Option<KeyChord> {
        let binding = self.binding(context, action)?;
        binding
            .keys
            .iter()
            .filter_map(|keys| match keys.as_slice() {
                [chord] => Some(*chord),
                _ => None,
            })
            .find(|&chord| {
                !(context.is_text() && chord.is_printable())
                    && self.lookup(context, &mut Vec::new(), chord) == super::Lookup::Action(action)
            })
    }
}

fn row(binding: &Binding, keys: &[&Vec<KeyChord>], style: LabelStyle) -> Option<HelpRow> {
    if keys.is_empty() {
        return None;
    }
    let labels: Vec<String> = keys
        .iter()
        .map(|sequence| {
            let parts: Vec<String> = sequence.iter().map(|chord| chord.label(style)).collect();
            parts.join(" ")
        })
        .collect();
    Some(HelpRow {
        keys: labels.join(" "),
        about: binding.about,
        action: binding.action,
    })
}

const fn is_arrow(key: Key) -> bool {
    matches!(key, Key::Up | Key::Down | Key::Left | Key::Right)
}

/// Keys for one help-bar item: arrows with the same modifiers run together (`↑↓`, `⇧↑↓`,
/// `Alt↑↓`), anything else is spaced (`, .`).
fn join_short(keys: &[KeyChord], style: LabelStyle) -> String {
    let style = if style == LabelStyle::Long {
        LabelStyle::Short
    } else {
        style
    };
    if style != LabelStyle::Ascii
        && keys.len() > 1
        && keys.iter().all(|chord| is_arrow(chord.key))
        && keys.iter().all(|chord| chord.mods == keys[0].mods)
    {
        let mods = keys[0].mods;
        let mut text = String::new();
        if mods.contains(Mods::CTRL) {
            text.push('^');
        }
        if mods.contains(Mods::ALT) {
            text.push_str("Alt");
        }
        if mods.contains(Mods::SHIFT) {
            text.push('⇧');
        }
        for chord in keys {
            text.push_str(&KeyChord::new(chord.key).label(style));
        }
        return text;
    }
    let labels: Vec<String> = keys.iter().map(|chord| chord.label(style)).collect();
    labels.join(" ")
}
