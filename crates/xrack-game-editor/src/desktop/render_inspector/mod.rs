//! Inspect only the Studio window which requested a capture. Never pump the
//! device or block the event loop while a window worker owns the submission.
mod frame;
mod model;
#[cfg(test)]
mod tests;

use self::frame::{Cursor, Frame};
use crate::studio_ui::{RdgReport, Studio};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use xrack_renderer_wgpu::rdg::CaptureRequest;

const HISTORY: usize = 8;
const PAGE: usize = 9;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Inspector {
    open: bool,
    live: bool,
    timeout: bool,
    pending: Option<(Instant, CaptureRequest)>,
    frames: VecDeque<Frame>,
    index: usize,
    cursor: Cursor,
}

impl Inspector {
    pub(super) fn close(&mut self, ui: &mut Studio) {
        if self.open {
            *self = Self::default();
            ui.set_rdg(RdgReport::default());
        }
    }

    pub(super) fn dispatch(&mut self, ui: &mut Studio, command: &str, key: usize) {
        if command == "rdg-stages" {
            self.close(ui);
        } else if self.action(command, key) {
            ui.set_rdg(self.model());
        }
    }

    fn request(&mut self) {
        if self.pending.is_none() {
            self.timeout = false;
            self.pending = Some((Instant::now(), CaptureRequest::next("rdg-inspector")));
        }
    }

    fn pause(&mut self) {
        self.live = false;
        self.pending = None;
        self.timeout = false;
    }

    fn push(&mut self, frame: Frame) {
        if let Some(old) = self.frames.get(self.index) {
            self.cursor.follow(old, &frame);
        }
        if self.frames.len() == HISTORY {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
        self.index = self.frames.len() - 1;
    }

    fn poll(&mut self) -> bool {
        let Some((start, request)) = &mut self.pending else {
            return false;
        };
        if let Some(result) = request.take() {
            self.pending = None;
            let sequence = self.frames.back().map_or(1, |f| f.sequence + 1);
            self.push(Frame::from_report(sequence, result.json()));
            if self.live {
                self.request();
            }
        } else if start.elapsed() >= TIMEOUT {
            self.pause();
            self.timeout = true;
        } else {
            return false;
        }
        true
    }

    fn action(&mut self, command: &str, key: usize) -> bool {
        if command == "rdg-capture" && !self.live && self.pending.is_none() {
            self.open = true;
            self.request();
            return true;
        }
        if !self.open {
            return false;
        }
        match command {
            "rdg-poll" => return self.poll(),
            "rdg-live" => {
                if self.live {
                    self.pause();
                } else {
                    self.live = true;
                    self.request();
                }
            }
            "rdg-older" | "rdg-newer" => {
                let next = if command == "rdg-older" {
                    self.index.saturating_sub(1)
                } else {
                    self.index + 1
                };
                let (Some(old), Some(new)) = (self.frames.get(self.index), self.frames.get(next))
                else {
                    return false;
                };
                if self.index == next {
                    return false;
                }
                self.cursor.follow(old, new);
                self.pause();
                self.index = next;
            }
            _ => {
                let Some(frame) = self.frames.get(self.index) else {
                    return false;
                };
                return self.cursor.navigate(frame, command, key);
            }
        }
        true
    }

    fn model(&self) -> RdgReport {
        let mut report = RdgReport {
            opened: self.open,
            live: self.live,
            pending: self.pending.is_some(),
            timeout: self.timeout,
            older: self.index > 0,
            newer: self.index + 1 < self.frames.len(),
            slot: -1,
            ..Default::default()
        };
        if let Some(frame) = self.frames.get(self.index) {
            frame.fill(self.cursor, &mut report);
        }
        report
    }
}
