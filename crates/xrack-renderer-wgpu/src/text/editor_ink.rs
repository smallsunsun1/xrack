//! Retain a small moving window of display commands. A new line array
//! invalidates the entire window, including same-size style or font edits.
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Weak},
};
use xrack_layout::{Rect, TextAreaLayout};
use xrack_painter::{Canvas, TextInk, TextInkStart, renderer::WGPURenderer};
use xrack_runtime::Color;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ROWS: usize = 384;
const MAX_LINE_BYTES: usize = 96 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorInkStats {
    pub replayed: u64,
    pub recorded: u64,
    pub retained_bytes: usize,
}

#[derive(PartialEq)]
pub(crate) struct Appearance {
    pub area: Rect,
    pub horizontal: f32,
    pub foreground: Color,
    pub link: Color,
    pub enabled: bool,
    pub size: f32,
}

struct Entry {
    at: f32,
    commands: TextInk,
}

#[derive(Default)]
pub(crate) struct Lines {
    disabled: bool,
    owner: Option<Weak<[Range<usize>]>>,
    appearance: Option<Appearance>,
    lines: HashMap<usize, Entry>,
    stats: EditorInkStats,
}

impl super::TextSystem {
    /// Switch off command replay for reference frames and diagnostics.
    #[doc(hidden)]
    pub fn set_editor_ink_enabled(&self, enabled: bool) {
        let mut cache = self.editor_ink.borrow_mut();
        cache.disabled = !enabled;
        if !enabled {
            cache.clear();
        }
    }

    #[doc(hidden)]
    pub fn editor_ink_stats(&self) -> EditorInkStats {
        self.editor_ink.borrow().stats
    }
}

impl Lines {
    pub(crate) fn clear(&mut self) {
        self.owner = None;
        self.appearance = None;
        self.lines.clear();
        self.stats.retained_bytes = 0;
    }

    pub(crate) fn begin(
        &mut self,
        layout: &TextAreaLayout,
        visible: Range<usize>,
        appearance: Appearance,
    ) -> bool {
        if self.disabled || visible.is_empty() || visible.len() > MAX_ROWS {
            self.clear();
            return false;
        }
        let current = Arc::downgrade(&layout.lines);
        if self
            .owner
            .as_ref()
            .is_none_or(|owner| !Weak::ptr_eq(owner, &current))
            || self.appearance.as_ref() != Some(&appearance)
        {
            self.clear();
            self.owner = Some(current);
            self.appearance = Some(appearance);
        } else {
            // Retain half a viewport on each side for direction reversals.
            let extra = (visible.len() / 2).min((MAX_ROWS - visible.len()) / 2);
            let keep = visible.start.saturating_sub(extra)..visible.end.saturating_add(extra);
            self.lines.retain(|i, entry| {
                if keep.contains(i) {
                    true
                } else {
                    self.stats.retained_bytes -= entry.commands.bytes();
                    false
                }
            });
        }
        true
    }

    pub(crate) fn replay(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        index: usize,
        y: f32,
    ) -> bool {
        let Some(entry) = self.lines.get(&index) else {
            return false;
        };
        if canvas.replay_text_ink(&entry.commands, entry.at - y) {
            self.stats.replayed = self.stats.replayed.saturating_add(1);
            true
        } else {
            if let Some(entry) = self.lines.remove(&index) {
                self.stats.retained_bytes -= entry.commands.bytes();
            }
            false
        }
    }

    pub(crate) fn record(
        &mut self,
        canvas: &Canvas<WGPURenderer>,
        index: usize,
        y: f32,
        start: TextInkStart,
    ) {
        let budget = (MAX_BYTES - self.stats.retained_bytes).min(MAX_LINE_BYTES);
        if let Some(commands) = canvas.finish_text_ink(start, budget) {
            self.stats.recorded = self.stats.recorded.saturating_add(1);
            self.stats.retained_bytes += commands.bytes();
            self.lines.insert(index, Entry { at: y, commands });
        }
    }
}
