// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The widgets the views are built from (DESIGN.md §4.4 `widgets`). Each draws with the
//! [`Theme`](crate::theme::Theme)'s styles.

mod dialog;
mod help_bar;
mod overlay;
mod pane_frame;
mod player;
mod progress;
mod quick_find;
mod rich_list;
mod tab_bar;
mod tag_form;
#[cfg(test)]
mod tests;
mod text_field;

pub use dialog::{Answer, ConfirmDialog, PromptDialog};
pub use help_bar::{HelpBar, NARROW_ITEMS, NARROW_WIDTH};
pub use overlay::{OverlayFrame, centered};
pub use pane_frame::{Borders, Pane, PaneFrame};
pub use player::{NowPlaying, PlayerLayout, PlayerPanel, TimeRight};
pub use progress::{ProgressBar, ProgressStyle};
pub use quick_find::{QuickFind, highlighted, put_found};
pub use rich_list::{ListClick, ListRow, ListState, RichList, RowContext};
pub use tab_bar::{Tab, TabBar, TabStatus};
pub use tag_form::{FormAnswer, Original, Reach, TagForm};
pub use text_field::{Edit, TextField, TextFieldWidget};
